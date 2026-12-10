// SPDX-License-Identifier: MIT OR Apache-2.0
//! The Ansible options and the effective `ansible.cfg` (4.12, 10.17).
//!
//! | File | Content |
//! | --- | --- |
//! | `data.rs` | The catalog of each supported ansible-core version, read from `data/options/` |
//! | `forced.rs` | The forced options of 4.12, with their values and their reasons |
//! | `permitted.rs` | The permitted options of 4.12 and [`a17_refusals`], the rule `A17` |
//! | `rows.rs` | [`effective`]: the rows of the answer of 5.13 |
//! | `bytes.rs` | [`effective_bytes`]: the bytes of `copy/ansible.cfg` of a run |
//! | `file.rs` | The rows of the `ansible.cfg` of the folder |
//!
//! The data files come from `tools/options/gen.sh`. The catalog lists each option that has an
//! `ini` entry in ansible-core: the base options and the options of the connection plugin `ssh`.

mod bytes;
mod data;
#[cfg(test)]
mod docs_tables;
mod file;
mod forced;
mod permitted;
mod rows;

pub use bytes::{CfgError, RunPaths, effective_bytes};
pub use forced::{forced_pairs, is_forced};
pub use permitted::{Effect, Permitted, Refusal, RefusalReason, a17_refusals, is_permitted, permitted_rows};

use crate::folder::model::{FileEntry, RelPath};
use crate::run::OptionSource;

/// One option that ansible-core knows (10.17).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptionDef {
    /// The section of `ansible.cfg`.
    pub section: String,
    /// The key.
    pub key: String,
    /// The type name of ansible-core, for example `int`.
    pub type_name: String,
    /// The permitted values, or `None`.
    pub choices: Option<Vec<String>>,
    /// The default of ansible-core, as text.
    pub default: String,
    /// The meaning, as text.
    pub meaning: String,
}

/// The options of one version of ansible-core (10.17).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Catalog {
    /// The version of ansible-core, for example `2.19.4`.
    pub ansible: String,
    /// The options, in the byte order of `section` and `key`.
    pub options: Vec<OptionDef>,
}

/// The values of the runner that the forced options use (4.12).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForcedInputs {
    /// `runner.forks`: the value of `forks` when the folder gives none, and its upper bound.
    pub forks: u32,
}

/// One row of the answer of 5.13: an option with its value, its source and its place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptionRow {
    /// The definition of the option.
    pub def: OptionDef,
    /// The value in effect, as text.
    pub value: String,
    /// True when the option has a value in a file or in the forced options.
    pub set: bool,
    /// The source of the value.
    pub source: OptionSource,
    /// The file of the value, when `source` is `file`.
    pub file: Option<RelPath>,
    /// The line of the value, when `source` is `file`.
    pub line: Option<u32>,
    /// True for a forced option (4.12).
    pub forced: bool,
    /// True when the folder `ansible.cfg` can set the option (4.12). A forced option is not permitted.
    pub permitted: bool,
    /// The reason of a forced option (4.12).
    pub why: Option<String>,
    /// True when the option applies to a run.
    pub in_effect: bool,
}

/// The catalog of options for a version of ansible-core, or `None` for a version that the
/// catalog does not cover. The catalog of a release line, for example `2.19`, serves each patch
/// version of the line. A text that is not a version gives `None`.
pub fn catalog(ansible_version: &str) -> Option<&'static Catalog> {
    data::catalog(ansible_version)
}

/// The options in effect: the catalog, the `ansible.cfg` of the folder and the forced options
/// (4.12, 10.17).
pub fn effective(catalog: &Catalog, ansible_cfg: Option<&FileEntry>, forced: &ForcedInputs) -> Vec<OptionRow> {
    rows::effective(catalog, ansible_cfg, forced)
}
