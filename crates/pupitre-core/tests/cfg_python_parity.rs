// SPDX-License-Identifier: MIT OR Apache-2.0
//! The parity of the `ansible.cfg` reader and of the INI value reader with Python and ansible-core
//! (2.2, 2.13, 4.12).
//!
//! The Rust side builds a corpus and writes the answers of the readers in a folder. The script
//! `tests/ci/cfg-parity/cfg_facts.py` compares them with Python:
//!
//! - `p2_2_...configparser`: each text that the reader accepts gives the same sections, keys and
//!   values with `ConfigParser(inline_comment_prefixes=(';',))`. It needs `python3` only.
//! - `p2_13_...literal_eval`: each INI value that the reader accepts has the type and the value of
//!   `ast.literal_eval`. It needs `python3` only.
//! - `p4_12_...forced_option`: each effective file gives the forced values of 4.12 with the
//!   effective file as origin, through `ConfigManager` of ansible-core. It also checks the permitted table of
//!   4.12 against the options, the variables and the keywords of ansible-core. It needs ansible-core, so
//!   it is `ignore`d in a plain `cargo test`. Run it with `tests/ci/cfg-parity.sh`.
//!
//! A test fails when `python3` or ansible-core is absent. No test skips itself.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use pupitre_core::edit::{EditOutcome, EditRequest, EditTarget, edit_value_at};
use pupitre_core::etag::Etag;
use pupitre_core::folder::model::{FileClass, FileEntry, FileMap, FolderLimits, Layout, RelPath};
use pupitre_core::folder::{self};
use pupitre_core::json::Json;
use pupitre_core::options::{ForcedInputs, RunPaths, effective_bytes, forced_pairs, permitted_rows};
use pupitre_core::yaml::Value;

fn layout() -> Layout {
    Layout {
        inventories_dir: RelPath::parse("inventories", 16).unwrap(),
        playbooks_dir: RelPath::parse("playbooks", 16).unwrap(),
        excluded_dirs: Vec::new(),
    }
}

fn limits() -> FolderLimits {
    FolderLimits {
        max_volume_files: 1000,
        max_volume_bytes: 1 << 24,
        max_file_bytes: 1 << 20,
        max_file_depth: 12,
        max_inventories: 10,
        max_hosts_per_inventory: 100,
        max_playbooks: 10,
        max_yaml_depth: 32,
    }
}

/// A seeded generator, so that a failure repeats.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % u64::try_from(n).unwrap()).unwrap()
    }
}

