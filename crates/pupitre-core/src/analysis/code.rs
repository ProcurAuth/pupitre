// SPDX-License-Identifier: MIT OR Apache-2.0
//! The rules of 9.3 on the YAML code of the folder: the plays, the blocks, the tasks and the
//! handlers of the playbooks and of the roles, the files that they include, the vars files,
//! `meta/main.yml`, and the template files.
//!
//! The walk reads the tree of the reader of 2.5. Its recursion follows the nesting of the blocks,
//! so `limits.max_yaml_depth` bounds it. The pass over the strings has no recursion.
//!
//! A file has a context. A file of a playbook has the folder of the entry playbook as its base,
//! as ansible-core has it. A file of a role has the folder of the role. The same file can be read in
//! two contexts, and a problem of one context stays.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use super::args::{self, Args, Val};
use super::lists::{ANSIBLE_CONNECTION, has_marker, is_protected_name};
use super::rule::Rule as R;
use super::scan::{self, Lookups};
use crate::folder::model::{FileEntry, RelPath};
use crate::yaml::{self, Node, Value};

/// The keywords of a task, a block and a handler of ansible-core 2.19 to 2.21, and `local_action`. A
/// key of a task that is not here (and not `with_<name>`) is the module of the task.
const TASK_KEYWORDS: &[&str] = &[
    "action",
    "always",
    "any_errors_fatal",
    "args",
    "async",
    "become",
    "become_exe",
    "become_flags",
    "become_method",
    "become_user",
    "block",
    "changed_when",
    "check_mode",
    "collections",
    "connection",
    "debugger",
    "delay",
    "delegate_facts",
    "delegate_to",
    "diff",
    "environment",
    "failed_when",
    "ignore_errors",
    "ignore_unreachable",
    "listen",
    "local_action",
    "loop",
    "loop_control",
    "module_defaults",
    "name",
    "no_log",
    "notify",
    "poll",
    "port",
    "register",
    "remote_user",
    "rescue",
    "retries",
    "run_once",
    "tags",
    "throttle",
    "timeout",
    "until",
    "vars",
    "when",
    "vars_prompt",
    "import_playbook",
    "ansible.builtin.import_playbook",
];

/// The keys that only a play has. An item of a playbook file with one of them is a play.
const PLAY_KEYS: &[&str] = &[
    "hosts",
    "import_playbook",
    "ansible.builtin.import_playbook",
    "roles",
    "tasks",
    "pre_tasks",
    "post_tasks",
    "handlers",
    "gather_facts",
    "gather_subset",
    "gather_timeout",
    "vars_files",
    "vars_prompt",
    "serial",
    "strategy",
    "order",
    "max_fail_percentage",
    "force_handlers",
    "fact_path",
];

/// The keys of a mapping of `roles` or `dependencies` that give a file of the role (rule A9).
const ROLE_FILE_KEYS: [&str; 4] = ["tasks_from", "vars_from", "defaults_from", "handlers_from"];

/// The arguments of `template` that change the delimiters of the template file, as the header of rule
/// A15 does.
const DELIMITER_ARGS: [&str; 6] = [
    "variable_start_string",
    "variable_end_string",
    "block_start_string",
    "block_end_string",
    "comment_start_string",
    "comment_end_string",
];

/// What a file is, for the walk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Kind {
    /// A file of a playbook folder: a list of plays or tasks, or a mapping of variables.
    Auto,
    /// A task file or a handler file.
    Tasks,
    /// A vars file: a mapping of variables.
    Vars,
    /// `meta/main.yml` of a role.
    Meta,
    /// A YAML file that holds only strings (`meta/argument_specs.yml`).
    Strings,
    /// A template file.
    Template,
}

/// The place that gives a file its search path.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) enum Ctx {
    /// A playbook, with the folder of the entry playbook.
    Play(String),
    /// A role, with its folder (`roles/<name>`).
    Role(String),
    /// A file whose context does not matter.
    Any,
}

/// One file to read, with its context.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct Item {
    pub(super) path: String,
    pub(super) kind: Kind,
    pub(super) ctx: Ctx,
    /// True when a controller play (9.7) runs the tasks of the file.
    pub(super) controller: bool,
}

/// What a file name stands for in the search of ansible-core.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Want {
    /// `src` of `copy` and `unarchive`: the search path of the task, with the folder `files`.
    Copy,
    /// `src` of `template`: the search path of the task, with the folder `templates`.
    Template,
    /// The file of `include_tasks` and `import_tasks`.
    Tasks,
    /// The file or the folder of `include_vars`: the search path of the task, with the folder `vars`.
    Vars,
    /// A file of `vars_files` of a play: a path from the folder of the playbook.
    VarsFile,
}

/// A mention of a role: the context that names it, the role folder, the file and the line.
#[derive(Debug, Clone, PartialEq, Eq)]
struct RoleRef {
    from: Ctx,
    role: String,
    file: String,
    line: u32,
}

/// The level of the keywords of a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Level {
    /// A play or a role `meta` file.
    Play,
    /// A task, a block, a role entry or `apply`.
    Below,
}

/// A literal relative path: no template marker, no `/` or `~` at the start, no `..`, no `$`, no
/// `\`, no empty segment. It gives the segments.
pub(super) fn literal_path(text: &str) -> Option<Vec<&str>> {
    if text.is_empty()
        || has_marker(text)
        || text.starts_with('/')
        || text.starts_with('~')
        || text.contains(['\\', '\0', '$'])
    {
        return None;
    }
    let segments: Vec<&str> = text.split('/').collect();
    segments.iter().all(|s| !s.is_empty() && *s != "." && *s != "..").then_some(segments)
}

/// The full name of a module (rule A1): a short name is a name of `ansible.builtin`, and
/// `ansible.legacy` gives the same module.
fn full_name(name: &str) -> String {
    if let Some(rest) = name.strip_prefix("ansible.legacy.") {
        format!("ansible.builtin.{rest}")
    } else if !name.contains('.') {
        format!("ansible.builtin.{name}")
    } else {
        name.to_string()
    }
}

