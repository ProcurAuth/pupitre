// SPDX-License-Identifier: MIT OR Apache-2.0
//! The build rule of the step key (10.9). The callback plugin and the helper of the plan hold the
//! same function. The rule puts the file `src/plan/step_key.py` in place of the marker line of each
//! program, and writes the two programs into `OUT_DIR`. A program with no marker line, or with two,
//! stops the build.
//!
//! The marker line is the line that starts with [`MARKER`]. The text after the start of the line is a
//! comment for the reader, so a program can name the file of the key in it.

use std::path::Path;
use std::{env, fs};

const MARKER: &str = "# The step key of 10.9 goes here at build time";
const STEP_KEY: &str = "src/plan/step_key.py";
const PROGRAMS: [(&str, &str); 2] =
    [("src/callback/pupitre_events.py", "pupitre_events.py"), ("src/plan/pupitre_plan.py", "pupitre_plan.py")];

/// Put `key` in place of the marker line of `text`. `None` when the text has no marker line or more
/// than one.
fn splice(text: &str, key: &str) -> Option<String> {
    let mut lines = text.split_inclusive('\n').filter(|l| l.starts_with(MARKER));
    let marker = lines.next()?;
    if lines.next().is_some() {
        return None;
    }
    Some(text.replacen(marker, key, 1))
}

fn main() {
    // Cargo always sets `OUT_DIR` for a build script.
    let out = env::var("OUT_DIR").expect("cargo gives OUT_DIR");
    println!("cargo:rerun-if-changed={STEP_KEY}");
    println!("cargo:rerun-if-changed=build.rs");
    let key = fs::read_to_string(STEP_KEY).expect("read the step key");
    for (source, name) in PROGRAMS {
        println!("cargo:rerun-if-changed={source}");
        let text = fs::read_to_string(source).expect("read a program of the runner");
        let built =
            splice(&text, &key).unwrap_or_else(|| panic!("{source} must hold exactly one marker line of the step key"));
        fs::write(Path::new(&out).join(name), built).expect("write a program into OUT_DIR");
    }
}
