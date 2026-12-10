// SPDX-License-Identifier: MIT OR Apache-2.0
//! The command line of a run (4.16) and the variables files (4.14), checked with the shared
//! vector file `tests/vectors/command/vectors.json`. The page reads the same file.

use pupitre_core::cmdline::{CommandInput, build, pupitre_file_bytes, vars_file_bytes};
use pupitre_core::folder::model::{HostName, RelPath};
use pupitre_core::json::{self, Json, ReadLimits};
use pupitre_core::run::{RunMode, RunVarValue};

const VECTORS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/vectors/command/vectors.json");

/// One case of the vector file, with the typed input.
struct Case {
    name: String,
    mode: RunMode,
    inventory: RelPath,
    hosts: Vec<HostName>,
    vars: Vec<RunVarValue>,
    playbook: RelPath,
    private_dir: String,
    argv: Vec<String>,
    display: String,
    vars_file: Option<String>,
}

impl Case {
    fn input(&self) -> CommandInput<'_> {
        CommandInput {
            mode: self.mode,
            inventory_path: &self.inventory,
            hosts: &self.hosts,
            vars: &self.vars,
            playbook: &self.playbook,
            private_dir: &self.private_dir,
        }
    }
}

fn text(value: &Json, key: &str) -> String {
    value.as_object().unwrap()[key].as_str().unwrap().to_string()
}

fn read_case(value: &Json) -> Case {
    let o = value.as_object().unwrap();
    let input = o["input"].as_object().unwrap();
    let get = |k: &str| input[k].as_str().unwrap();
    let strings = |v: &Json| v.as_array().unwrap().iter().map(|s| s.as_str().unwrap().to_string()).collect::<Vec<_>>();
    Case {
        name: text(value, "name"),
        mode: RunMode::from_name(get("mode")).expect("a mode"),
        inventory: RelPath::parse(get("inventory"), 8).unwrap(),
        hosts: strings(&input["hosts"]).iter().map(|h| HostName::parse(h).unwrap()).collect(),
        vars: input["vars"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| RunVarValue { name: text(v, "name"), value: v.as_object().unwrap()["value"].clone() })
            .collect(),
        playbook: RelPath::parse(get("playbook"), 8).unwrap(),
        private_dir: get("private_dir").to_string(),
        argv: o.get("argv").map(strings).unwrap_or_default(),
        display: text(value, "display"),
        vars_file: o.get("vars_file").and_then(|v| v.as_str()).map(str::to_string),
    }
}

fn read_list(key: &str) -> Vec<Case> {
    let bytes = std::fs::read(VECTORS).expect("the vector file");
    let root = json::parse(&bytes, ReadLimits::bytes(8 * 1024 * 1024)).expect("valid JSON");
    root.as_object().unwrap()[key].as_array().unwrap().iter().map(read_case).collect()
}

/// Split a display form as a POSIX shell does: words, single quotes, `\'` and a backslash
/// before a line end. It is enough for the grammar of 4.16.
fn shell_words(display: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut cur = String::new();
    let mut in_word = false;
    let mut chars = display.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                in_word = true;
                for q in chars.by_ref() {
                    if q == '\'' {
                        break;
                    }
                    cur.push(q);
                }
            }
            '\\' => match chars.next() {
                Some('\n') => {}
                Some(other) => {
                    in_word = true;
                    cur.push(other);
                }
                None => panic!("a backslash at the end"),
            },
            c if c.is_whitespace() => {
                if in_word {
                    words.push(std::mem::take(&mut cur));
                    in_word = false;
                }
            }
            c => {
                in_word = true;
                cur.push(c);
            }
        }
    }
    if in_word {
        words.push(cur);
    }
    words
}

#[test]
fn p4_16_the_vector_file_has_every_case_of_the_grammar() {
    let cases = read_list("cases");
    assert!(cases.len() >= 20);
    let names: Vec<&str> = cases.iter().map(|c| c.name.as_str()).collect();
    for needed in [
        "check_no_vars",
        "apply_no_vars",
        "apply_empty_list_and_object",
        "apply_text_with_a_space",
        "apply_text_with_single_quotes",
        "apply_text_with_dollar_and_backtick",
        "apply_long_host_list",
        "check_four_types",
    ] {
        assert!(names.contains(&needed), "{needed}");
    }
    assert!(cases.iter().any(|c| c.mode == RunMode::Check) && cases.iter().any(|c| c.mode == RunMode::Apply));
}

#[test]
fn p4_16_the_display_form_matches_each_vector() {
    for case in read_list("cases") {
        let got = build(&case.input());
        assert_eq!(got.display, case.display, "{}", case.name);
    }
}

