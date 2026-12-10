// SPDX-License-Identifier: MIT OR Apache-2.0
//! The manifest and the run hash (4.17, 2.9): golden bytes, the order of the members, and the
//! file names that 2.1 allows.

use std::collections::BTreeMap;

use pupitre_core::folder::model::RelPath;
use pupitre_core::json::{self, Json, ReadLimits};
use pupitre_core::manifest::{Manifest, ManifestFile, RunHash, canonical_bytes, hash};

fn path(text: &str) -> RelPath {
    RelPath::parse(text, 8).expect("a valid path")
}

fn file(size: u64, sha256: &str) -> ManifestFile {
    ManifestFile { size, sha256: sha256.to_string() }
}

const SHA_X: &str = "2d711642b726b04401627ca9fbac32f5c8530fb1903cc4db02258717921a4881";
const SHA_EMPTY: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

fn golden_manifest() -> Manifest {
    let mut files = BTreeMap::new();
    files.insert(path("playbooks/site.yml"), file(0, SHA_EMPTY));
    files.insert(path("ansible.cfg"), file(120, &"a".repeat(64)));
    files.insert(path("inventory/hosts.yml"), file(1, SHA_X));
    Manifest { files }
}

fn golden_text() -> String {
    format!(
        "{{\n  \"files\": {{\n    \"ansible.cfg\": {{\n      \"sha256\": \"{a}\",\n      \"size\": 120\n    }},\n    \
         \"inventory/hosts.yml\": {{\n      \"sha256\": \"{x}\",\n      \"size\": 1\n    }},\n    \
         \"playbooks/site.yml\": {{\n      \"sha256\": \"{e}\",\n      \"size\": 0\n    }}\n  }},\n  \"format\": 1\n}}\n",
        a = "a".repeat(64),
        x = SHA_X,
        e = SHA_EMPTY
    )
}

#[test]
fn p4_17_the_manifest_has_golden_bytes() {
    assert_eq!(String::from_utf8(canonical_bytes(&golden_manifest())).unwrap(), golden_text());
}

#[test]
fn p4_17_the_run_hash_has_a_golden_value() {
    let h = hash(&golden_manifest());
    assert_eq!(h.as_str(), "sha256:013e308a910372c67216c03cdb3166cfd6277095ffc82ebb154a4f854e8d515e");
    assert_eq!(RunHash::parse(h.as_str()), Some(h));
}

#[test]
fn p4_17_an_empty_manifest_has_one_form() {
    let bytes = canonical_bytes(&Manifest::default());
    assert_eq!(bytes, b"{\n  \"files\": {},\n  \"format\": 1\n}\n");
    assert_eq!(
        hash(&Manifest::default()).as_str(),
        "sha256:e8225b92d9f69e1f469b0517e4ce545bf19e364a5f0fbbff2ac26eef87a10f50"
    );
}

#[test]
fn p4_17_the_bytes_do_not_depend_on_the_order_of_insertion() {
    let paths = ["z.yml", "a.yml", "B.yml", "_x.yml", "1.yml", "a/b.yml", "a-b.yml", "a.b.yml", "Z/a.yml"];
    let mut forward = Manifest::default();
    for (i, p) in paths.iter().enumerate() {
        forward.files.insert(path(p), file(i as u64, SHA_X));
    }
    let mut backward = Manifest::default();
    for (i, p) in paths.iter().enumerate().rev() {
        backward.files.insert(path(p), file(i as u64, SHA_X));
    }
    assert_eq!(canonical_bytes(&forward), canonical_bytes(&backward));
    assert_eq!(hash(&forward), hash(&backward));
}

#[test]
fn p4_17_the_files_are_in_the_byte_order_of_their_paths() {
    let paths = ["z.yml", "a.yml", "B.yml", "_x.yml", "1.yml", "a/b.yml", "a-b.yml", "a.b.yml", "Z/a.yml"];
    let mut m = Manifest::default();
    for p in paths {
        m.files.insert(path(p), file(1, SHA_X));
    }
    let text = String::from_utf8(canonical_bytes(&m)).unwrap();
    let mut sorted: Vec<&str> = paths.to_vec();
    sorted.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
    assert_eq!(sorted, ["1.yml", "B.yml", "Z/a.yml", "_x.yml", "a-b.yml", "a.b.yml", "a.yml", "a/b.yml", "z.yml"]);
    let positions: Vec<usize> = sorted.iter().map(|p| text.find(&format!("\"{p}\": {{")).expect(p)).collect();
    assert!(positions.windows(2).all(|w| w[0] < w[1]), "{text}");
}

#[test]
fn p4_17_the_members_of_a_file_and_of_the_manifest_are_in_byte_order() {
    let text = String::from_utf8(canonical_bytes(&golden_manifest())).unwrap();
    assert!(text.find("\"files\"").unwrap() < text.find("\"format\"").unwrap());
    assert!(text.find("\"sha256\"").unwrap() < text.find("\"size\"").unwrap());
}

#[test]
fn p4_17_a_file_name_with_each_allowed_character_is_written_as_it_is() {
    // The characters of a path segment (2.1): letters, digits, `_`, `.`, `+`, `@`, `=`, `-`.
    let name = "Az09_/a.b+c@d=e-f.yml";
    let mut m = Manifest::default();
    m.files.insert(path(name), file(7, SHA_X));
    let bytes = canonical_bytes(&m);
    let value = json::parse(&bytes, ReadLimits::bytes(4096)).expect("the manifest is valid JSON");
    let files = value.as_object().unwrap()["files"].as_object().unwrap();
    assert_eq!(files.keys().collect::<Vec<_>>(), [name]);
    assert!(String::from_utf8(bytes).unwrap().contains(&format!("\"{name}\": {{")));
}

#[test]
fn p4_17_the_manifest_reads_back_as_canonical_json() {
    let bytes = canonical_bytes(&golden_manifest());
    let value = json::parse(&bytes, ReadLimits::bytes(4096)).unwrap();
    assert_eq!(json::canonical_difference(&bytes, &value), None);
    let o = value.as_object().unwrap();
    assert_eq!(o["format"], Json::Int(1));
    assert_eq!(o.len(), 2);
}

#[test]
fn p4_17_each_change_of_a_file_changes_the_hash() {
    let base = golden_manifest();
    let mut size = base.clone();
    size.files.get_mut(&path("ansible.cfg")).unwrap().size = 121;
    let mut sha = base.clone();
    sha.files.get_mut(&path("ansible.cfg")).unwrap().sha256 = "b".repeat(64);
    let mut renamed = base.clone();
    let moved = renamed.files.remove(&path("ansible.cfg")).unwrap();
    renamed.files.insert(path("ansible2.cfg"), moved);
    let mut extra = base.clone();
    extra.files.insert(path("x.yml"), file(0, SHA_EMPTY));
    let hashes = [hash(&base), hash(&size), hash(&sha), hash(&renamed), hash(&extra)];
    for (i, a) in hashes.iter().enumerate() {
        for b in &hashes[i + 1..] {
            assert_ne!(a, b);
        }
    }
}

#[test]
fn p4_17_the_largest_size_of_2_9_is_written_in_full() {
    let mut m = Manifest::default();
    m.files.insert(path("a.yml"), file(4_194_304, SHA_X));
    let text = String::from_utf8(canonical_bytes(&m)).unwrap();
    assert!(text.contains("\"size\": 4194304\n"), "{text}");
}
