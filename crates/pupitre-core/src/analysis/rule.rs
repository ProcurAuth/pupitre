// SPDX-License-Identifier: MIT OR Apache-2.0
//! The rules of part 9: the table of 9.3 and the problem that one rule makes (9.12).
//!
//! The ids `A4`, `A11`, `A12` and `A13` are not used (9.3). The text of a problem is fixed. It never
//! holds a value of the file, so a log line or an answer never leaks a secret.

use crate::problem::Problem;

/// One rule of 9.3. The order is the order of the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rule {
    /// Allowed modules.
    A1,
    /// No local_action.
    A2,
    /// No delegate_to or connection.
    A3,
    /// No local hosts.
    A5,
    /// Allowed lookups.
    A6,
    /// Safe expressions.
    A7,
    /// Literal file sources.
    A8,
    /// Literal role names.
    A9,
    /// Refused play keywords.
    A10,
    /// Protected variables.
    A14,
    /// No Jinja header.
    A15,
    /// No remote_user below the play.
    A16,
    /// Permitted ansible.cfg options.
    A17,
    /// No links or devices.
    F1,
    /// Files stay in the folder.
    F2,
    /// File size.
    F3,
    /// File names.
    F4,
    /// Readable text.
    F5,
    /// No code folders.
    F6,
}

/// The text of one row of the table of 9.3.
struct Row {
    id: &'static str,
    name: &'static str,
    what: &'static str,
    why: &'static str,
    change: &'static str,
}

impl Rule {
    /// The closed list of the rules, in the order of the table of 9.3.
    pub const ALL: [Rule; 19] = [
        Rule::A1,
        Rule::A2,
        Rule::A3,
        Rule::A5,
        Rule::A6,
        Rule::A7,
        Rule::A8,
        Rule::A9,
        Rule::A10,
        Rule::A14,
        Rule::A15,
        Rule::A16,
        Rule::A17,
        Rule::F1,
        Rule::F2,
        Rule::F3,
        Rule::F4,
        Rule::F5,
        Rule::F6,
    ];

    fn row(self) -> Row {
        let (id, name, what, why, change) = match self {
            Rule::A1 => (
                "A1",
                "Allowed modules",
                "The module of a task is not in playbooks.modules (6.13).",
                "Pupitre cannot know what an unknown module changes, so it cannot show a plan or a difference.",
                "Use a module of the list. Ask the operator to add a module that you need.",
            ),
            Rule::A2 => (
                "A2",
                "No local_action",
                "A task uses local_action or action. A task has an args that is not a mapping. The text form k=v of the arguments of a module holds a backslash, a key two times, {%, %}, {# or #}. A quote between {{ and }} in such a text also gives A2. So does a white space other than the space and the line end.",
                "local_action runs a module on the runner node. The form action hides the module name or its arguments. For a k=v text, ansible-core decodes the escapes, so \\x3d is a = for it. ansible-core also keeps the last value of a key, and it cuts the words with its own rules.",
                "Write the module as the key of the task, and its arguments as a mapping.",
            ),
            Rule::A3 => (
                "A3",
                "No delegate_to or connection",
                "A task, a block or a role uses delegate_to, delegate_facts or connection. A play connection is not local or ssh.",
                "A task that leaves the hosts of the play is outside the run.",
                "Remove the keyword. Put the work in its own play.",
            ),
            Rule::A5 => (
                "A5",
                "No local hosts",
                "The hosts of a play names localhost, 127.0.0.1 or ::1.",
                "The implicit local host is not an inventory host. A run cannot lock it or limit it.",
                "Name a host or a group of the inventory. Add connection: local to the play.",
            ),
            Rule::A6 => (
                "A6",
                "Allowed lookups",
                "An expression calls lookup, query or q with a name that is not in playbooks.lookups (6.13).",
                "A lookup runs code on the runner node.",
                "Use a lookup of the list, or remove it.",
            ),
            Rule::A7 => (
                "A7",
                "Safe expressions",
                "An expression has a form that the analysis cannot follow: __, the filter attr, a name such as self, or a template statement that reads a file.",
                "These forms reach objects or files that the analysis cannot follow.",
                "Write the expression with plain names, attributes and filters.",
            ),
            Rule::A8 => (
                "A8",
                "Literal file sources",
                "A file that a task reads on the runner node is not a literal relative path to a file of the folder.",
                "Pupitre cannot read the file in advance, so it cannot copy it or show the plan.",
                "Write the path as plain text, such as templates/app.conf.j2. Choose between two files with when: on two tasks.",
            ),
            Rule::A9 => (
                "A9",
                "Literal role names",
                "A role name in roles, include_role, import_role or meta/main.yml is not a literal text. A role name with no . that names no folder of roles with a file that is not refused (2.2). A role name with a . when a folder of that name holds a file. The places are next to a playbook, in the role that names it, and the root of the folder. A tasks_from, vars_from, defaults_from or handlers_from that is not a literal file name.",
                "Pupitre cannot find the files of the role in advance. When the roles folder has no such role, ansible-core looks in other folders.",
                "Write the role name and the file name as plain text. Put the role in the roles folder.",
            ),
            Rule::A10 => (
                "A10",
                "Refused play keywords",
                "A play, a block, a task or a role meta file uses import_playbook, collections or module_defaults. A play uses validate_argspec.",
                "These keywords load or change code that the analysis cannot follow.",
                "Remove the keyword. Use import_tasks or a role.",
            ),
            Rule::A14 => (
                "A14",
                "Protected variables",
                "A task sets a name that starts with ansible_ or uses add_host. A file sets a refused connection variable or a name that starts with pupitre_.",
                "These variables change the connection of the run or the variables of Pupitre.",
                "Set an ansible_ variable in the inventory. Remove a variable of 9.5 or a pupitre_ name.",
            ),
            Rule::A15 => (
                "A15",
                "No Jinja header",
                "A template or a string has #jinja2:, or a template task changes a delimiter.",
                "A header or a delimiter changes how Ansible reads a template.",
                "Remove the header or the argument.",
            ),
            Rule::A16 => (
                "A16",
                "No remote_user below the play",
                "A task, a block or a role entry sets remote_user.",
                "A run has one SSH user for each host (4.13).",
                "Set remote_user on the play, or set ansible_user on the host.",
            ),
            Rule::A17 => (
                "A17",
                "Permitted ansible.cfg options",
                "ansible.cfg sets an option that is neither forced nor permitted (4.12). ansible.cfg sets forks above runner.forks (6.12).",
                "Another option can load code, run a program, read a file or change how Ansible reads the folder. Pupitre does not change a value to make it fit.",
                "Remove the row. Use the keyword or the variable that 4.12 names. Set forks at or below the limit.",
            ),
            Rule::F1 => (
                "F1",
                "No links or devices",
                "The file is a symbolic link, a device or a hard link.",
                "A link can point outside the folder.",
                "Replace the link by a copy of the file.",
            ),
            Rule::F2 => (
                "F2",
                "Files stay in the folder",
                "The path leaves the folder with .., an absolute path or a link.",
                "Pupitre cannot read the file in advance.",
                "Put the file in the folder.",
            ),
            Rule::F3 => (
                "F3",
                "File size",
                "The file is above limits.max_file_bytes (6.14).",
                "A large file is not text that a person edits.",
                "Split the file.",
            ),
            Rule::F4 => (
                "F4",
                "File names",
                "The name is not permitted by 2.1.",
                "A closed name rule keeps paths and displays safe.",
                "Rename the file.",
            ),
            Rule::F5 => (
                "F5",
                "Readable text",
                "A file that fails the text rules (2.4) or the YAML reader (2.5). A vault file of code (9.9).",
                "Pupitre cannot read the file as Ansible reads it.",
                "Fix the text, or fix the YAML. Keep a vault file only for values and data.",
            ),
            Rule::F6 => (
                "F6",
                "No code folders",
                "The file is in a folder or is a file of 9.11.",
                "A code folder loads code on the runner node. A variables folder next to a playbook loads values that 10.13 does not show.",
                "Remove the folder or the file. Use a role and the permitted modules.",
            ),
        };
        Row { id, name, what, why, change }
    }

