// SPDX-License-Identifier: MIT OR Apache-2.0
//! The input of the helper (10.4) and the key of the outline cache (2.26, 10.20).
//!
//! The input file `input.json` is in the canonical form of 2.4. It holds paths, limits and typed
//! values. It never holds a vault password, a secret or a free text of a user.

use std::collections::BTreeMap;

use crate::etag::sha256_hex;
use crate::folder::model::FileMap;
use crate::json::{self, Json, Members, ReadLimits};

/// The value of the member `format` (10.4).
pub const INPUT_FORMAT: i64 = 1;

/// The folder of the copy of the volume, as the paths of the input name it: `copy/<path>`. The
/// copy is the folder `copy` of the run folder (4.11). The helper has its root there.
pub const COPY_PREFIX: &str = "copy/";

/// The limits that the helper reads (10.23, 10.24).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputLimits {
    /// `runner.plan.max_bytes`
    pub max_bytes: u64,
    /// `runner.plan.max_files`
    pub max_files: u64,
    /// `runner.plan.max_memory`
    pub max_memory: u64,
    /// `runner.plan.max_steps`
    pub max_steps: u64,
    /// `runner.plan.max_uses_per_step`
    pub max_uses_per_step: u64,
}

/// The input of the helper (10.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelperInput {
    /// The selected hosts.
    pub hosts: Vec<String>,
    /// The path of the hosts file of the inventory, with the prefix `copy/`.
    pub inventory: String,
    /// The limits.
    pub limits: InputLimits,
    /// The path of the playbook, with the prefix `copy/`.
    pub playbook: String,
    /// The typed values of the Run variables that feed a `hosts:` pattern (10.10).
    pub values: BTreeMap<String, Json>,
}

/// A fault of the input: the text names the member and the rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputError(pub String);

impl std::fmt::Display for InputError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for InputError {}

fn int(value: u64) -> Json {
    // A limit is far below 2^53. A value above it is clamped by the type of the writer, so the
    // reader of 2.5 never sees a number that it refuses.
    Json::Int(i64::try_from(value).unwrap_or(json::MAX_SAFE_INTEGER).min(json::MAX_SAFE_INTEGER))
}

impl HelperInput {
    /// The input as a JSON value.
    pub fn to_json(&self) -> Json {
        let limits = &self.limits;
        Json::object([
            ("format", Json::Int(INPUT_FORMAT)),
            ("hosts", Json::Arr(self.hosts.iter().map(|h| Json::str(h.as_str())).collect())),
            ("inventory", Json::str(self.inventory.as_str())),
            (
                "limits",
                Json::object([
                    ("max_bytes", int(limits.max_bytes)),
                    ("max_files", int(limits.max_files)),
                    ("max_memory", int(limits.max_memory)),
                    ("max_steps", int(limits.max_steps)),
                    ("max_uses_per_step", int(limits.max_uses_per_step)),
                ]),
            ),
            ("playbook", Json::str(self.playbook.as_str())),
            ("values", Json::Obj(self.values.clone())),
        ])
    }

    /// The bytes of `input.json`: the canonical form of 2.4.
    pub fn canonical_bytes(&self) -> Vec<u8> {
        json::to_canonical(&self.to_json())
    }

    /// Read the bytes of an input with the closed schema of 10.4. An unknown member, a missing
    /// member, a path outside `copy/` and a value of another type give an error.
    pub fn parse(bytes: &[u8]) -> Result<HelperInput, InputError> {
        let bad = |text: String| InputError(text);
        let value = json::parse(bytes, ReadLimits::bytes(1 << 24)).map_err(|e| bad(format!("input: {e}")))?;
        let mut m = Members::of(&value).map_err(|e| bad(format!("input: {e}")))?;
        let mut take = |name: &str| m.take(name).ok_or_else(|| bad(format!("input.{name}: the member is missing")));
        let format = take("format")?;
        if format.as_int() != Some(INPUT_FORMAT) {
            return Err(bad(format!("input.format: expected {INPUT_FORMAT}, found {format:?}")));
        }
        let hosts = take("hosts")?;
        let hosts = hosts
            .as_array()
            .ok_or_else(|| bad("input.hosts: expected an array of texts".into()))?
            .iter()
            .map(|h| h.as_str().map(str::to_string).ok_or_else(|| bad("input.hosts: expected texts".into())))
            .collect::<Result<Vec<_>, _>>()?;
        let path = |what: &str, v: Json| -> Result<String, InputError> {
            let text = v.as_str().ok_or_else(|| bad(format!("input.{what}: expected a text")))?.to_string();
            let rest = text
                .strip_prefix(COPY_PREFIX)
                .ok_or_else(|| bad(format!("input.{what}: expected a path below {COPY_PREFIX}")))?;
            if rest.is_empty() || rest.split('/').any(|s| s.is_empty() || s == "." || s == "..") {
                return Err(bad(format!("input.{what}: {text:?} is not a path of the copy")));
            }
            Ok(text)
        };
        let inventory = path("inventory", take("inventory")?)?;
        let limits_json = take("limits")?;
        let mut lm = Members::of(&limits_json).map_err(|e| bad(format!("input.limits: {e}")))?;
        let mut limit = |name: &str| -> Result<u64, InputError> {
            lm.take(name)
                .and_then(|v| v.as_u64())
                .ok_or_else(|| bad(format!("input.limits.{name}: expected a non-negative integer")))
        };
        let limits = InputLimits {
            max_bytes: limit("max_bytes")?,
            max_files: limit("max_files")?,
            max_memory: limit("max_memory")?,
            max_steps: limit("max_steps")?,
            max_uses_per_step: limit("max_uses_per_step")?,
        };
        if let Some(extra) = lm.finish().first() {
            return Err(bad(format!("input.limits.{extra}: the member is not known")));
        }
        let playbook = path("playbook", take("playbook")?)?;
        let values = match take("values")? {
            Json::Obj(map) => map,
            other => return Err(bad(format!("input.values: expected an object, found {}", other.type_name()))),
        };
        if let Some(extra) = m.finish().first() {
            return Err(bad(format!("input.{extra}: the member is not known")));
        }
        Ok(HelperInput { hosts, inventory, limits, playbook, values })
    }
}

