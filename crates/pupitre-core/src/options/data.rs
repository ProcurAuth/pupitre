// SPDX-License-Identifier: MIT OR Apache-2.0
//! The catalog data: one file for each supported release line of ansible-core.
//!
//! `tools/options/gen.sh` writes the files of `data/options/`. Each file is a JSON object with the
//! member `ansible` (the exact version of the run of the tool) and the member `options`. A row of
//! `options` has `section`, `key`, `type`, `default` and `meaning` as text, and `choices` as a list
//! of text when the option has a closed list of values. The build holds the bytes with
//! `include_bytes!`, and the first call of [`catalog`] reads them with the strict reader (2.5).

use std::sync::OnceLock;

use super::{Catalog, OptionDef};
use crate::json::{self, Json, ReadLimits};

/// The release lines and their data, in the order of the lines.
const FILES: [(&str, &[u8]); 3] = [
    ("2.19", include_bytes!("../../data/options/2.19.json")),
    ("2.20", include_bytes!("../../data/options/2.20.json")),
    ("2.21", include_bytes!("../../data/options/2.21.json")),
];

/// The most bytes of one data file.
const MAX_BYTES: usize = 4 * 1024 * 1024;

/// The release line of a version text: the text before the second dot, when the version has the
/// form `2.<number>` or `2.<number>.<more>`.
fn line_of(version: &str) -> Option<&str> {
    let mut parts = version.splitn(3, '.');
    let major = parts.next()?;
    let minor = parts.next()?;
    if major != "2" || minor.is_empty() || !minor.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    // The third part, when it exists, starts with a digit: `2.19.4`, `2.19.4rc1`.
    if parts.next().is_some_and(|rest| !rest.as_bytes().first().is_some_and(u8::is_ascii_digit)) {
        return None;
    }
    Some(&version[..major.len() + 1 + minor.len()])
}

/// Read one data file. A file that breaks the form gives `None`.
fn read(bytes: &[u8]) -> Option<Catalog> {
    let doc = json::parse(bytes, ReadLimits::bytes(MAX_BYTES)).ok()?;
    let root = doc.as_object()?;
    let ansible = root.get("ansible")?.as_str()?.to_string();
    let mut options = Vec::new();
    for item in root.get("options")?.as_array()? {
        let row = item.as_object()?;
        let text = |name: &str| row.get(name).and_then(Json::as_str).map(str::to_string);
        let choices = match row.get("choices") {
            None => None,
            Some(list) => {
                Some(list.as_array()?.iter().map(|c| c.as_str().map(str::to_string)).collect::<Option<Vec<_>>>()?)
            }
        };
        options.push(OptionDef {
            section: text("section")?,
            key: text("key")?,
            type_name: text("type")?,
            choices,
            default: text("default")?,
            meaning: text("meaning")?,
        });
    }
    // The order of the catalog is the byte order of `section` and `key`, without a repeat.
    let sorted = options
        .windows(2)
        .all(|w| (w[0].section.as_bytes(), w[0].key.as_bytes()) < (w[1].section.as_bytes(), w[1].key.as_bytes()));
    sorted.then_some(Catalog { ansible, options })
}

/// The catalogs that load. A data file that does not load gives no catalog, so its line gives
/// `None`. A test proves that each file loads.
fn all() -> &'static [(&'static str, Catalog)] {
    static ALL: OnceLock<Vec<(&'static str, Catalog)>> = OnceLock::new();
    ALL.get_or_init(|| FILES.iter().filter_map(|(line, bytes)| read(bytes).map(|c| (*line, c))).collect())
}

/// The catalog of the release line of a version, or `None`.
pub(crate) fn catalog(version: &str) -> Option<&'static Catalog> {
    let line = line_of(version)?;
    all().iter().find(|(l, _)| *l == line).map(|(_, c)| c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p10_17_the_line_of_a_version() {
        assert_eq!(line_of("2.19.4"), Some("2.19"));
        assert_eq!(line_of("2.19"), Some("2.19"));
        assert_eq!(line_of("2.21.0rc1"), Some("2.21"));
        assert_eq!(line_of("2.20.11"), Some("2.20"));
        for bad in ["", "2", "2.", "2.x", "3.19.4", "2.19.", "2.19.x", "2.19rc1", "v2.19", " 2.19", "2.1 9", "2.-1"] {
            assert_eq!(line_of(bad), None, "{bad:?}");
        }
    }
}
