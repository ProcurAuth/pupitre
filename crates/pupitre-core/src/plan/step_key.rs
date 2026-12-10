// SPDX-License-Identifier: MIT OR Apache-2.0
//! The step key (10.9): the reference of the text that the helper and the callback plugin hash.
//!
//! The function of the key lives in `pupitre-runner` as Python text (`src/plan/step_key.py`). The
//! build puts it in the helper and in the plugin. This file holds the same rule in Rust, so a test
//! can compare the two. The server never computes a key: it reads the key of each step in the
//! outline, and the key of each event.
//!
//! The text has one line for each part. Each line ends with a line feed.
//!
//! ```text
//! pupitre-step-key 1
//! play <number of the play, from 1>
//! role <role chain, or nothing>
//! task <file>:<line>
//! via <file>:<line>              (one line for each import and include above the task, nearest first)
//! ```
//!
//! A role chain is `<index>:<name>/<name>...`. The index is the place of the first role in the list
//! `roles` of the play, from 0, or `-` when an import or an include loaded the role. The names go
//! from the outer role to the inner role. A file has the path form of 10.8: relative to the root
//! of the volume, with `/`.

use super::types::StepKey;
use crate::etag::sha256_hex;

/// The first line of the text. A change of the rule changes this number.
pub const KEY_VERSION: &str = "pupitre-step-key 1";

/// A place in a file of the volume.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyPlace {
    /// The path form of 10.8.
    pub file: String,
    /// The line, from 1.
    pub line: u32,
}

impl KeyPlace {
    /// Make a place.
    pub fn new(file: impl Into<String>, line: u32) -> KeyPlace {
        KeyPlace { file: file.into(), line }
    }

    fn text(&self) -> String {
        format!("{}:{}", self.file, self.line)
    }
}

/// The role chain of a task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyRoles {
    /// The place of the first role in the list `roles` of the play, or `None` for a role that an
    /// import or an include loaded.
    pub index: Option<u32>,
    /// The role names, from the outer role to the inner role. At least one.
    pub names: Vec<String>,
}

/// Everything that the key reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyInput {
    /// The number of the play, from 1.
    pub play: u32,
    /// The role chain, or `None` for a task that is in no role.
    pub roles: Option<KeyRoles>,
    /// The place of the task.
    pub task: KeyPlace,
    /// The places of the imports and includes above the task, the nearest first.
    pub via: Vec<KeyPlace>,
}

/// The text that the key hashes.
pub fn key_text(input: &KeyInput) -> String {
    let role = match &input.roles {
        None => String::new(),
        Some(roles) => {
            let index = roles.index.map_or_else(|| "-".to_string(), |n| n.to_string());
            format!("{index}:{}", roles.names.join("/"))
        }
    };
    let mut text = format!("{KEY_VERSION}\nplay {}\nrole {role}\ntask {}\n", input.play, input.task.text());
    for place in &input.via {
        text.push_str("via ");
        text.push_str(&place.text());
        text.push('\n');
    }
    text
}

/// The step key: the SHA-256 of [`key_text`], as 64 lower-case hexadecimal characters.
pub fn step_key(input: &KeyInput) -> StepKey {
    // `sha256_hex` always gives 64 lower-case hexadecimal characters, so `parse` cannot fail.
    StepKey::parse(&sha256_hex(key_text(input).as_bytes())).expect("sha256_hex gives a step key")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> KeyInput {
        KeyInput {
            play: 2,
            roles: Some(KeyRoles { index: Some(0), names: vec!["app".into(), "inner".into()] }),
            task: KeyPlace::new("roles/inner/tasks/main.yml", 7),
            via: vec![KeyPlace::new("roles/app/tasks/main.yml", 3), KeyPlace::new("playbooks/site.yml", 12)],
        }
    }

    /// 10.9: the text of the key, line by line.
    #[test]
    fn p10_9_the_text_of_the_key() {
        assert_eq!(
            key_text(&input()),
            "pupitre-step-key 1\nplay 2\nrole 0:app/inner\ntask roles/inner/tasks/main.yml:7\n\
             via roles/app/tasks/main.yml:3\nvia playbooks/site.yml:12\n"
        );
    }

    /// 10.9: a task in no role has an empty role line. A role that an include loaded has the index `-`.
    #[test]
    fn p10_9_the_role_line() {
        let mut plain = input();
        plain.roles = None;
        plain.via.clear();
        assert!(key_text(&plain).contains("\nrole \n"));
        let mut included = input();
        included.roles = Some(KeyRoles { index: None, names: vec!["app".into()] });
        assert!(key_text(&included).contains("\nrole -:app\n"));
    }

    /// 10.9: the key is 64 lower-case hexadecimal characters, and each part changes it.
    #[test]
    fn p10_9_each_part_changes_the_key() {
        let base = step_key(&input());
        assert_eq!(base.as_str().len(), 64);
        assert_eq!(step_key(&input()), base);
        let mut other = input();
        other.play = 3;
        assert_ne!(step_key(&other), base);
        let mut other = input();
        other.task.line = 8;
        assert_ne!(step_key(&other), base);
        let mut other = input();
        other.via.pop();
        assert_ne!(step_key(&other), base);
        let mut other = input();
        other.roles = None;
        assert_ne!(step_key(&other), base);
    }

    /// 10.9: a known key, computed with the function of the helper on the same text (the test of the
    /// runner `p10_9_the_key_of_the_helper_is_the_key_of_the_reference` compares the two).
    #[test]
    fn p10_9_a_known_key() {
        let text = "pupitre-step-key 1\nplay 1\nrole \ntask playbooks/site.yml:5\n";
        let key =
            step_key(&KeyInput { play: 1, roles: None, task: KeyPlace::new("playbooks/site.yml", 5), via: Vec::new() });
        assert_eq!(key.as_str(), sha256_hex(text.as_bytes()));
        assert_eq!(key.as_str(), KNOWN);
    }

    const KNOWN: &str = "1c961014e0447f111599f753ea5742d65c277789bce7e4068a95814eed9284a6";
}