/// The text of a JSON string.
fn js(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn array(items: &[String]) -> String {
    format!("[{}]", items.join(","))
}

/// The rows of an `ansible.cfg` text as the folder reader gives them, or `None` for a refused file.
fn read_cfg(text: &str) -> Option<Vec<(String, String, String)>> {
    let mut map = FileMap::new(layout());
    let path = RelPath::parse("ansible.cfg", 16).unwrap();
    map.insert(FileEntry::new(path, text.as_bytes().to_vec(), FileClass::AnsibleCfg));
    let model = folder::read(&map, &limits()).unwrap();
    if !model.refused.is_empty() {
        return None;
    }
    Some(model.ansible_cfg.into_iter().map(|r| (r.section, r.key, r.value)).collect())
}

const INPUTS: ForcedInputs = ForcedInputs { forks: 10 };

/// The names of the hosts file (2.2). The forced `enable_plugins` follows the name (4.12).
const HOSTS_NAMES: [&str; 4] = ["hosts", "hosts.ini", "hosts.yml", "hosts.yaml"];

/// The effective file of a folder `ansible.cfg` text, or `None` when the run is refused. `run` is the
/// run folder: `ConfigManager` makes a folder for `local_tmp` in it, so it is a folder of the test.
/// The hosts file of the copy is `hosts.yml`.
fn effective(text: Option<&str>, run: &str) -> Option<String> {
    effective_for("hosts.yml", text, run)
}

/// The same for the hosts file with the name `hosts_name`.
fn effective_for(hosts_name: &str, text: Option<&str>, run: &str) -> Option<String> {
    let entry = text.map(|t| {
        FileEntry::new(RelPath::parse("ansible.cfg", 16).unwrap(), t.as_bytes().to_vec(), FileClass::AnsibleCfg)
    });
    let paths = RunPaths {
        run,
        private: "/secrets/r1",
        inventory: &format!("/work/runs/r1/copy/inventories/production/{hosts_name}"),
        roles: "/work/runs/r1/copy/roles",
        collections_paths: &[],
        sealed: true,
    };
    effective_bytes(entry.as_ref(), &INPUTS, &paths).ok().map(|b| String::from_utf8(b).unwrap())
}

const BASE: &str =
    "# base\n[defaults]\nforks = 5 ; five\nremote_user = deploy\n\n[ssh_connection]\npipelining = True\n";

/// The texts of the corpus of `ansible.cfg`: the hostile payloads, the forms of the INI reader
/// of Python, the files that a value edit gives, and seeded random files.
fn cfg_corpus() -> Vec<(String, String)> {
    let mut texts: Vec<String> = vec![
        // The hostile payloads: a key that is a section line, and the section DEFAULT.
        "[defaults]\nforks = 5\n[zz]x = 1\n".into(),
        "[defaults]\n[zz]x = 1\n[ssh_connection]\n[zz]y = 2\n[inventory]\n[zz]z = 3\n".into(),
        "[defaults]\n[a]b]c = 1\n".into(),
        "[DEFAULT]\nprivate_key_file = /k\n".into(),
        "[defaults]\nforks = 5\n[DEFAULT]\nlog_path = /l\n".into(),
        "[DEFAULT]\ninventory = /i\ncallbacks_enabled = x\n[defaults]\nforks = 5\n".into(),
        // Forms of the section line.
        "[defaults]\nforks = 5\n".into(),
        "  [defaults]\nforks = 5\n".into(),
        "[defaults] ; comment\nforks = 5\n".into(),
        "[defaults] # comment\nforks = 5\n".into(),
        "[ defaults ]\nforks = 5\n".into(),
        "[default]\nforks = 5\n".into(),
        "[DEFAULTS]\nforks = 5\n".into(),
        "[]\nforks = 5\n".into(),
        "[a\nforks = 5\n".into(),
        "[a]]\nforks = 5\n".into(),
        "[[a]\nforks = 5\n".into(),
        "[a]\nforks = 5\n  [zz]x = 1\n".into(),
        "[a]\nforks = 5\n\n  [zz]x = 1\n".into(),
        "[a]\n  [zz]x = 1\n".into(),
        // Rows, comments and continuation lines.
        "[a]\nk = v\nj: w\n".into(),
        "[a]\nk = v ; c\nj = w;x\n".into(),
        "[a]\nk = v\n  more\n\n  again\nj = 1\n".into(),
        "[a]\n; c\n# c\n  ; c\nk = v\n".into(),
        "[a]\nk = v\n  ; c\n  more\n".into(),
        "[a]\nk =\n  more\n".into(),
        "[a]\nk = a = b\n".into(),
        "[a]\nK = v\n".into(),
        "[a]\nk = v\nK = w\n".into(),
        "[a]\n[b]\n[a]\n".into(),
        "[a]\n#k = v\n;k = v\n".into(),
        "k = v\n[a]\n".into(),
        "[a]\nk\n".into(),
        "[a]\n= v\n".into(),
        "[a]\nk e y = v\n".into(),
        "[a]\nk = v\r\nj = w\r\n".into(),
        "\u{feff}[a]\nk = v\n".into(),
        "[a]\nk = \u{e9}\n".into(),
        "[a]\n\u{a0}k = v\n".into(),
        // Python counts the spacing in characters: U+3000 before `k` is one character.
        "[defaults]\n\u{3000}k = 1\n  [zz]\nforks = 3\n".into(),
        "[defaults]\n\u{a0}k = 1\n  more\nforks = 3\n".into(),
        "[defaults]\n\u{2003}\u{2003}k = 1\n  j = 2\n".into(),
        // Rows that ansible-core reads and that the effective file drops.
        "[defaults]\nyaml_valid_extensions = .txt\nforce_valid_group_names = always\nprecedence = groups_plugins_play\n\
         [ssh_connection]\nhost_key_checking = False\n".into(),
        "[a]\nk = v\u{a0}\n".into(),
        "[a]\nk = v\u{2003}\n".into(),
        "[a]\nk\u{85}= v\n".into(),
        "[a]\nk = v\x0c\n".into(),
        "[a]\nk = v\x1f\n".into(),
        "[a]\n\x1ck = v\n".into(),
        "[a]\nk = v\n\u{2028}j = w\n".into(),
        "[a]\nk = v\x0bj = w\n".into(),
        "".into(),
        "# only\n".into(),
    ];
    // Files that a value edit gives. A key or a section that the edit accepts must read as it is.
    let payloads: [(&str, &str, Json); 11] = [
        ("defaults", "[zz]x", Json::Int(1)),
        ("defaults", "[zz]", Json::Int(1)),
        ("defaults", "[a]b]c", Json::Int(1)),
        ("DEFAULT", "private_key_file", Json::Str("/k".into())),
        ("DEFAULT", "inventory", Json::Str("/i".into())),
        ("zz]x", "k", Json::Int(1)),
        ("a[b", "k", Json::Int(1)),
        ("defaults", "#k", Json::Int(1)),
        ("defaults", ";k", Json::Int(1)),
        ("defaults", "forks", Json::Int(7)),
        ("newsection", "k", Json::Str("v".into())),
    ];
    let path = RelPath::parse("ansible.cfg", 16).unwrap();
    for (section, key, new) in payloads {
        let request = EditRequest {
            target: EditTarget::CfgKey { section: section.into(), key: key.into() },
            new,
            expected: None,
            etag: Some(Etag::of(BASE.as_bytes())),
        };
        let etag = Etag::of(BASE.as_bytes());
        if let Ok(EditOutcome::Written { bytes, .. }) =
            edit_value_at(&path, Some(BASE.as_bytes()), Some(&etag), FileClass::AnsibleCfg, &request, &limits())
        {
            texts.push(String::from_utf8(bytes).unwrap());
        }
    }
    // Seeded random files from lines that hold the forms above.
    let lines = [
        "[defaults]",
        "[ssh_connection]",
        "[inventory]",
        "[zz]",
        "[zz]x = 1",
        "[a]b]c = 1",
        "[DEFAULT]",
        "[default]",
        "  [zz]",
        " [zz]x = 1",
        "[x] ; c",
        "[x] # c",
        "[ x ]",
        "private_key_file = /k",
        "ssh_args = -o X",
        "forks = 3",
        "k = v",
        "k: v",
        "k = v ; c",
        "k = v # c",
        "; c",
        "# c",
        "",
        "  cont",
        "\tcont",
        "  [zz]x = 1",
        "key = [a]b",
        "#k = v",
        "[x]y",
        "[x]]",
    ];
    let mut rng = Rng(0x2545_F491_4F6C_DD1D);
    for _ in 0..400 {
        let count = 1 + rng.below(8);
        let picked: Vec<&str> = (0..count).map(|_| lines[rng.below(lines.len())]).collect();
        texts.push(picked.join("\n") + "\n");
    }
    texts.into_iter().enumerate().map(|(i, t)| (format!("cfg-{i}"), t)).collect()
}

/// The folder for the files of one test. The test removes it at the end.
struct Work(PathBuf);

impl Work {
    fn new(name: &str) -> Work {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("cfg-parity-{name}-{}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Work(path)
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Run the script of the Python side. A missing `python3` or ansible-core is a failure.
fn python(mode: &str, work: &Work) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/ci/cfg-parity");
    let site = root.join("site");
    let mut command = Command::new("python3");
    command.arg("-I").arg(root.join("cfg_facts.py")).arg(mode).arg(&work.0);
    if site.is_dir() {
        command.arg(&site);
    }
    command
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", &work.0)
        .env("USER", "pupitre")
        .env("LANG", "C.UTF-8");
    let output = command.output().unwrap_or_else(|e| panic!("python3 does not run: {e}"));
    let text = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    assert!(output.status.success(), "the parity script failed ({mode}):\n{text}");
    eprintln!("{text}");
}

#[test]
fn p2_2_the_cfg_reader_gives_the_rows_that_configparser_gives() {
    let work = Work::new("configparser");
    let corpus = cfg_corpus();
    let mut refused = 0;
    let mut cases = Vec::new();
    for (id, text) in &corpus {
        let rows = read_cfg(text).map(|rows| {
            let items: Vec<String> = rows.iter().map(|(s, k, v)| array(&[js(s), js(k), js(v)])).collect();
            array(&items)
        });
        refused += usize::from(rows.is_none());
        cases.push(format!("{{\"id\":{},\"text\":{},\"rows\":{}}}", js(id), js(text), rows.unwrap_or("null".into())));
    }
    // The hostile payloads are in the corpus and the reader refuses them.
    for text in ["[defaults]\n[zz]x = 1\n", "[defaults]\n[a]b]c = 1\n", "[DEFAULT]\nprivate_key_file = /k\n"] {
        assert!(read_cfg(text).is_none(), "{text:?}");
    }
    assert!(refused > 100 && refused < corpus.len() - 50, "{refused} refused of {}", corpus.len());
    fs::write(work.0.join("cases.json"), format!("{{\"cfg_cases\":{}}}", array(&cases))).unwrap();
    python("configparser", &work);
}

/// The values of the corpus of the INI inventory, one for each line.
const VALUES: &str = r##"22
-5
+5
0
00
007
0644
1.5
1e3
1E3
.5
1.
-.5
+1.5e-3
1e999
True
False
None
true
none
x
a b
'a b'
"it's"
''
""
'a'
"a"
10.0.0.1
1.2.3
10mb
it's
1_000
1_0.5
0x10
0x_1f
0X1F
0o17
0b101
0b2
5j
1.5J
1+2j
1-2j
1 + 2j
1+2
- 5
--5
-inf
inf
nan
...
[1, 2]
[]
{'k': 'v'}
{}
(1, 2)
()
(1)
u'admin'
U"admin"
b'x'
r'x'
f'x'
br'x'
rb'x'
t'x'
'a' 'b'
'''a'''
'a
a'
'a\nb'
'a\'b'
"a\"b"
99999999999999999999999999999999999999
123456789012345678901234567890123456789012345
22 # ssh
None # n
'a' # b
a#b
x # note
0x10#c
1 2
1,2
1,
1, 2
a,b
x,1
'a','b'
None,True
1,...
,
1,,2
2.,
set()
set( )
set(1)
{1,2}
1;2
5m
e5
1e
1e+
.
-
+
-0
+0
0.0
0e0
00.5
0_0
1__0
_1
1_
0b
0x
0xg
-(5)
+(5)
- (5)
-((1.5))
-(0x10)
1+(2j)
1 + ( 2j )
-(1)+(2j)
1e3-(2j)
--(5)
1+(-2j)
a-(b)
web-(1)"##;

/// The hand-written values and the seeded random values.
fn value_corpus() -> Vec<String> {
    let mut values: Vec<String> = VALUES.lines().map(str::to_string).collect();
    let pool = [
        "0", "1", "2", "7", "9", "00", "_", ".", "e", "E", "+", "-", "j", "J", "x", "X", "o", "b", "a", "f", "u", "r",
        "'", "\"", "[", "]", "(", ")", "{", "}", " ", "#", "None", "True", "False", "inf", "nan", "...", "10", "0x",
        "0b1", "1e5", ":", ",", "\\",
    ];
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for _ in 0..700 {
        let count = 1 + rng.below(5);
        let mut value = String::new();
        for _ in 0..count {
            value.push_str(pool[rng.below(pool.len())]);
        }
        values.push(value);
    }
    values
}

/// The answer of the INI reader for one value in a variable of the group `g`, in the form that the script
/// uses: `["int", "31"]`, or `None` for a refused file.
fn ini_value(text: &str, host_line: bool) -> Option<[String; 2]> {
    let ini = if host_line { format!("[g]\nweb-01 a=\"{text}\"\n") } else { format!("[g]\nh\n[g:vars]\nk = {text}\n") };
    let mut map = FileMap::new(layout());
    map.insert(FileEntry::new(
        RelPath::parse("inventories/p/hosts.ini", 16).unwrap(),
        ini.into_bytes(),
        FileClass::Inventory,
    ));
    let model = folder::read(&map, &limits()).unwrap();
    if !model.refused.is_empty() {
        return None;
    }
    let inventory = &model.inventories[0];
    let node = if host_line {
        &inventory.hosts.iter().find(|h| h.name.as_str() == "web-01").unwrap().vars[0].value
    } else {
        &inventory.groups.iter().find(|g| g.name.as_str() == "g").unwrap().vars[0].value
    };
    Some(match &node.value {
        Value::Null => ["null".into(), String::new()],
        Value::Bool(b) => ["bool".into(), b.to_string()],
        Value::Int(i) => ["int".into(), i.to_string()],
        Value::Float(f) => ["float".into(), format!("{f:?}")],
        Value::Str(s) => ["str".into(), s.clone()],
        other => panic!("{text:?}: the INI reader gives {other:?}"),
    })
}

#[test]
fn p2_13_an_ini_value_has_the_type_and_the_value_of_literal_eval() {
    let work = Work::new("literal");
    let mut cases = Vec::new();
    let mut refused = 0;
    for (n, raw) in value_corpus().iter().enumerate() {
        // A line of `[g:vars]` is cut at its ends with `strip`.
        let text = raw.trim();
        if !text.contains('\n') {
            let value = ini_value(text, false);
            refused += usize::from(value.is_none());
            let value = value.map_or("null".to_string(), |[k, v]| array(&[js(&k), js(&v)]));
            cases.push(format!("{{\"id\":\"g-{n}\",\"text\":{},\"value\":{value}}}", js(text)));
        }
        // A host line: the token holds the text with its spaces, after the cut of `shlex`.
        if !raw.contains(['"', '\\', '\n']) && !raw.is_empty() {
            let value = ini_value(raw, true);
            let value = value.map_or("null".to_string(), |[k, v]| array(&[js(&k), js(&v)]));
            cases.push(format!("{{\"id\":\"h-{n}\",\"text\":{},\"value\":{value}}}", js(raw)));
        }
    }
    // These values read back as another type for Ansible, and the reader refuses them.
    for text in ["[1, 2]", "{'k': 'v'}", "u'admin'", "1_0.5", "0x_1f"] {
        assert!(ini_value(text, false).is_none(), "{text:?}");
    }
    assert!(refused > 100, "{refused} refused values");
    fs::write(work.0.join("cases.json"), format!("{{\"value_cases\":{}}}", array(&cases))).unwrap();
    python("literal", &work);
}

#[test]
#[ignore = "needs ansible-core: run tests/ci/cfg-parity.sh"]
fn p4_12_ansible_core_reads_each_forced_option_from_the_effective_file() {
    let work = Work::new("ansible");
    let run = format!("{}/run", work.0.display());
    // The forced rows of a run with no folder file, for each name of the hosts file: the value of each forced
    // option, or `None`. The value of `enable_plugins` follows the name.
    let mut forced_of = Vec::new();
    let mut effective_files = Vec::new();
    for name in HOSTS_NAMES {
        let clean = effective_for(name, None, &run).expect("the effective file of a folder with no ansible.cfg");
        let rows = read_cfg(&clean).expect("the effective file is a valid file");
        let forced: Vec<String> = forced_pairs()
            .map(|(section, key)| {
                let value = rows.iter().find(|(s, k, _)| s == section && k == key).map(|(_, _, v)| js(v));
                format!(
                    "{{\"section\":{},\"key\":{},\"value\":{}}}",
                    js(section),
                    js(key),
                    value.unwrap_or("null".into())
                )
            })
            .collect();
        forced_of.push(format!("{}:{}", js(name), array(&forced)));
        let case =
            |id: &str, bytes: &str| format!("{{\"id\":{},\"inventory\":{},\"bytes\":{}}}", js(id), js(name), js(bytes));
        effective_files.push(case(&format!("none-{name}"), &clean));
        // A folder file that tries to change the plugin and the other readers: the effective file drops it.
        let hostile = "[inventory]\nenable_plugins = yaml, ini\nunparsed_is_failed = False\n[defaults]\nyaml_valid_extensions = .txt\n\
                       force_valid_group_names = always\nprecedence = groups_plugins_play\n\
                       playbook_vars_root = bottom\ncowpath = /usr/bin/perl\nvault_identity_list = x@notes.txt\n\
                       stdout_callback = tree\nfacts_modules = ansible.builtin.command\n\
                       [callback_tree]\ndirectory = /tmp/out\n\
                       [ssh_connection]\nhost_key_checking = False\n";
        let bytes = effective_for(name, Some(hostile), &run).expect("the effective file of a hostile folder file");
        effective_files.push(case(&format!("hostile-{name}"), &bytes));
    }
    let mut refused = 0;
    for (id, text) in cfg_corpus() {
        // The folder reader accepts the text, and then the runner node writes the effective file.
        if read_cfg(&text).is_none() {
            continue;
        }
        match effective(Some(&text), &run) {
            Some(bytes) => effective_files.push(format!(
                "{{\"id\":{},\"inventory\":\"hosts.yml\",\"bytes\":{}}}",
                js(&id),
                js(&bytes)
            )),
            None => refused += 1,
        }
    }
    assert!(effective_files.len() > 50, "{} effective files, {refused} refused", effective_files.len());
    // The table of permitted options with the keyword or the variable of each row (4.12).
    let text_or_null = |text: Option<&str>| text.map_or("null".to_string(), js);
    let permitted: Vec<String> = permitted_rows()
        .map(|row| {
            format!(
                "{{\"section\":{},\"key\":{},\"keyword\":{},\"variable\":{}}}",
                js(row.section),
                js(row.key),
                text_or_null(row.effect.keyword()),
                text_or_null(row.effect.variable())
            )
        })
        .collect();
    let json = format!(
        "{{\"forced\":{{{}}},\"permitted\":{},\"effective\":{}}}",
        forced_of.join(","),
        array(&permitted),
        array(&effective_files)
    );
    fs::write(work.0.join("cases.json"), json).unwrap();
    python("ansible", &work);
}