    /// The id of the rule, for example `A8`.
    pub fn id(self) -> &'static str {
        self.row().id
    }

    /// The short name of the rule.
    pub fn name(self) -> &'static str {
        self.row().name
    }

    /// What the rule refuses.
    pub fn what(self) -> &'static str {
        self.row().what
    }

    /// Why the rule exists.
    pub fn why(self) -> &'static str {
        self.row().why
    }

    /// What the author does to fix the problem.
    pub fn change(self) -> &'static str {
        self.row().change
    }

    /// The rule of an id, or `None`.
    pub fn from_id(id: &str) -> Option<Rule> {
        Rule::ALL.into_iter().find(|rule| rule.id() == id)
    }

    /// The problem of this rule at a line of a file (9.12).
    pub fn problem(self, file: &str, line: u32) -> Problem {
        let row = self.row();
        Problem {
            file: file.to_string(),
            line: line.max(1),
            rule: row.id.to_string(),
            title: row.what.to_string(),
            change: row.change.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p9_3_the_ids_are_the_ids_of_the_table() {
        let ids: Vec<&str> = Rule::ALL.iter().map(|r| r.id()).collect();
        assert_eq!(
            ids,
            [
                "A1", "A2", "A3", "A5", "A6", "A7", "A8", "A9", "A10", "A14", "A15", "A16", "A17", "F1", "F2", "F3",
                "F4", "F5", "F6"
            ]
        );
        // The ids A4, A11, A12 and A13 are not used.
        for unused in ["A4", "A11", "A12", "A13"] {
            assert!(Rule::from_id(unused).is_none());
        }
        for rule in Rule::ALL {
            assert_eq!(Rule::from_id(rule.id()), Some(rule));
            assert!(!rule.what().is_empty() && !rule.why().is_empty() && !rule.change().is_empty());
        }
    }

    #[test]
    fn p9_12_a_problem_has_the_five_members() {
        let p = Rule::A8.problem("playbooks/site.yml", 0);
        assert_eq!(p.file, "playbooks/site.yml");
        assert_eq!(p.line, 1);
        assert_eq!(p.rule, "A8");
        assert!(!p.title.is_empty() && !p.change.is_empty());
    }
}
