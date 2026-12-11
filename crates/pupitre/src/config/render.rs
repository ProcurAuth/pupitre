// SPDX-License-Identifier: MIT OR Apache-2.0
//! The text outputs of the configuration: `print-config` (6.22) and `print-reference` (6.23).

use hclconf::{MarkdownSpec, Profile};

use super::keys::SCHEMA;
use super::model::StorageProfile;
use super::{DERIVED_SOURCE, LoadedConfig};

/// The format of `print-reference`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReferenceFormat {
    /// A complete configuration file of a profile.
    Hcl,
    /// The reference document `docs/configuration-reference.md`.
    Markdown,
}

/// One line of `print-config` for each entry (6.22).
pub fn render_entries(entries: &[super::EffectiveEntry]) -> String {
    let mut out = String::new();
    for entry in entries {
        if entry.source == DERIVED_SOURCE {
            // The profile shows as a bare word. The derived name of the server shows in quotes (6.22).
            let value = if entry.key == "storage.profile" { entry.value.trim_matches('"') } else { &entry.value };
            out.push_str(&format!("{} = {} (derived)\n", entry.key, value));
        } else {
            out.push_str(&format!("{} = {}  # {}\n", entry.key, entry.value, entry.source));
        }
    }
    out
}

/// The effective configuration: one line for each key that has a value, in the order of the
/// table of keys (6.22).
pub fn render_print_config(loaded: &LoadedConfig) -> String {
    render_entries(&loaded.effective)
}

const INTRO: [&str; 6] = [
    "This document is the reference of the configuration keys of Pupitre. It is part of part 6 of the specification. The command `pupitre print-reference --format markdown` generates it from the table of keys in the code. Do not edit it by hand.",
    "Pupitre reads one HCL file. The file is the only source of the configuration. A key whose description gives a default can be absent: the default then applies, and `print-config` shows the source `default`. A key whose description says that it is optional can be absent too: it has no effect, and `print-config` prints no line for it. Each other key that applies is necessary, and each key that does not apply is forbidden.",
    "The column Forms uses three letters. V is a value in the file. E is `<name>_env`, the name of an environment variable. F is `<name>_file`, the absolute path of a file. Give exactly one form for each key. A secret accepts only E and F.",
    "A duration is a text with one whole number and one unit: `ms`, `s`, `m` or `h`. A size is a whole number of bytes. An integer is a whole number with no sign and no zero at the start. A text is in double quotes. A list is texts or whole numbers in brackets with commas.",
    "The profile follows from the block `storage.sqlite` (profile `volume`) or the block `storage.postgres` (profile `postgres`). The reference value is the value that the reference files use. It is not a default. Run `pupitre print-reference --format hcl --profile volume` or `--profile postgres` to get a complete file.",
    "Part 6 of the specification gives the checks after the table of keys, the contradictions and the warnings.",
];

fn engine_profile(profile: StorageProfile) -> Profile {
    match profile {
        StorageProfile::Volume => Profile::Local,
        StorageProfile::Postgres => Profile::Distributed,
    }
}

/// Write a reference. `Hcl` writes the complete file of a profile (6.18, 6.19), and `Markdown`
/// writes the reference document (6.23). The two outputs come from the table of keys only.
pub fn render_reference(format: ReferenceFormat, profile: StorageProfile) -> String {
    match format {
        ReferenceFormat::Hcl => {
            // The engine writes a blank line before each block: the file starts at the first block.
            hclconf::render_hcl(&SCHEMA, engine_profile(profile), &[]).trim_start_matches('\n').to_string()
        }
        ReferenceFormat::Markdown => {
            let spec = MarkdownSpec {
                title: "Pupitre configuration reference",
                intro: &INTRO,
                profile_names: [StorageProfile::Volume.name(), StorageProfile::Postgres.name()],
            };
            let mut out = hclconf::render_markdown(&SCHEMA, &spec);
            out.push('\n');
            out
        }
    }
}
