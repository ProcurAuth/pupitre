// SPDX-License-Identifier: MIT OR Apache-2.0
//! The bytes of the effective `ansible.cfg` of a run (4.12, 4.11, 4.17).
//!
//! The runner node writes the forced options of 4.12 and the rows of the folder file whose option is
//! permitted (`permitted.rs`). It writes no other row: the file is a closed list, so a row that the
//! analysis misses never reaches the effective file. The run and the plan helper use this function.
//! It writes the result as `copy/ansible.cfg`. The bytes depend on the folder file and on
//! [`RunPaths`] only, so two calls with the same input give the same bytes (the manifest holds
//! their SHA-256).
//!
//! The file has this form:
//!
//! - One comment line, then a blank line.
//! - The sections in the order of their first kept row in the folder file, then the sections that the
//!   forced options add, in the order of the table of 4.12.
//! - In a section, the keys in the order of the folder file, then the keys that the forced
//!   options add. A forced option that the folder file has keeps the place of its row.
//! - A forced option with no value has no row. The file does not hold the row of the folder file
//!   either (`Val::Unset` in `forced.rs`).
//! - A section with no row is not written.
//! - One blank line between two sections.
//! - A row is `key = value`. A value on more than one line has its next lines with four spaces.
//!   The comments of the folder file are not kept.
//!
//! The function reads the written bytes again with the reader of the folder file. When the rows
//! differ from the rows that it wrote, the file is refused (`CfgError::Refused`, 4.12). So the
//! forced rows keep their section and their key, whatever the folder file holds.

use std::fmt;

use super::ForcedInputs;
use super::file::{self, Unreadable};
use super::forced::{self, FORCED};
use super::permitted::{self, forks_fit};
use crate::folder::model::{FileClass, FileEntry, RelPath};

/// The first line of the file.
const HEADER: &str = "# The effective ansible.cfg of a Pupitre run. Pupitre wrote this file.";

/// The places of one run that the forced options of 4.12 use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunPaths<'a> {
    /// The run folder (`<run>` of 4.11).
    pub run: &'a str,
    /// The private folder of the run (`<private>` of 4.11).
    pub private: &'a str,
    /// The inventory file of the copy: the value of `inventory`.
    pub inventory: &'a str,
    /// The roles folder of the copy: the value of `roles_path`.
    pub roles: &'a str,
    /// `runner.collections_paths` (6.12): empty gives `<run>/empty`.
    pub collections_paths: &'a [String],
    /// True when the run has sealed inputs, so `vault-pass` exists in the private folder (4.15).
    pub sealed: bool,
}

/// The reason why the effective file cannot be made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CfgError {
    /// The folder file breaks a rule of 2.7. The run is refused before this step (4.8).
    Refused,
    /// The folder file is a vault file. Ansible cannot read it (2.6).
    Vault,
    /// The folder file sets `forks` to a value that is not a decimal integer at most
    /// `runner.forks`. Pupitre does not change it (4.12).
    Forks {
        /// The text of the value.
        value: String,
        /// The value of `runner.forks`.
        max: u32,
    },
}

impl fmt::Display for CfgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CfgError::Refused => f.write_str("ansible.cfg is a refused file"),
            CfgError::Vault => f.write_str("ansible.cfg is a vault file"),
            CfgError::Forks { value, max } => {
                write!(f, "forks in ansible.cfg must be a decimal integer from 0 to {max}, found {value:?}")
            }
        }
    }
}

impl std::error::Error for CfgError {}

impl From<Unreadable> for CfgError {
    fn from(why: Unreadable) -> CfgError {
        match why {
            Unreadable::Refused => CfgError::Refused,
            Unreadable::Vault => CfgError::Vault,
        }
    }
}

/// One section of the output with its rows.
struct Section {
    name: String,
    rows: Vec<(String, String)>,
}

/// Set a value in the sections: replace the value of a row, or add the row at the end of its
/// section. The function adds the section when it is absent.
fn set(sections: &mut Vec<Section>, section: &str, key: &str, value: String) {
    let at = match sections.iter().position(|s| s.name == section) {
        Some(at) => at,
        None => {
            sections.push(Section { name: section.to_string(), rows: Vec::new() });
            sections.len() - 1
        }
    };
    let rows = &mut sections[at].rows;
    match rows.iter_mut().find(|(k, _)| k == key) {
        Some(row) => row.1 = value,
        None => rows.push((key.to_string(), value)),
    }
}

/// Remove a row: a forced option that has no value (`Val::Unset`) replaces the value of the folder
/// file with nothing.
fn unset(sections: &mut [Section], section: &str, key: &str) {
    if let Some(s) = sections.iter_mut().find(|s| s.name == section) {
        s.rows.retain(|(k, _)| k != key);
    }
}