#[test]
fn p4_16_the_argv_matches_each_vector() {
    for case in read_list("cases") {
        let got = build(&case.input());
        assert_eq!(got.argv, case.argv, "{}", case.name);
    }
}

#[test]
fn p4_14_the_variables_file_matches_each_vector() {
    for case in read_list("cases") {
        let got = vars_file_bytes(&case.vars).map(|b| String::from_utf8(b).unwrap());
        assert_eq!(got, case.vars_file, "{}", case.name);
    }
}

#[test]
fn p4_16_the_layout_of_the_display_form() {
    for case in read_list("cases") {
        let display = build(&case.input()).display;
        let name = &case.name;
        assert!(!display.ends_with('\n') && !display.ends_with('\\'), "{name}");
        assert!(!display.contains('\r'), "{name}");
        let lines: Vec<&str> = display.split('\n').collect();
        assert!(lines[0].starts_with("ansible-playbook"), "{name}");
        assert!(lines[1].starts_with("  -i "), "{name}");
        assert!(lines[2].starts_with("  --limit "), "{name}");
        let last = lines[lines.len() - 1];
        assert!(last.starts_with("  ") && !last.ends_with('\\'), "{name}");
        // The `-e` block: 4 spaces for a key line, and the backslash only on its last line.
        let block = lines.iter().position(|l| *l == "  -e '{").map(|start| {
            let end = lines.iter().position(|l| *l == "  }' \\").expect("the end of the block");
            (start, end)
        });
        assert_eq!(block.is_some(), !case.vars.is_empty(), "{name}");
        if let Some((start, end)) = block {
            assert_eq!(end - start - 1, case.vars.len(), "{name}");
            for l in &lines[start + 1..end] {
                assert!(l.starts_with("    \"") && !l.ends_with('\\'), "{name}: {l}");
            }
            assert_eq!(end + 2, lines.len(), "{name}");
        }
        // Each other line except the last ends with a space and a backslash.
        for (i, l) in lines.iter().enumerate() {
            let in_block = block.is_some_and(|(s, e)| i >= s && i < e);
            if i + 1 < lines.len() && !in_block {
                assert!(l.ends_with(" \\"), "{name}: {l}");
            }
        }
    }
}

#[test]
fn p4_16_a_check_adds_check_and_diff_and_an_apply_adds_nothing() {
    for case in read_list("cases") {
        let got = build(&case.input());
        let first = got.display.split('\n').next().unwrap();
        match case.mode {
            RunMode::Check => {
                assert_eq!(first, "ansible-playbook --check --diff \\", "{}", case.name);
                assert_eq!(&got.argv[..2], ["--check", "--diff"], "{}", case.name);
            }
            RunMode::Apply => {
                assert_eq!(first, "ansible-playbook \\", "{}", case.name);
                assert_eq!(got.argv[0], "-i", "{}", case.name);
            }
        }
    }
}

#[test]
fn p4_16_the_forced_options_are_never_on_the_command_line() {
    // 4.12: the forced options live in the effective `ansible.cfg`, never in the argv.
    let allowed = ["--check", "--diff", "-i", "--limit", "--extra-vars"];
    for case in read_list("cases") {
        let got = build(&case.input());
        for item in got.argv.iter().filter(|a| a.starts_with('-')) {
            assert!(allowed.contains(&item.as_str()), "{}: {item}", case.name);
        }
        for forced in [
            "--private-key",
            "--vault-password-file",
            "--vault-id",
            "--forks",
            "--connection",
            "--ssh-common-args",
            "--ssh-extra-args",
            "--inventory-file",
            "--user",
            "--become",
            "--ask-pass",
            "--ask-vault-pass",
        ] {
            assert!(!got.display.contains(forced), "{}: {forced}", case.name);
        }
    }
}

#[test]
fn p4_16_the_display_form_never_shows_the_private_folder_or_a_variables_file() {
    for case in read_list("cases") {
        let got = build(&case.input());
        assert!(!got.display.contains(&case.private_dir), "{}", case.name);
        assert!(!got.display.contains("pupitre.json") && !got.display.contains("vars.json"), "{}", case.name);
        assert!(!got.display.contains("pupitre_"), "{}", case.name);
    }
}