/// The key of the outline cache (2.26, 10.20): the SHA-256 of the canonical input, of the SHA-256
/// of the helper and of the SHA-256 of each file of the copy, as 64 lower-case hexadecimal
/// characters.
///
/// The text that it hashes has one line for each part: `input <hex>`, `helper <hex>`, then
/// `file <path> <hex>` for each file of the copy in the byte order of the paths. The hash of the
/// helper makes a new binary read again a cached outline of an older helper.
pub fn cache_key(input: &HelperInput, helper_sha256: &str, files: &FileMap) -> String {
    let mut text =
        format!("pupitre-outline-cache 1\ninput {}\nhelper {helper_sha256}\n", sha256_hex(&input.canonical_bytes()));
    for entry in files.iter() {
        text.push_str(&format!("file {} {}\n", entry.path, entry.etag));
    }
    sha256_hex(text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folder::model::{FileClass, FileEntry, Layout, RelPath};

    fn limits() -> InputLimits {
        InputLimits {
            max_bytes: 8_388_608,
            max_files: 2000,
            max_memory: 1_073_741_824,
            max_steps: 5000,
            max_uses_per_step: 256,
        }
    }

    fn input() -> HelperInput {
        HelperInput {
            hosts: vec!["web-01".into(), "web-02".into()],
            inventory: "copy/inventories/production/hosts.yml".into(),
            limits: limits(),
            playbook: "copy/playbooks/site.yml".into(),
            values: BTreeMap::from([("target_group".to_string(), Json::str("web"))]),
        }
    }

    fn layout() -> Layout {
        Layout {
            inventories_dir: RelPath::parse("inventories", 6).unwrap(),
            playbooks_dir: RelPath::parse("playbooks", 6).unwrap(),
            excluded_dirs: Vec::new(),
        }
    }

    fn files(text: &str) -> FileMap {
        let mut map = FileMap::new(layout());
        map.insert(FileEntry::new(
            RelPath::parse("playbooks/site.yml", 6).unwrap(),
            text.as_bytes().to_vec(),
            FileClass::Playbook,
        ));
        map
    }

    /// 10.4: the example of the input, in the canonical form of 2.4.
    #[test]
    fn p10_4_the_canonical_input() {
        let text = String::from_utf8(input().canonical_bytes()).unwrap();
        assert_eq!(
            text,
            "{\n  \"format\": 1,\n  \"hosts\": [\n    \"web-01\",\n    \"web-02\"\n  ],\n  \"inventory\": \"copy/inventories/production/hosts.yml\",\n  \"limits\": {\n    \"max_bytes\": 8388608,\n    \"max_files\": 2000,\n    \"max_memory\": 1073741824,\n    \"max_steps\": 5000,\n    \"max_uses_per_step\": 256\n  },\n  \"playbook\": \"copy/playbooks/site.yml\",\n  \"values\": {\n    \"target_group\": \"web\"\n  }\n}\n"
        );
    }

    /// 10.4: the reader gives back what the writer wrote.
    #[test]
    fn p10_4_the_input_round_trips() {
        let bytes = input().canonical_bytes();
        assert_eq!(HelperInput::parse(&bytes).unwrap(), input());
    }

    /// 10.4: the closed schema refuses an unknown member, a missing member, and a bad path.
    #[test]
    fn p10_4_the_schema_is_closed() {
        let good = String::from_utf8(input().canonical_bytes()).unwrap();
        let cases = [
            (good.replace("\"format\": 1", "\"format\": 1,\n  \"extra\": 1"), "extra"),
            (good.replace("\"max_steps\": 5000,\n    ", ""), "max_steps"),
            (good.replace("copy/playbooks/site.yml", "copy/../site.yml"), "playbook"),
            (good.replace("copy/playbooks/site.yml", "playbooks/site.yml"), "playbook"),
            (good.replace("\"format\": 1", "\"format\": 2"), "format"),
            (good.replace("\"values\": {\n    \"target_group\": \"web\"\n  }", "\"values\": []"), "values"),
            (good.replace("\"max_bytes\": 8388608", "\"max_bytes\": -1"), "max_bytes"),
            (good.replace("\"max_bytes\": 8388608", "\"max_bytes\": 8388608,\n    \"max_other\": 1"), "max_other"),
        ];
        for (text, what) in cases {
            let error = HelperInput::parse(text.as_bytes()).unwrap_err();
            assert!(error.0.contains(what), "{what}: {error}");
        }
    }

    /// 2.26, 10.20: the key depends on the input, on the helper and on each file of the copy.
    #[test]
    fn p2_26_the_cache_key() {
        let base = cache_key(&input(), "aa", &files("one"));
        assert_eq!(base.len(), 64);
        assert_eq!(base, cache_key(&input(), "aa", &files("one")));
        assert_ne!(base, cache_key(&input(), "aa", &files("two")));
        assert_ne!(base, cache_key(&input(), "bb", &files("one")));
        let mut other = input();
        other.hosts.pop();
        assert_ne!(base, cache_key(&other, "aa", &files("one")));
    }
}