/// The value of `forks` for the run (4.12): the folder value when it is a decimal integer at most
/// `max`, else `max` when the folder gives none. A value above `max` is an error.
fn forks(sections: &[Section], max: u32) -> Result<String, CfgError> {
    let row = sections.iter().find(|s| s.name == "defaults").and_then(|s| s.rows.iter().find(|(k, _)| k == "forks"));
    match row {
        None => Ok(max.to_string()),
        Some((_, value)) => {
            // The same test as the rule A17 of the analysis.
            if forks_fit(value, max) { Ok(value.clone()) } else { Err(CfgError::Forks { value: value.clone(), max }) }
        }
    }
}

/// The bytes of `copy/ansible.cfg` (4.12): the forced options and the rows of the folder file whose option
/// is permitted. A row of a forced option keeps its place and takes the forced value. The function drops each
/// other row of the folder file, also a row of an unknown section.
///
/// `folder_cfg` is the `ansible.cfg` of the folder, or `None` when the folder has none. The
/// function gives an error when the file is refused or a vault file, or when `forks` is above
/// `runner.forks`: the run does not start then (4.8, 9.3).
pub fn effective_bytes(
    folder_cfg: Option<&FileEntry>,
    forced_inputs: &ForcedInputs,
    paths: &RunPaths<'_>,
) -> Result<Vec<u8>, CfgError> {
    let mut sections: Vec<Section> = Vec::new();
    for row in file::rows(folder_cfg)? {
        // A row of a forced option keeps its place: the forced value replaces it. No other row passes.
        if forced::is_forced(&row.section, &row.key) || permitted::is_permitted(&row.section, &row.key) {
            set(&mut sections, &row.section, &row.key, row.value);
        }
    }
    let forks = forks(&sections, forced_inputs.forks)?;
    for row in FORCED {
        match forced::value(row, paths) {
            Some(value) => set(&mut sections, row.section, row.key, value),
            None => unset(&mut sections, row.section, row.key),
        }
    }
    set(&mut sections, "defaults", "forks", forks);
    let bytes = write(&sections).into_bytes();
    check_written(&sections, &bytes)?;
    Ok(bytes)
}

/// Read the written file again with the reader of the folder file (4.12). The rows must be the
/// rows that the function wrote, in the same order. Another result is a refused file.
fn check_written(sections: &[Section], bytes: &[u8]) -> Result<(), CfgError> {
    let path = RelPath::parse("ansible.cfg", 1).map_err(|_| CfgError::Refused)?;
    let entry = FileEntry::new(path, bytes.to_vec(), FileClass::AnsibleCfg);
    let read = file::rows(Some(&entry))?;
    let wrote = sections
        .iter()
        .flat_map(|s| s.rows.iter().map(move |(key, value)| (s.name.as_str(), key.as_str(), value.as_str())));
    let same = read.len() == wrote.clone().count()
        && read.iter().zip(wrote).all(|(r, w)| (r.section.as_str(), r.key.as_str(), r.value.as_str()) == w);
    if same { Ok(()) } else { Err(CfgError::Refused) }
}

/// Write the sections as text.
fn write(sections: &[Section]) -> String {
    let mut out = String::from(HEADER);
    out.push('\n');
    for section in sections.iter().filter(|s| !s.rows.is_empty()) {
        out.push_str("\n[");
        out.push_str(&section.name);
        out.push_str("]\n");
        for (key, value) in &section.rows {
            out.push_str(key);
            let mut lines = value.split('\n');
            let first = lines.next().unwrap_or("");
            if first.is_empty() {
                out.push_str(" =\n");
            } else {
                out.push_str(" = ");
                out.push_str(first);
                out.push('\n');
            }
            for line in lines {
                if !line.is_empty() {
                    out.push_str("    ");
                    out.push_str(line);
                }
                out.push('\n');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn section(name: &str, rows: &[(&str, &str)]) -> Section {
        Section { name: name.into(), rows: rows.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect() }
    }

    #[test]
    fn p4_12_the_written_file_reads_back_as_the_rows_that_the_function_wrote() {
        let sections =
            [section("defaults", &[("forks", "5"), ("a", "x\n\ny")]), section("ssh_connection", &[("b", "")])];
        assert_eq!(check_written(&sections, write(&sections).as_bytes()), Ok(()));
    }

    #[test]
    fn p4_12_a_written_row_that_reads_back_in_another_place_is_a_refused_file() {
        // Python reads the key `[zz]x` as the section `zz`: the reader of the folder file reads it as the same.
        let sections = [section("defaults", &[("[zz]x", "1"), ("forks", "5")])];
        assert_eq!(check_written(&sections, write(&sections).as_bytes()), Err(CfgError::Refused));
        // A key that starts with # is a comment line: the row is lost.
        let sections = [section("defaults", &[("#k", "1")])];
        assert_eq!(check_written(&sections, write(&sections).as_bytes()), Err(CfgError::Refused));
        // The rows of the section DEFAULT go to each section.
        let sections = [section("DEFAULT", &[("private_key_file", "/k")])];
        assert_eq!(check_written(&sections, write(&sections).as_bytes()), Err(CfgError::Refused));
    }
}
