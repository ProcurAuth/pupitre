// SPDX-License-Identifier: MIT OR Apache-2.0
//! The manifest and the hash of a run (4.17).

use std::collections::BTreeMap;
use std::fmt;

use crate::etag::sha256_hex;
use crate::folder::model::RelPath;
use crate::json::{self, Json};

/// The size and the SHA-256 of one file of the run copy (4.17).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestFile {
    /// The size in bytes.
    pub size: u64,
    /// The SHA-256 as 64 lower-case hexadecimal characters.
    pub sha256: String,
}

/// The manifest of a run copy (4.17): the integer `format` 1 and the files by path.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Manifest {
    /// The files of the copy, in the byte order of their paths.
    pub files: BTreeMap<RelPath, ManifestFile>,
}

/// The run hash (4.17): the text `sha256:` and 64 lower-case hexadecimal characters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunHash(String);

impl RunHash {
    /// Read the text form. Any other form is `None`.
    pub fn parse(text: &str) -> Option<RunHash> {
        let hex = text.strip_prefix("sha256:")?;
        crate::etag::parse_hex32(hex).map(|_| RunHash(text.to_string()))
    }

    /// The text form.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for RunHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The canonical bytes of a manifest (2.9, 4.17).
///
/// The object has the members `files` and `format` (the integer 1). Each file is an object with
/// the members `sha256` and `size`. The writer of 2.9 sorts the members.
pub fn canonical_bytes(manifest: &Manifest) -> Vec<u8> {
    let files = manifest.files.iter().map(|(path, file)| {
        // A file has at most `limits.max_file_bytes` bytes (6.14: 4 MiB), so the size always
        // fits in the integer range of 2.9.
        let size = i64::try_from(file.size).unwrap_or(i64::MAX);
        let entry = Json::object([("sha256", Json::str(file.sha256.as_str())), ("size", Json::Int(size))]);
        (path.as_str().to_string(), entry)
    });
    let files = Json::Obj(files.collect());
    json::to_canonical(&Json::object([("files", files), ("format", Json::Int(1))]))
}

/// The run hash of a manifest: `sha256:` and the SHA-256 of its canonical bytes (4.17).
pub fn hash(manifest: &Manifest) -> RunHash {
    RunHash(format!("sha256:{}", sha256_hex(&canonical_bytes(manifest))))
}

/// The run hash of the bytes of a manifest file. The runner node writes `<run>/manifest.json` in the canonical form
/// (4.17), so the hash of its bytes is the run hash. An adoption (4.31) uses it for a run that the restart left in the
/// status `starting`.
pub fn hash_of_bytes(bytes: &[u8]) -> RunHash {
    RunHash(format!("sha256:{}", sha256_hex(bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p4_17_the_hash_of_the_manifest_bytes_is_the_run_hash() {
        let mut manifest = Manifest::default();
        let path = RelPath::parse("playbooks/site.yml", 12).unwrap();
        manifest.files.insert(path, ManifestFile { size: 3, sha256: "a".repeat(64) });
        assert_eq!(hash_of_bytes(&canonical_bytes(&manifest)), hash(&manifest));
    }

    #[test]
    fn p4_17_the_run_hash_has_one_form() {
        let ok = format!("sha256:{}", "a".repeat(64));
        assert_eq!(RunHash::parse(&ok).unwrap().as_str(), ok);
        for bad in ["", "sha256:", "sha256:ABC", &"a".repeat(64), &format!("sha256:{}", "A".repeat(64))] {
            assert!(RunHash::parse(bad).is_none(), "{bad}");
        }
    }
}