/// The text without the tags of Jinja. An open tag with no end hides the rest.
fn without_tags(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("{") {
        out.push_str(&rest[..at]);
        let after = &rest[at..];
        let end = if after.starts_with("{{") {
            Some("}}")
        } else if after.starts_with("{%") {
            Some("%}")
        } else if after.starts_with("{#") {
            Some("#}")
        } else {
            None
        };
        match end {
            Some(mark) => match after[2..].find(mark) {
                Some(close) => {
                    out.push('x');
                    rest = &after[2 + close + 2..];
                }
                None => return out,
            },
            None => {
                out.push('{');
                rest = &after[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The host patterns of a `hosts` text. `split_host_pattern` of ansible-core cuts on `,` first. The function then
/// cuts each part on `:` and on a space outside brackets (stricter than ansible-core, which cuts on `:` only
/// when the text has no `,`), and it removes a trailing subscript `[...]` of each pattern. So `web[,localhost,]`
/// gives `web[`, `localhost` and `]`, and `web[0:1]` gives `web`.
fn host_patterns(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in text.split(',') {
        let mut atoms: Vec<String> = Vec::new();
        let mut atom = String::new();
        let mut depth = false;
        for c in part.chars() {
            match c {
                '[' => {
                    depth = part.contains(']');
                    atom.push(c);
                }
                ']' => {
                    depth = false;
                    atom.push(c);
                }
                ':' | ' ' if !depth => atoms.push(std::mem::take(&mut atom)),
                _ => atom.push(c),
            }
        }
        atoms.push(atom);
        for atom in atoms {
            let atom = atom.trim_start_matches(['!', '&', '~']);
            let name = atom.strip_suffix(']').and_then(|head| head.rfind('[').map(|at| &head[..at])).unwrap_or(atom);
            out.push(name.to_string());
        }
    }
    out
}

fn join(a: &str, b: &str) -> String {
    if a.is_empty() { b.to_string() } else { format!("{a}/{b}") }
}

fn is_yaml_name(path: &str) -> bool {
    path.ends_with(".yml") || path.ends_with(".yaml") || path.ends_with(".json")
}

/// The data that the walk needs from the volume and the configuration.
pub(super) struct Setup<'a> {
    /// The files that Pupitre reads: no file of an excluded folder.
    pub files: BTreeMap<&'a str, &'a FileEntry>,
    /// `playbooks.modules`, as full names.
    pub modules: &'a BTreeSet<String>,
    /// `playbooks.lookups`.
    pub lookups: &'a BTreeSet<String>,
    /// `limits.max_yaml_depth`.
    pub max_yaml_depth: usize,
    /// `limits.max_file_bytes`.
    pub max_file_bytes: u64,
    /// `limits.max_file_depth`.
    pub max_file_depth: usize,
    /// `limits.max_role_depth`.
    pub max_role_depth: u32,
}

/// The state of one walk over the volume.
pub(super) struct Walk<'a> {
    setup: Setup<'a>,
    /// The problems: the file, the line and the rule.
    pub(super) found: BTreeSet<(String, u32, R)>,
    queue: Vec<Item>,
    seen: HashSet<Item>,
    trees: HashMap<String, Rc<Result<Node, u32>>>,
    refs: Vec<RoleRef>,
    /// The folders of the entry playbooks: the last place of the search of a role file (9.4, A8).
    play_dirs: BTreeSet<String>,
    /// The names of the folders of `roles` that hold a file.
    role_names: Vec<String>,
    /// The paths that are refused whatever the walk finds: the files of `folder::read` and the rules F5 and F6
    /// of the caller (2.7). A refused file is not in the copy of a run.
    refused: BTreeSet<String>,
    // The item that the walk reads now.
    path: String,
    ctx: Ctx,
    entry: bool,
    controller: bool,
}

impl<'a> Walk<'a> {
    pub(super) fn new(setup: Setup<'a>) -> Walk<'a> {
        let mut role_names: Vec<String> = setup
            .files
            .keys()
            .filter_map(|p| {
                p.strip_prefix("roles/").and_then(|rest| rest.split_once('/')).map(|(name, _)| name.to_string())
            })
            .collect();
        role_names.dedup();
        Walk {
            role_names,
            refused: BTreeSet::new(),
            setup,
            found: BTreeSet::new(),
            queue: Vec::new(),
            seen: HashSet::new(),
            trees: HashMap::new(),
            refs: Vec::new(),
            play_dirs: BTreeSet::new(),
            path: String::new(),
            ctx: Ctx::Any,
            entry: false,
            controller: false,
        }
    }

    /// Add a file to read, when the walk has not read it in this context.
    pub(super) fn queue(&mut self, item: Item) {
        if self.seen.insert(item.clone()) {
            self.queue.push(item);
        }
    }

    /// Name the paths that are refused before the walk runs (2.7).
    pub(super) fn set_refused(&mut self, refused: BTreeSet<String>) {
        self.refused = refused;
    }

    /// Add the folder of an entry playbook. A file of a role is also searched there (9.4, A8).
    pub(super) fn add_play_dir(&mut self, dir: &str) {
        self.play_dirs.insert(dir.to_string());
    }

    /// Read each queued file, then check the names and the chain of the roles.
    pub(super) fn finish(&mut self) {
        while let Some(item) = self.queue.pop() {
            self.process(&item);
        }
        self.check_role_depth();
        self.check_role_names();
    }

    fn add(&mut self, line: u32, rule: R) {
        let path = self.path.clone();
        self.found.insert((path, line, rule));
    }

    fn add_to(&mut self, path: &str, line: u32, rule: R) {
        self.found.insert((path.to_string(), line, rule));
    }

    fn exists(&self, path: &str) -> bool {
        self.setup.files.contains_key(path)
    }

    /// True when the volume holds a file below the folder `dir` (`dir` has no `/` at the end).
    fn has_file_below(&self, dir: &str) -> bool {
        let prefix = format!("{dir}/");
        self.setup
            .files
            .range::<str, _>((std::ops::Bound::Included(prefix.as_str()), std::ops::Bound::Unbounded))
            .next()
            .is_some_and(|(path, _)| path.starts_with(&prefix))
    }

    fn is_vault(&self, path: &str) -> bool {
        self.setup.files.get(path).is_some_and(|e| crate::folder::classify::is_vault(&e.bytes))
    }

    /// The text of a file that the walk can read, or `None`.
    fn text(&self, path: &str) -> Option<&'a str> {
        let entry = *self.setup.files.get(path)?;
        let depth = RelPath::parse(path, usize::MAX).map(|p| p.depth()).unwrap_or(usize::MAX);
        if entry.bytes.len() as u64 > self.setup.max_file_bytes || depth > self.setup.max_file_depth {
            return None;
        }
        std::str::from_utf8(&entry.bytes).ok()
    }

    /// The tree of a YAML file. `None` when the file does not exist. `Err` has the line of the
    /// refusal of the reader (2.5).
    fn tree(&mut self, path: &str) -> Option<Rc<Result<Node, u32>>> {
        if let Some(tree) = self.trees.get(path) {
            return Some(Rc::clone(tree));
        }
        if !self.exists(path) {
            return None;
        }
        let result = match self.text(path) {
            None => Err(1),
            Some(text) => yaml::read(text, self.setup.max_yaml_depth).map_err(|e| e.line),
        };
        let tree = Rc::new(result);
        self.trees.insert(path.to_string(), Rc::clone(&tree));
        Some(tree)
    }

    fn process(&mut self, item: &Item) {
        self.path.clone_from(&item.path);
        self.ctx = item.ctx.clone();
        self.entry = item.kind == Kind::Auto;
        self.controller = item.controller;
        if self.is_vault(&item.path) {
            // ansible-core decrypts a vault file of code and runs it (9.9, rule F5).
            if matches!(item.kind, Kind::Tasks | Kind::Meta | Kind::Strings | Kind::Template) {
                self.add(1, R::F5);
            }
            return;
        }
        if item.kind == Kind::Template {
            if let Some(text) = self.text(&item.path) {
                self.template_text(text);
            }
            return;
        }
        let Some(tree) = self.tree(&item.path) else { return };
        let Ok(root) = &*tree else { return };
        match item.kind {
            Kind::Auto => match &root.value {
                Value::Seq(items) => {
                    for node in items {
                        self.play_or_task(node);
                    }
                }
                Value::Map(_) => self.vars_file_names(root),
                _ => {}
            },
            Kind::Tasks => self.tasks(root),
            Kind::Vars => self.vars_file_names(root),
            Kind::Meta => self.meta(root),
            Kind::Strings | Kind::Template => {}
        }
        self.strings(root);
    }

    /// True when the file is a playbook of plays: a list with at least one play. The other files of the
    /// playbooks folder (task files, vars files) have the context of the playbook that names them, so the
    /// walk reads them when a play reaches them.
    pub(super) fn is_play_file(&mut self, path: &str) -> bool {
        if self.is_vault(path) {
            return false;
        }
        let Some(tree) = self.tree(path) else { return false };
        let Ok(root) = &*tree else { return false };
        root.as_seq().is_some_and(|items| {
            items.iter().any(|item| {
                item.as_map()
                    .is_some_and(|pairs| pairs.iter().any(|(k, _)| k.as_str().is_some_and(|k| PLAY_KEYS.contains(&k))))
            })
        })
    }

    fn lookups(&self) -> Lookups<'a> {
        Lookups(self.setup.lookups)
    }

    /// The expressions of a template file, and its header (rules A6, A7 and A15).
    fn template_text(&mut self, text: &str) {
        if let Some(line) = scan::header_line(text, 1) {
            self.add(line, R::A15);
        }
        let lookups = self.lookups();
        for (line, rule) in scan::scan_template(text, 1, 1, &lookups) {
            self.add(line, rule);
        }
    }

    /// The pass over each string and key of a file: the expressions of rules A6 and A7, and the
    /// header of rule A15.
    pub(super) fn strings(&mut self, root: &Node) {
        let lookups = self.lookups();
        let mut stack = vec![root];
        while let Some(node) = stack.pop() {
            match &node.value {
                Value::Str(text) => self.string(node, text, &lookups),
                Value::Seq(items) => stack.extend(items.iter()),
                Value::Map(pairs) => {
                    for (k, v) in pairs {
                        if let Value::Str(text) = &k.value {
                            self.string(k, text, &lookups);
                        }
                        stack.push(v);
                    }
                }
                _ => {}
            }
        }
    }

    fn string(&mut self, node: &Node, text: &str, lookups: &Lookups<'_>) {
        if let Some(line) = scan::header_line(text, node.line) {
            self.add(line, R::A15);
        }
        if has_marker(text) {
            for (line, rule) in scan::scan_template(text, node.line, node.column, lookups) {
                self.add(line, rule);
            }
        }
    }

    /// Read a YAML file that no rule of the walk reads: the strings only (the inventory files).
    pub(super) fn strings_of(&mut self, path: &str) {
        self.path = path.to_string();
        if self.is_vault(path) {
            return;
        }
        let Some(tree) = self.tree(path) else { return };
        if let Ok(root) = &*tree {
            self.strings(root);
        }
    }

    /// The expressions of a text file with no YAML (the hosts file in the INI form): rules A6 and A7.
    pub(super) fn expressions_of(&mut self, path: &str) {
        self.path = path.to_string();
        if let Some(text) = self.text(path) {
            let lookups = self.lookups();
            for (line, rule) in scan::scan_template(text, 1, 1, &lookups) {
                self.add(line, rule);
            }
        }
    }

    /// A bare expression: `when`, `changed_when`, `failed_when`, `until`, `that` and `var`.
    fn bare(&mut self, node: &Node) {
        let lookups = self.lookups();
        let mut stack = vec![node];
        while let Some(n) = stack.pop() {
            match &n.value {
                Value::Str(text) => {
                    for (line, rule) in scan::scan_bare(text, n.line, n.column, &lookups) {
                        self.add(line, rule);
                    }
                }
                Value::Seq(items) => stack.extend(items.iter()),
                _ => {}
            }
        }
    }

    /// A bare expression of an argument: a node, or a text of the form `k=v`.
    fn bare_val(&mut self, val: &Val<'_>) {
        match val {
            Val::Node(node) => self.bare(node),
            Val::Text(text, line) => {
                let lookups = self.lookups();
                for (l, rule) in scan::scan_bare(text, *line, 1, &lookups) {
                    self.add(l, rule);
                }
            }
        }
    }

    // ---- plays -------------------------------------------------------------------------------

    /// An item of a playbook file: a play, or a task or a block of a file of tasks.
    fn play_or_task(&mut self, node: &Node) {
        let Some(pairs) = node.as_map() else { return };
        let is_play = pairs.iter().any(|(k, _)| k.as_str().is_some_and(|k| PLAY_KEYS.contains(&k)));
        if is_play {
            self.play(node);
        } else {
            self.task_or_block(node);
        }
    }

    fn play(&mut self, node: &Node) {
        let Some(pairs) = node.as_map() else { return };
        let mut hosts_seen = false;
        let mut imports = false;
        // A controller play has `connection: local` on the play (9.7).
        let controller = node.get("connection").and_then(Node::as_str) == Some("local");
        let outer = self.controller;
        self.controller = controller;
        for (k, v) in pairs {
            let Some(key) = k.as_str() else { continue };
            match key {
                "import_playbook" | "ansible.builtin.import_playbook" => {
                    imports = true;
                    self.add(k.line, R::A10);
                }
                "hosts" => {
                    hosts_seen = true;
                    if !self.hosts_ok(v) {
                        self.add(k.line, R::A5);
                    }
                }
                "connection" => {
                    if !matches!(v.as_str(), Some("local" | "ssh")) {
                        self.add(k.line, R::A3);
                    }
                }
                // ansible-core 2.20 and 2.21 read `<playbook>.meta` next to the playbook for this keyword (9.4).
                "validate_argspec" => self.add(k.line, R::A10),
                "vars" => self.vars_file_names(v),
                "vars_prompt" => self.vars_prompt(v),
                "vars_files" => self.vars_files(v),
                "roles" => {
                    for entry in v.as_seq().unwrap_or_default() {
                        self.role_entry(entry);
                    }
                }
                "tasks" | "pre_tasks" | "post_tasks" | "handlers" => self.tasks(v),
                _ => {}
            }
        }
        self.keywords(pairs, Level::Play);
        if !imports && !hosts_seen {
            self.add(node.line, R::A5);
        }
        self.controller = outer;
    }

    /// Rule A5: `hosts` names no local host. A template is permitted: the server resolves it (10.10).
    fn hosts_ok(&self, node: &Node) -> bool {
        match &node.value {
            Value::Str(text) => {
                // ansible-core removes a comment `{# ... #}`: `loc{# x #}alhost` is `localhost`.
                if text.contains("{#") {
                    return false;
                }
                let lower = without_tags(text).to_ascii_lowercase();
                if lower.contains("::1") {
                    return false;
                }
                // `localhost[0]` is the implicit local host with a subscript (9.3, A5).
                !host_patterns(&lower).iter().any(|p| matches!(p.as_str(), "localhost" | "127.0.0.1" | "::1"))
            }
            Value::Seq(items) => !items.is_empty() && items.iter().all(|i| self.hosts_ok(i)),
            _ => false,
        }
    }

    /// `vars_prompt` is a list of entries. ansible-core reads one mapping as a list of one entry.
    fn vars_prompt(&mut self, node: &Node) {
        let entries = match &node.value {
            Value::Map(_) => std::slice::from_ref(node),
            _ => node.as_seq().unwrap_or_default(),
        };
        for entry in entries {
            if let Some(name) = entry.get("name") {
                self.protected_name(name);
            }
        }
    }

    /// `vars_files` is a list. ansible-core reads one text as a list of one file. Another value that is
    /// not a list gives A8, because the analysis cannot read the files that it names.
    fn vars_files(&mut self, node: &Node) {
        let entries = match &node.value {
            Value::Seq(items) => items.as_slice(),
            Value::Str(_) => std::slice::from_ref(node),
            Value::Null => &[],
            _ => {
                self.add(node.line, R::A8);
                return;
            }
        };
        for entry in entries {
            match &entry.value {
                Value::Str(_) => self.file_arg(Want::VarsFile, &Val::Node(entry)),
                // A list of files: ansible-core uses the first that exists.
                Value::Seq(items) => {
                    for item in items {
                        self.file_arg(Want::VarsFile, &Val::Node(item));
                    }
                }
                _ => self.add(entry.line, R::A8),
            }
        }
    }

    // ---- roles -------------------------------------------------------------------------------

    fn role_entry(&mut self, node: &Node) {
        match &node.value {
            Value::Str(_) => self.role_name(&Val::Node(node)),
            Value::Map(pairs) => {
                match node.get("role").or_else(|| node.get("name")) {
                    Some(name) => self.role_name(&Val::Node(name)),
                    None => self.add(node.line, R::A9),
                }
                for (k, v) in pairs {
                    let Some(key) = k.as_str() else { continue };
                    if ROLE_FILE_KEYS.contains(&key) {
                        self.role_file(&Val::Node(v));
                    }
                }
                self.role_params(pairs);
                self.keywords(pairs, Level::Below);
            }
            _ => self.add(node.line, R::A9),
        }
    }

    /// The parameters of a role entry are variables (rule A14). The keywords are not.
    fn role_params(&mut self, pairs: &[(Node, Node)]) {
        for (k, _) in pairs {
            let Some(key) = k.as_str() else { continue };
            if key == "role" || key == "name" || ROLE_FILE_KEYS.contains(&key) || TASK_KEYWORDS.contains(&key) {
                continue;
            }
            if key.starts_with("with_") {
                continue;
            }
            if is_runtime_refused(key) {
                self.add(k.line, R::A14);
            }
        }
    }

    /// Rule A9: a role is named with a literal text that is the name of a role folder.
    fn role_name(&mut self, val: &Val<'_>) {
        match val.text() {
            Some(text) if !has_marker(text) && RelPath::parse(text, 1).is_ok() => {
                let from = self.unit();
                self.refs.push(RoleRef { from, role: text.to_string(), file: self.path.clone(), line: val.line() });
                if self.controller {
                    self.queue_role_tasks(text);
                }
            }
            _ => self.add(val.line(), R::A9),
        }
    }

    /// The unit that names a role: the playbook folder or the role.
    fn unit(&self) -> Ctx {
        match &self.ctx {
            Ctx::Any => {
                let dir = self.path.rsplit_once('/').map_or("", |(d, _)| d);
                Ctx::Play(dir.to_string())
            }
            ctx => ctx.clone(),
        }
    }

    /// The tasks and the handlers of a role that a controller play runs.
    fn queue_role_tasks(&mut self, name: &str) {
        let dir = format!("roles/{name}");
        let files: Vec<String> = self
            .setup
            .files
            .keys()
            .filter(|p| {
                let rest = p.strip_prefix(&format!("{dir}/"));
                rest.is_some_and(|r| (r.starts_with("tasks/") || r.starts_with("handlers/")) && is_yaml_name(r))
            })
            .map(|p| (*p).to_string())
            .collect();
        for path in files {
            self.queue(Item { path, kind: Kind::Tasks, ctx: Ctx::Role(dir.clone()), controller: true });
        }
    }

    /// Rule A9: `tasks_from` and the others are a literal name of a file of the role.
    fn role_file(&mut self, val: &Val<'_>) {
        let max = self.setup.max_file_depth;
        let ok = val.text().is_some_and(|t| !has_marker(t) && RelPath::parse(t, max).is_ok());
        if !ok {
            self.add(val.line(), R::A9);
        }
    }

    fn meta(&mut self, root: &Node) {
        let Some(pairs) = root.as_map() else { return };
        for (k, v) in pairs {
            if k.as_str() == Some("dependencies") {
                for entry in v.as_seq().unwrap_or_default() {
                    self.role_entry(entry);
                }
            }
        }
        self.keywords(pairs, Level::Play);
    }

    /// True when the volume holds a file below `dir` that is not refused (2.7). The refused files are the files
    /// that `folder::read` refuses, the files of the rules F5 and F6, and the files with a problem of this walk.
    fn has_kept_file_below(&self, dir: &str, with_problem: &BTreeSet<String>) -> bool {
        let prefix = format!("{dir}/");
        self.setup
            .files
            .range::<str, _>((std::ops::Bound::Included(prefix.as_str()), std::ops::Bound::Unbounded))
            .take_while(|(path, _)| path.starts_with(&prefix))
            .any(|(path, _)| !self.refused.contains(*path) && !with_problem.contains(*path))
    }

    /// Rule A9: a role name that ansible-core can resolve in another folder than `roles` (9.3). A name with
    /// no `.` needs a file below `roles/<name>/` that is not refused: a refused file is not in the copy, and
    /// ansible-core then looks next to the playbook and in the root of the copy. A name with a `.` is the name of
    /// a collection role, but ansible-core also reads a folder of that name in the role that names it, next to
    /// each entry playbook and in the root of the copy.
    ///
    /// A file that gets A9 is refused too, so the check runs again until it finds no new problem.
    fn check_role_names(&mut self) {
        loop {
            let mut flagged: Vec<(String, u32)> = Vec::new();
            let with_problem: BTreeSet<String> = self.found.iter().map(|(path, _, _)| path.clone()).collect();
            for r in &self.refs {
                let bad = if r.role.contains('.') {
                    let mut near: Vec<String> = self.play_dirs.iter().map(|dir| join(dir, &r.role)).collect();
                    near.push(r.role.clone());
                    if let Ctx::Play(base) | Ctx::Role(base) = &r.from {
                        near.push(join(base, &r.role));
                    }
                    near.iter().any(|dir| self.has_file_below(dir))
                } else {
                    !self.has_kept_file_below(&format!("roles/{}", r.role), &with_problem)
                };
                if bad && !self.found.contains(&(r.file.clone(), r.line, R::A9)) {
                    flagged.push((r.file.clone(), r.line));
                }
            }
            if flagged.is_empty() {
                break;
            }
            for (file, line) in flagged {
                self.add_to(&file, line, R::A9);
            }
        }
    }

    /// Rule A9: the chain of the roles has at most `limits.max_role_depth` levels. A role that
    /// needs itself gives a chain with no end.
    fn check_role_depth(&mut self) {
        let max = self.setup.max_role_depth as usize;
        let mut by_unit: BTreeMap<Ctx, Vec<usize>> = BTreeMap::new();
        for (i, r) in self.refs.iter().enumerate() {
            by_unit.entry(r.from.clone()).or_default().push(i);
        }
        let mut flagged: BTreeSet<usize> = BTreeSet::new();
        // The deepest level at which a role was visited, to bound the walk.
        let mut best: HashMap<String, usize> = HashMap::new();
        let starts: Vec<Ctx> = by_unit.keys().filter(|c| matches!(c, Ctx::Play(_))).cloned().collect();
        for start in starts {
            // An explicit stack of (unit, next ref index, level).
            let mut stack: Vec<(Ctx, usize, usize)> = vec![(start.clone(), 0, 0)];
            let mut on_path: Vec<String> = Vec::new();
            while let Some((unit, next, level)) = stack.pop() {
                let refs = by_unit.get(&unit).cloned().unwrap_or_default();
                if next >= refs.len() {
                    if let Ctx::Role(dir) = &unit {
                        let _ = dir;
                        on_path.pop();
                    }
                    continue;
                }
                stack.push((unit.clone(), next + 1, level));
                let index = refs[next];
                let child_level = level + 1;
                let role = format!("roles/{}", self.refs[index].role);
                if child_level > max || on_path.contains(&role) {
                    flagged.insert(index);
                    continue;
                }
                if best.get(&role).is_some_and(|b| *b >= child_level) {
                    continue;
                }
                best.insert(role.clone(), child_level);
                on_path.push(role.clone());
                stack.push((Ctx::Role(role), 0, child_level));
            }
        }
        for index in flagged {
            let r = self.refs[index].clone();
            self.add_to(&r.file, r.line, R::A9);
        }
    }

    // ---- keywords ----------------------------------------------------------------------------

    /// Rule A14 for a name that a task sets at run time: `ansible_` or `pupitre_` at the start, or a
    /// template marker.
    fn runtime_name(&mut self, node: &Node) {
        if node.as_str().is_some_and(is_runtime_refused) {
            self.add(node.line, R::A14);
        }
    }

    /// Rule A14 for the name of a variable that a file sets (9.5, 9.10).
    fn protected_name(&mut self, node: &Node) {
        if node.as_str().is_some_and(is_protected_name) {
            self.add(node.line, R::A14);
        }
    }

    /// Rule A14 for a mapping of variables of a task, a block or a role entry: each name is a name
    /// that a task sets at run time.
    fn vars_runtime_names(&mut self, node: &Node) {
        for (k, _) in node.as_map().unwrap_or_default() {
            if k.as_str().is_some_and(is_runtime_refused) {
                self.add(k.line, R::A14);
            }
        }
    }

    /// Rule A14 for a mapping of variables of a file: a vars file, a play, role defaults.
    fn vars_file_names(&mut self, node: &Node) {
        for (k, v) in node.as_map().unwrap_or_default() {
            let Some(name) = k.as_str() else { continue };
            if is_protected_name(name) || (name == ANSIBLE_CONNECTION && !matches!(v.as_str(), Some("ssh" | "local"))) {
                self.add(k.line, R::A14);
            }
        }
    }

    /// The keywords of a play, a block, a task, a role entry or `apply`.
    fn keywords(&mut self, pairs: &[(Node, Node)], level: Level) {
        let lookups = self.lookups();
        for (k, v) in pairs {
            let Some(key) = k.as_str() else { continue };
            match key {
                "delegate_to" | "delegate_facts" => self.add(k.line, R::A3),
                "connection" if level == Level::Below => self.add(k.line, R::A3),
                "remote_user" if level == Level::Below => self.add(k.line, R::A16),
                "collections" | "module_defaults" => self.add(k.line, R::A10),
                "import_playbook" | "ansible.builtin.import_playbook" if level == Level::Below => {
                    self.add(k.line, R::A10);
                }
                "vars" if level == Level::Below => self.vars_runtime_names(v),
                "register" => self.runtime_name(v),
                "loop_control" => {
                    for (lk, lv) in v.as_map().unwrap_or_default() {
                        match lk.as_str() {
                            Some("loop_var" | "index_var") => self.runtime_name(lv),
                            Some("break_when") => self.bare(lv),
                            _ => {}
                        }
                    }
                }
                "when" | "changed_when" | "failed_when" | "until" => self.bare(v),
                _ if key.starts_with("with_") && !scan::with_lookup_ok(key, &lookups) => self.add(k.line, R::A6),
                _ => {}
            }
        }
    }

    // ---- tasks -------------------------------------------------------------------------------

    fn tasks(&mut self, node: &Node) {
        for item in node.as_seq().unwrap_or_default() {
            self.task_or_block(item);
        }
    }

    fn task_or_block(&mut self, node: &Node) {
        let Some(pairs) = node.as_map() else { return };
        self.keywords(pairs, Level::Below);
        let is_block = pairs.iter().any(|(k, _)| matches!(k.as_str(), Some("block" | "rescue" | "always")));
        if is_block {
            for (k, v) in pairs {
                if matches!(k.as_str(), Some("block" | "rescue" | "always")) {
                    self.tasks(v);
                }
            }
        } else {
            self.task_calls(pairs);
        }
    }

    fn task_calls(&mut self, pairs: &[(Node, Node)]) {
        let mut keyword_args: Option<&Node> = None;
        let mut calls: Vec<(String, u32, Option<&Node>)> = Vec::new();
        for (k, v) in pairs {
            let Some(key) = k.as_str() else { continue };
            match key {
                // `action` hides the module name or its arguments in each form: the mapping has its own `args`
                // that ansible-core merges (9.3, rule A2).
                "local_action" | "action" => self.add(k.line, R::A2),
                // ansible-core reads a text of `args` as a template that gives the arguments at run time, so
                // the analysis cannot read them (rule A2, as `action` with a text).
                "args" => match &v.value {
                    Value::Map(_) => keyword_args = Some(v),
                    Value::Null => {}
                    _ => self.add(k.line, R::A2),
                },
                _ if TASK_KEYWORDS.contains(&key) || key.starts_with("with_") => {}
                _ => calls.push((key.to_string(), k.line, Some(v))),
            }
        }
        for (name, line, value) in calls {
            let full = full_name(&name);
            if !self.setup.modules.contains(&full) {
                self.add(line, R::A1);
            }
            let args = args::build(value, keyword_args);
            // ansible-core decodes the escapes of a text `k=v`, so the analysis cannot read the pairs (9.3, A2).
            if let Some(at) = args.escape_line {
                self.add(at, R::A2);
            }
            self.module(&full, &args, line);
        }
    }

    fn module(&mut self, full: &str, args: &Args<'_>, line: u32) {
        if self.controller {
            self.dest_check(args, line);
        }
        let Some(short) = full.strip_prefix("ansible.builtin.") else { return };
        match short {
            "copy" | "template" | "unarchive" => {
                if short == "template" {
                    for (key, _, key_line) in &args.entries {
                        if DELIMITER_ARGS.contains(&key.as_str()) {
                            self.add(*key_line, R::A15);
                        }
                    }
                }
                self.src_checks(short, args, line);
            }
            "include_tasks" | "import_tasks" => {
                // ansible-core loads `_raw_params` when it has a name, and `file` only when it has none. One
                // name in one place is valid (rule A8).
                match (args.get("file"), args.get("_raw_params")) {
                    (Some(_), Some(_)) | (None, None) => self.add(line, R::A8),
                    (Some(file), None) | (None, Some(file)) => self.file_arg(Want::Tasks, file),
                }
                if short == "include_tasks" {
                    self.apply(args);
                }
            }
            "include_vars" => {
                if let Some(file) = args.get("file").or_else(|| args.get("_raw_params")) {
                    self.file_arg(Want::Vars, file);
                }
                if let Some(dir) = args.get("dir") {
                    self.dir_arg(dir);
                }
                // `extensions` makes ansible-core load files that the analysis does not read (rule A8).
                for (key, _, key_line) in &args.entries {
                    if matches!(key.as_str(), "extensions" | "ignore_unknown_extensions") {
                        self.add(*key_line, R::A8);
                    }
                }
                match args.get("name") {
                    Some(Val::Node(name)) => self.runtime_name(name),
                    Some(Val::Text(name, at)) if is_runtime_refused(name) => self.add(*at, R::A14),
                    _ => {}
                }
            }
            "include_role" | "import_role" => {
                match args.get("name") {
                    Some(name) => self.role_name(name),
                    None => self.add(line, R::A9),
                }
                for key in ROLE_FILE_KEYS {
                    if let Some(v) = args.get(key) {
                        self.role_file(v);
                    }
                }
                if let Some(Val::Node(vars)) = args.get("vars") {
                    self.vars_runtime_names(vars);
                }
                if short == "include_role" {
                    self.apply(args);
                }
            }
            "add_host" => self.add(line, R::A14),
            "set_fact" => {
                // The form `k=v` of ansible-core takes each text before `=` as a name, and the reader of the
                // analysis keeps only the names of the form of a variable: the other words are `_raw_params`.
                for (key, _, key_line) in &args.entries {
                    if is_runtime_refused(key) || key == "_raw_params" {
                        self.add(*key_line, R::A14);
                    }
                }
            }
            "assert" => {
                if let Some(that) = args.get("that") {
                    self.bare_val(that);
                }
            }
            "debug" => {
                if let Some(var) = args.get("var") {
                    self.bare_val(var);
                }
            }
            _ => {}
        }
    }

    /// The keyword `apply` of `include_tasks` and `include_role` holds keywords for the included tasks.
    fn apply(&mut self, args: &Args<'_>) {
        if let Some(Val::Node(apply)) = args.get("apply")
            && let Some(pairs) = apply.as_map()
        {
            self.keywords(pairs, Level::Below);
        }
    }

    /// Rule A8 for `dest` in a controller play (9.3, 9.7): a literal relative path, or
    /// `{{ pupitre_render_dir }}` with a literal relative path below it. The form `k=v` has no
    /// template form.
    fn dest_check(&mut self, args: &Args<'_>, line: u32) {
        let Some(dest) = args.get("dest") else { return };
        let ok = match dest {
            Val::Node(node) => node.as_str().is_some_and(render_dest_ok),
            Val::Text(text, _) => literal_path(text).is_some(),
        };
        if !ok {
            let at = if dest.line() > 0 { dest.line() } else { line };
            self.add(at, R::A8);
        }
    }

    // ---- files that the code reads (rule A8) ----------------------------------------------------

    /// The context of the file that the walk reads, with a context for a file with none.
    fn base_ctx(&self) -> Ctx {
        self.unit()
    }

    fn candidates(&self, want: Want, name: &str) -> Vec<String> {
        match self.base_ctx() {
            Ctx::Role(dir) => self.role_candidates(&dir, want, name),
            Ctx::Play(base) => match want {
                Want::Tasks => vec![join(&base, name)],
                Want::VarsFile => vec![join(&base, name), join(&join(&base, "vars"), name)],
                Want::Copy => self.search_path(&base, "files", name),
                Want::Template => self.search_path(&base, "templates", name),
                Want::Vars => self.search_path(&base, "vars", name),
            },
            Ctx::Any => Vec::new(),
        }
    }

    /// The places where ansible-core looks for a file `name` of a task of a role: the role, the folder of the
    /// task file and the folders of the entry playbooks, as [`Walk::search_path`] gives them for a play. The
    /// folder `tasks` has no folder of its name inside it.
    fn role_candidates(&self, dir: &str, want: Want, name: &str) -> Vec<String> {
        let folder = match want {
            Want::Copy => "files",
            Want::Template => "templates",
            Want::Tasks => "tasks",
            Want::Vars | Want::VarsFile => "vars",
        };
        let mut places = vec![format!("{dir}/{folder}/{name}"), format!("{dir}/{name}")];
        if want == Want::VarsFile {
            return places;
        }
        // The search path of a task of a role also holds the folders of the roles of its dependency chain. The
        // analysis does not follow the chain: a file of the same name in another role is a place (9.4, A8).
        for other in self.role_names.iter().filter(|r| format!("roles/{r}") != dir) {
            places.push(format!("roles/{other}/{name}"));
            places.push(format!("roles/{other}/{folder}/{name}"));
        }
        let task_dir = self.path.rsplit_once('/').map_or("", |(d, _)| d);
        // A task file in a sub-folder of `tasks`: ansible-core sees a role there when `tasks/meta/main.yml` or
        // `tasks/tasks/main.yml` exists, and then it also tries `<role>/tasks/<name>` (9.4, A8).
        if task_dir.starts_with(&format!("{dir}/tasks/")) {
            places.push(format!("{dir}/tasks/{name}"));
        }
        let mut bases: Vec<&str> = Vec::new();
        if !task_dir.is_empty() && task_dir != dir {
            bases.push(task_dir);
        }
        bases.extend(self.play_dirs.iter().map(String::as_str));
        for base in bases {
            if want != Want::Tasks {
                places.push(join(&join(base, folder), name));
            }
            places.push(join(base, name));
        }
        places
    }

    /// The places where ansible-core 2.19 to 2.21 looks for a file `name` of a task of a playbook, in
    /// the folder `folder` (`path_dwim_relative_stack` with the search path of the task). The search
    /// path of a task of a playbook is the folder of its file, so a name in an included file can give
    /// a file next to that file. The list holds each place that one of the three versions can try. When
    /// the parent of the folder of the file is a folder `tasks`, the function can see a role there and
    /// try two other places.
    ///
    /// The places `<folder of the file>/<folder>/<name>` and `<folder>/<name>` are in the list also when
    /// the name starts with `<folder>/`. ansible-core 2.21 does not try them for such a name.
    /// ansible-core 2.19 and 2.20 compare the first segment of the name (bytes) with the folder (a
    /// text), so they always try them.
    fn search_path(&self, base: &str, folder: &str, name: &str) -> Vec<String> {
        let rel = self.path.strip_prefix(&format!("{base}/")).unwrap_or(&self.path);
        let task_dir = rel.rsplit_once('/').map_or("", |(dir, _)| dir);
        let mut places: Vec<String> = Vec::new();
        if !task_dir.is_empty() {
            if let Some((parent, _)) = task_dir.rsplit_once('/') {
                let (up, last) = parent.rsplit_once('/').unwrap_or(("", parent));
                if last == "tasks" {
                    places.push(join(&join(up, folder), name));
                    places.push(join(parent, name));
                }
            }
            places.push(join(&join(task_dir, folder), name));
            places.push(join(task_dir, name));
        }
        places.push(join(folder, name));
        places.push(name.to_string());
        places.into_iter().map(|p| join(base, &p)).collect()
    }

    /// The files of the folder that a literal relative path can name. The name is valid when the list
    /// holds exactly one file.
    ///
    /// - For `vars_files`, the first file of the places of [`Walk::candidates`].
    /// - For a role, each file in the places of [`Walk::role_candidates`]. A second file would be the file that
    ///   ansible-core reads when the first one is refused and leaves the run copy.
    /// - For a playbook, each file in the places of the search of ansible-core 2.19 to 2.21. With two
    ///   files, the analysis cannot tell which one ansible-core reads: each version can read another one.
    /// - For `include_tasks` and `import_tasks` in a file that an include names, ansible-core first looks
    ///   for the name in the folder of each include above the task. Each such place is a file below the
    ///   base whose path ends with `/<name>`. The analysis and the helper of the plan read the name from
    ///   the folder of the playbook, so another file that ends with `/<name>` gives no file.
    fn reach(&self, want: Want, text: &str) -> Vec<String> {
        if literal_path(text).is_none() {
            return Vec::new();
        }
        let exists = |c: &String| self.exists(c.as_str());
        let ctx = self.base_ctx();
        if want == Want::VarsFile {
            return self.candidates(want, text).into_iter().find(exists).into_iter().collect();
        }
        if want == Want::Tasks
            && !self.entry
            && let Ctx::Play(base) = &ctx
        {
            let own = join(base, text);
            let prefix = format!("{base}/");
            let suffix = format!("/{text}");
            if self.setup.files.keys().any(|p| *p != own && p.starts_with(&prefix) && p.ends_with(&suffix)) {
                return Vec::new();
            }
        }
        let mut found: Vec<String> = self.candidates(want, text).into_iter().filter(exists).collect();
        found.sort();
        found.dedup();
        found
    }

    /// The context of a file that the walk reaches from the file that it reads now.
    fn child_ctx(&self, path: &str) -> Ctx {
        match self.base_ctx() {
            Ctx::Role(dir) if path.starts_with(&format!("{dir}/")) => Ctx::Role(dir),
            ctx => ctx,
        }
    }

    /// A file that an include, a variable file or `src` of a `template` names: a literal path of a
    /// file of the folder. Each file that the name can give joins the analysis, so each file that a
    /// version of ansible-core reads is analysed. A name with no file, with two files, or with a file
    /// that is not readable code gives A8.
    fn file_arg(&mut self, want: Want, val: &Val<'_>) {
        let Some(text) = val.text() else {
            self.add(val.line(), R::A8);
            return;
        };
        let found = self.reach(want, text);
        let mut readable = true;
        for path in &found {
            let ctx = self.child_ctx(path);
            let (kind, code) = match want {
                Want::Tasks => (Kind::Tasks, true),
                Want::Vars | Want::VarsFile => (Kind::Vars, false),
                Want::Template => (Kind::Template, false),
                Want::Copy => continue,
            };
            // A named file that the reader of 2.5 refuses, or a vault file with tasks, is not readable code.
            if want != Want::Template {
                let vault = self.is_vault(path);
                let bad = match self.tree(path) {
                    Some(tree) => tree.is_err() && !vault,
                    None => true,
                };
                if bad || (vault && code) {
                    readable = false;
                    let line = match self.tree(path).as_deref() {
                        Some(Err(line)) => *line,
                        _ => 1,
                    };
                    self.add_to(path, line, R::A8);
                }
            }
            let ctx = if kind == Kind::Tasks { ctx } else { Ctx::Any };
            self.queue(Item { path: path.clone(), kind, ctx, controller: self.controller });
        }
        if found.len() != 1 || !readable {
            self.add(val.line(), R::A8);
        }
    }

    /// `dir` of `include_vars`: a literal folder of the volume. Each variable file below it joins the
    /// analysis.
    fn dir_arg(&mut self, val: &Val<'_>) {
        let Some(text) = val.text() else {
            self.add(val.line(), R::A8);
            return;
        };
        if literal_path(text).is_none() {
            self.add(val.line(), R::A8);
            return;
        }
        let mut found = false;
        for base in self.candidates(Want::Vars, text) {
            let prefix = format!("{base}/");
            let hits: Vec<String> =
                self.setup.files.keys().filter(|p| p.starts_with(&prefix)).map(|p| (*p).to_string()).collect();
            for hit in hits {
                found = true;
                if is_yaml_name(&hit) {
                    if self.tree(&hit).is_some_and(|t| t.is_err()) && !self.is_vault(&hit) {
                        self.add(val.line(), R::A8);
                    }
                    self.queue(Item { path: hit, kind: Kind::Vars, ctx: Ctx::Any, controller: false });
                }
            }
        }
        if !found {
            self.add(val.line(), R::A8);
        }
    }

    /// Rule A8 for `src` of `copy`, `template` and `unarchive`.
    fn src_checks(&mut self, module: &str, args: &Args<'_>, line: u32) {
        // With `remote_src`, `copy` and `unarchive` read `src` on the host, so the runner node reads no file.
        // The action `template` has no such argument: it renders a file of the runner node in each case.
        if module != "template" && args.get("remote_src").and_then(Val::bool_literal) == Some(true) {
            return;
        }
        let Some(src) = args.get("src") else {
            // `copy` with no `src` writes `content`. The other two modules need a file.
            if module != "copy" {
                self.add(line, R::A8);
            }
            return;
        };
        if src.text().is_none() {
            self.add(src.line(), R::A8);
            return;
        }
        let want = if module == "template" { Want::Template } else { Want::Copy };
        self.file_arg(want, src);
    }
}

/// True when a name must not be set by a task at run time: `ansible_` or `pupitre_` at the start, or a
/// template marker (rule A14).
fn is_runtime_refused(name: &str) -> bool {
    name.starts_with("ansible_") || name.starts_with("pupitre_") || has_marker(name)
}

/// The `dest` of a task of a controller play (9.3): a literal relative path, or `{{ pupitre_render_dir }}`
/// with a literal relative path below it.
fn render_dest_ok(text: &str) -> bool {
    if literal_path(text).is_some() {
        return true;
    }
    let Some(rest) = text.strip_prefix("{{") else { return false };
    let rest = rest.trim_start_matches([' ', '\t']);
    let Some(rest) = rest.strip_prefix("pupitre_render_dir") else { return false };
    let rest = rest.trim_start_matches([' ', '\t']);
    let Some(rest) = rest.strip_prefix("}}") else { return false };
    rest.is_empty() || rest.strip_prefix('/').is_some_and(|tail| literal_path(tail).is_some())
}