#[test]
fn p4_16_the_argv_differs_from_the_display_form_in_two_points_only() {
    for case in read_list("cases") {
        let got = build(&case.input());
        let n = got.argv.len();
        assert_eq!(got.argv[n - 1], case.playbook.as_str(), "{}", case.name);
        assert_eq!(got.argv[n - 3], "--extra-vars", "{}", case.name);
        assert_eq!(got.argv[n - 2], format!("@{}/pupitre.json", case.private_dir), "{}", case.name);
        let has_vars_file = got.argv.contains(&format!("@{}/vars.json", case.private_dir));
        assert_eq!(has_vars_file, !case.vars.is_empty(), "{}", case.name);
        assert_eq!(
            got.argv.iter().filter(|a| *a == "--extra-vars").count(),
            1 + usize::from(has_vars_file),
            "{}",
            case.name
        );
        assert!(got.argv.iter().all(|a| !a.contains('\n')), "{}", case.name);
    }
}

#[test]
fn p4_16_the_round_trip_through_a_shell_gives_the_run_variables() {
    // 4.16, "The round trip": a POSIX shell turns the display form into the arguments of the
    // run, and `json.loads` of the argument of `-e` gives the Run variables.
    for case in read_list("cases") {
        let got = build(&case.input());
        let words = shell_words(&got.display);
        assert_eq!(words[0], "ansible-playbook", "{}", case.name);
        assert_eq!(words.last().unwrap(), case.playbook.as_str(), "{}", case.name);
        let hosts: Vec<&str> = case.hosts.iter().map(|h| h.as_str()).collect();
        let at = words.iter().position(|w| w == "--limit").unwrap();
        assert_eq!(words[at + 1], hosts.join(","), "{}", case.name);
        match words.iter().position(|w| w == "-e") {
            None => assert!(case.vars.is_empty(), "{}", case.name),
            Some(at) => {
                assert_eq!(Some(words[at + 1].clone()), case.vars_file, "{}", case.name);
                let value =
                    json::parse(words[at + 1].as_bytes(), ReadLimits::bytes(8 * 1024 * 1024)).expect(&case.name);
                let object = value.as_object().unwrap();
                assert_eq!(object.len(), case.vars.len(), "{}", case.name);
                for var in &case.vars {
                    assert_eq!(object[&var.name], var.value, "{}: {}", case.name, var.name);
                }
                // The order of the keys in the text is the order of the request.
                let positions: Vec<usize> = case
                    .vars
                    .iter()
                    .map(|v| words[at + 1].find(&format!("    {}: ", json::string_form(&v.name))).unwrap())
                    .collect();
                assert!(positions.windows(2).all(|w| w[0] < w[1]), "{}", case.name);
            }
        }
    }
}

/// The zero-host form is a page form (4.16). The server never builds it. The test derives it
/// from the display form of a run with one host, to read the vector file with the same reader.
fn zero_host_form(case: &Case) -> String {
    let placeholder = HostName::parse("placeholder").unwrap();
    let hosts = [placeholder];
    let input = CommandInput { hosts: &hosts, ..case.input() };
    build(&input)
        .display
        .split('\n')
        .map(|l| {
            if l.starts_with("  --limit ") { "# ".to_string() + "  select at least one host" } else { format!("# {l}") }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn p4_16_the_zero_host_form_is_a_comment_with_the_select_line() {
    let cases = read_list("zero_host");
    assert!(cases.len() >= 3);
    for case in cases {
        assert!(case.hosts.is_empty(), "{}", case.name);
        assert_eq!(zero_host_form(&case), case.display, "{}", case.name);
        assert!(case.display.split('\n').all(|l| l.starts_with("# ")), "{}", case.name);
        assert!(!case.display.contains("--limit"), "{}", case.name);
    }
}

#[test]
fn p4_14_the_variables_file_is_the_block_without_the_bash_quotes() {
    let vars = [
        RunVarValue { name: "a".into(), value: Json::str("it's") },
        RunVarValue { name: "b".into(), value: Json::Bool(true) },
    ];
    let file = String::from_utf8(vars_file_bytes(&vars).unwrap()).unwrap();
    assert_eq!(file, "{\n    \"a\": \"it's\",\n    \"b\": true\n  }");
    assert_eq!(vars_file_bytes(&[]), None);
}

#[test]
fn p4_14_the_pupitre_file_is_canonical_with_three_names() {
    let bytes = pupitre_file_bytes(true, "0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1a42", "/run/pupitre/run/render");
    let expected = "{\n  \"pupitre_check\": true,\n  \"pupitre_render_dir\": \"/run/pupitre/run/render\",\n  \"pupitre_run_id\": \"0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1a42\"\n}\n";
    assert_eq!(String::from_utf8(bytes.clone()).unwrap(), expected);
    let value = json::parse(&bytes, ReadLimits::bytes(4096)).unwrap();
    assert_eq!(json::canonical_difference(&bytes, &value), None);
    let apply = pupitre_file_bytes(false, "x", "/d");
    assert!(String::from_utf8(apply).unwrap().contains("\"pupitre_check\": false,"));
}
