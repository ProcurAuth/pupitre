// SPDX-License-Identifier: MIT OR Apache-2.0
//! The rows of the answer of 5.13: each option of the catalog with its value, its source and its
//! place (10.17).
//!
//! The value of an option is the first of these that exists:
//!
//! 1. The forced value (4.12). The source is `pupitre`, and `file` and `line` are `None`.
//! 2. For `forks` only, the value of the folder file. When the folder gives none, the value is
//!    `runner.forks` with the source `pupitre`. `forks` is not a forced row: the folder file can
//!    set it up to `runner.forks`, and the page does not lock it (12.7).
//! 3. The value of the folder file, when the option is permitted (4.12). The source is `file`.
//! 4. The default of ansible-core. The source is `default`. A row of the folder file whose option is
//!    neither forced nor permitted has no effect, so it gives this value (10.17).
//!
//! A folder file that is refused or a vault file gives no row of source `file`: the answer shows
//! the options as if the folder had no file.

use std::collections::BTreeMap;

use super::file;
use super::forced::{self, find};
use super::permitted::is_permitted;
use super::{Catalog, ForcedInputs, OptionRow};
use crate::folder::model::{CfgRow, FileEntry};
use crate::run::OptionSource;

/// The rows of the options, in the order of the catalog.
pub(crate) fn effective(catalog: &Catalog, ansible_cfg: Option<&FileEntry>, inputs: &ForcedInputs) -> Vec<OptionRow> {
    let cfg_rows = file::rows(ansible_cfg).unwrap_or_default();
    let by_place: BTreeMap<(&str, &str), &CfgRow> =
        cfg_rows.iter().map(|row| ((row.section.as_str(), row.key.as_str()), row)).collect();
    let path = ansible_cfg.map(|entry| &entry.path);
    catalog
        .options
        .iter()
        .map(|def| {
            let mut row = OptionRow {
                def: def.clone(),
                value: def.default.clone(),
                set: false,
                source: OptionSource::Default,
                file: None,
                line: None,
                forced: false,
                permitted: is_permitted(&def.section, &def.key),
                why: None,
                in_effect: false,
            };
            let from_file = by_place.get(&(def.section.as_str(), def.key.as_str()));
            if let Some(forced) = find(&def.section, &def.key) {
                row.value = forced::display(forced);
                row.set = true;
                row.source = OptionSource::Pupitre;
                row.forced = true;
                row.why = Some(forced.why.to_string());
            } else if let Some(cfg) = from_file.filter(|_| row.permitted) {
                row.value = cfg.value.clone();
                row.set = true;
                row.source = OptionSource::File;
                row.file = path.cloned();
                row.line = Some(cfg.line);
            } else if def.section == "defaults" && def.key == "forks" {
                row.value = inputs.forks.to_string();
                row.set = true;
                row.source = OptionSource::Pupitre;
            }
            row.in_effect = matches!(row.source, OptionSource::File | OptionSource::Pupitre);
            row
        })
        .collect()
}
