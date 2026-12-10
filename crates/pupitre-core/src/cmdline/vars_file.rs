// SPDX-License-Identifier: MIT OR Apache-2.0
//! The two variables files of a run (4.14).

use super::json_text;
use crate::json::{self, Json};
use crate::run::RunVarValue;

/// The name of the file of the Run variables, in the private folder (4.14).
pub const VARS_FILE: &str = "vars.json";

/// The name of the file of the Pupitre variables, in the private folder (4.14).
pub const PUPITRE_FILE: &str = "pupitre.json";

/// The bytes of `<private>/vars.json` (4.14). The text is the JSON block of the display form
/// without the bash quotes, and it has no final line end. A run with no Run variable has no
/// file: the answer is `None`.
pub fn vars_file_bytes(vars: &[RunVarValue]) -> Option<Vec<u8>> {
    if vars.is_empty() { None } else { Some(json_text::block(vars).into_bytes()) }
}

/// The bytes of `<private>/pupitre.json` (4.14, 9.10): a canonical JSON object (2.9) with the
/// names `pupitre_check`, `pupitre_run_id` and `pupitre_render_dir`.
pub fn pupitre_file_bytes(check: bool, run_id: &str, render_dir: &str) -> Vec<u8> {
    json::to_canonical(&Json::object([
        ("pupitre_check", Json::Bool(check)),
        ("pupitre_run_id", Json::str(run_id)),
        ("pupitre_render_dir", Json::str(render_dir)),
    ]))
}
