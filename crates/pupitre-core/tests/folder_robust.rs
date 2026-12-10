// SPDX-License-Identifier: MIT OR Apache-2.0
//! The reader never panics and never reads two ways: a seeded mutation of each kind of file (2.2,
//! 2.7). A mutated file either gives a model or is a refused file with at least one problem.

mod folder_support;

use folder_support::{Rng, limits, texts};
use pupitre_core::folder::{self};

const ALPHABET: &[&str] = &[
    "[",
    "]",
    ":",
    "=",
    "#",
    ";",
    "'",
    "\"",
    "\\",
    "\n",
    "\n",
    " ",
    "\t",
    "-",
    "?",
    "!",
    "&",
    "*",
    "{",
    "}",
    ",",
    "|",
    ">",
    "a",
    "all",
    "children",
    "vars",
    "hosts",
    "ungrouped",
    "web-01",
    "1",
    "0x1",
    "True",
    "\u{e9}",
    "\r",
    "\u{0}",
    "\u{202e}",
    "$ANSIBLE_VAULT;",
];

fn mutate(rng: &mut Rng, text: &str) -> String {
    let mut chars: Vec<char> = text.chars().collect();
    for _ in 0..1 + rng.below(3) {
        let at = if chars.is_empty() { 0 } else { rng.below(chars.len() + 1) };
        match rng.below(3) {
            0 => {
                let piece: Vec<char> = ALPHABET[rng.below(ALPHABET.len())].chars().collect();
                chars.splice(at..at, piece);
            }
            1 if at < chars.len() => {
                chars.remove(at);
            }
            _ if at < chars.len() => {
                let piece: Vec<char> = ALPHABET[rng.below(ALPHABET.len())].chars().collect();
                chars.splice(at..=at, piece);
            }
            _ => {}
        }
    }
    chars.into_iter().collect()
}

const SEEDS: &[(&str, &str)] = &[
    (
        "inventories/p/hosts.ini",
        "solo\n[web]\nweb-01 a=1 b=\"x y\"\n[db:children]\nprimary\n[primary]\ndb-01\n[db:vars]\nk = v\n",
    ),
    (
        "inventories/p/hosts.yml",
        "all:\n  vars:\n    r: eu\n  children:\n    web:\n      hosts:\n        web-01:\n          p: 1\n",
    ),
    ("inventories/p/group_vars/web.yml", "---\na: 1\nb: !vault |\n  $ANSIBLE_VAULT;1.1;AES256\n  31\nc: [1, 2]\n"),
    ("playbooks/site.yml", "---\n- name: x\n  hosts: all\n  tasks: []\n"),
    ("ansible.cfg", "[defaults]\nforks = 5 ; c\nname: v\n  more\n[ssh_connection]\npipelining = True\n"),
    ("roles/app/tasks/main.yml", "- name: t\n  debug: {msg: hi}\n"),
];

#[test]
fn p2_7_a_mutated_file_never_makes_the_reader_panic_and_the_result_is_stable() {
    let mut rng = Rng::new(20_261_209);
    let (mut models, mut refused) = (0usize, 0usize);
    for round in 0..3000 {
        let (path, text) = SEEDS[round % SEEDS.len()];
        let mutated = mutate(&mut rng, text);
        let files = texts(&[(path, &mutated)]);
        let first = folder::read(&files, &limits()).expect("a small file is inside the limits");
        let second = folder::read(&files, &limits()).unwrap();
        assert_eq!(first, second, "{path}: {mutated:?}");
        for file in &first.refused {
            assert!(!file.problems.is_empty(), "{path}: {mutated:?}");
            assert!(file.problems.iter().all(|p| p.file == file.path && p.line >= 1 && p.rule.starts_with('F')));
        }
        if first.refused.is_empty() { models += 1 } else { refused += 1 }
    }
    // The mutations reach both outcomes.
    assert!(models > 100 && refused > 100, "models {models}, refused {refused}");
}
