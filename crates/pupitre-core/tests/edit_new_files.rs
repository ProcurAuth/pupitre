// SPDX-License-Identifier: MIT OR Apache-2.0
//! The creation of files (2.14): the text of each kind, the checks of a request, and all or none.
mod edit_support;

use edit_support::*;
use pupitre_core::edit::{EditError, NewFile, NewFileKind, new_files};
use pupitre_core::folder::model::{FileClass, FileEntry, FileMap, RelPath};

fn rel(text: &str) -> RelPath {
    RelPath::parse(text, 12).unwrap()
}

fn file(path: &str, kind: NewFileKind, text: Option<&str>) -> NewFile {
    NewFile { path: rel(path), kind, text: text.map(str::to_string) }
}

fn empty() -> FileMap {
    FileMap::new(layout())
}

fn with(files: &[&str]) -> FileMap {
    let mut map = empty();
    for path in files {
        map.insert(FileEntry::new(rel(path), b"a: 1\n".to_vec(), FileClass::Other));
    }
    map
}

fn make(files: &[NewFile], existing: &FileMap) -> Result<Vec<FileEntry>, EditError> {
    new_files(files, existing, &limits())
}

fn text(entry: &FileEntry) -> &str {
    std::str::from_utf8(&entry.bytes).unwrap()
}

#[test]
fn p2_14_a_new_vars_file_of_a_host_is_the_line_three_dashes() {
    let made =
        make(&[file("inventories/production/host_vars/web-01.yml", NewFileKind::HostVars, None)], &empty()).unwrap();
    assert_eq!(text(&made[0]), "---\n");
    assert_eq!(made[0].class, FileClass::HostVars);
}

#[test]
fn p2_14_a_new_playbook_is_four_lines_with_the_name_of_the_file_without_its_extension() {
    let made = make(&[file("playbooks/site.yml", NewFileKind::Playbook, None)], &empty()).unwrap();
    assert_eq!(text(&made[0]), "---\n- name: site\n  hosts: all\n  tasks: []\n");
    assert_eq!(made[0].class, FileClass::Playbook);
    let made = make(&[file("playbooks/web/deploy.app.yaml", NewFileKind::Playbook, None)], &empty()).unwrap();
    assert_eq!(text(&made[0]), "---\n- name: deploy.app\n  hosts: all\n  tasks: []\n");
    // A name that YAML reads as another type gets double quotes: the play name stays a string.
    let made = make(&[file("playbooks/yes.yml", NewFileKind::Playbook, None)], &empty()).unwrap();
    assert_eq!(text(&made[0]), "---\n- name: \"yes\"\n  hosts: all\n  tasks: []\n");
    // The file name has no space and no colon (2.1), so the other names stay plain.
    let made = make(&[file("playbooks/a+b=c@d.yml", NewFileKind::Playbook, None)], &empty()).unwrap();
    assert_eq!(text(&made[0]), "---\n- name: a+b=c@d\n  hosts: all\n  tasks: []\n");
}

#[test]
fn p2_14_a_new_hosts_file_is_three_lines() {
    let made = make(&[file("inventories/staging/hosts.yml", NewFileKind::HostsFile, None)], &empty()).unwrap();
    assert_eq!(text(&made[0]), "---\nall:\n  hosts: {}\n");
    assert_eq!(made[0].class, FileClass::Inventory);
    let made = make(&[file("inventories/staging/hosts.yaml", NewFileKind::HostsFile, None)], &empty()).unwrap();
    assert_eq!(text(&made[0]), "---\nall:\n  hosts: {}\n");
}

#[test]
fn p2_14_an_upload_gives_its_text_as_it_is() {
    let body = "# note\n[defaults]\nforks = 5\n";
    let made = make(&[file("ansible.cfg", NewFileKind::Upload, Some(body))], &empty()).unwrap();
    assert_eq!(text(&made[0]), body);
    assert_eq!(made[0].class, FileClass::AnsibleCfg);
    // A text with no end of line, and the empty text: 2.4 permits them.
    assert!(make(&[file("templates/x.j2", NewFileKind::Upload, Some("{{ a }}"))], &empty()).is_ok());
    assert!(make(&[file("notes.txt", NewFileKind::Upload, Some(""))], &empty()).is_ok());
    // The etag is the SHA-256 of the bytes (2.8).
    let again = make(&[file("a.txt", NewFileKind::Upload, Some("x\n"))], &empty()).unwrap();
    assert_eq!(again[0].etag, pupitre_core::etag::Etag::of(b"x\n"));
    // An upload of a vault text is a vault file, and a text that is not YAML is a refused file later, not here.
    let vault =
        make(&[file("secret.yml", NewFileKind::Upload, Some("$ANSIBLE_VAULT;1.1;AES256\n3132\n"))], &empty()).unwrap();
    assert_eq!(vault[0].class, FileClass::Vault);
    assert!(make(&[file("playbooks/bad.yml", NewFileKind::Upload, Some("a: [\n"))], &empty()).is_ok());
}

#[test]
fn p2_14_a_text_that_breaks_2_4_is_invalid_file() {
    for c in ['\u{0}', '\r', '\u{85}', '\u{2028}', '\u{202E}', '\u{FEFF}', '\u{7F}', '\u{1}'] {
        let result = make(&[file("a.txt", NewFileKind::Upload, Some(&format!("x{c}y\n")))], &empty());
        assert!(matches!(result, Err(EditError::Invalid(_))), "U+{:04X}: {result:?}", u32::from(c));
    }
    // A tab and the line end are permitted.
    assert!(make(&[file("a.txt", NewFileKind::Upload, Some("a\tb\n"))], &empty()).is_ok());
}

#[test]
fn p2_14_a_kind_that_does_not_fit_its_path_or_its_text_is_invalid_file() {
    let cases = [
        file("inventories/p/host_vars/web-01.yml", NewFileKind::Playbook, None),
        file("playbooks/site.yml", NewFileKind::HostVars, None),
        file("playbooks/site.txt", NewFileKind::Playbook, None),
        file("inventories/p/hosts", NewFileKind::HostsFile, None),
        file("inventories/p/group_vars/all.yml", NewFileKind::HostsFile, None),
        file("playbooks/site.yml", NewFileKind::Playbook, Some("x")),
        file("a.txt", NewFileKind::Upload, None),
    ];
    for case in cases {
        let result = make(std::slice::from_ref(&case), &empty());
        assert!(matches!(result, Err(EditError::Invalid(_))), "{case:?}: {result:?}");
    }
}

#[test]
fn p2_14_a_path_that_exists_gives_already_exists_and_a_request_makes_all_files_or_none() {
    let existing = with(&["playbooks/site.yml"]);
    let request = [
        file("playbooks/new.yml", NewFileKind::Playbook, None),
        file("playbooks/site.yml", NewFileKind::Playbook, None),
    ];
    assert_eq!(make(&request, &existing), Err(EditError::AlreadyExists));
    // A file below a path that is a file, and a file at the path of a folder.
    assert_eq!(
        make(&[file("playbooks/site.yml/x.yml", NewFileKind::Upload, Some("a: 1\n"))], &existing),
        Err(EditError::AlreadyExists)
    );
    assert_eq!(
        make(&[file("playbooks", NewFileKind::Upload, Some("a: 1\n"))], &existing),
        Err(EditError::AlreadyExists)
    );
    // A good request makes each file, in the order of the request, with the folders implicit.
    let made = make(
        &[
            file("playbooks/a/b/one.yml", NewFileKind::Playbook, None),
            file("two.txt", NewFileKind::Upload, Some("x\n")),
        ],
        &existing,
    )
    .unwrap();
    assert_eq!(made.iter().map(|e| e.path.to_string()).collect::<Vec<_>>(), ["playbooks/a/b/one.yml", "two.txt"]);
}

#[test]
fn p2_14_a_request_with_no_file_with_two_equal_paths_or_with_a_file_inside_a_new_file_is_invalid() {
    assert!(matches!(make(&[], &empty()), Err(EditError::Invalid(_))));
    let dup = [file("a.txt", NewFileKind::Upload, Some("x\n")), file("a.txt", NewFileKind::Upload, Some("y\n"))];
    assert!(matches!(make(&dup, &empty()), Err(EditError::Invalid(_))));
    let nested = [file("a", NewFileKind::Upload, Some("x\n")), file("a/b.txt", NewFileKind::Upload, Some("y\n"))];
    assert!(matches!(make(&nested, &empty()), Err(EditError::Invalid(_))));
}

#[test]
fn p2_14_a_name_that_2_1_refuses_cannot_be_made() {
    // The path type is the check of 2.1: the same rule that the request uses.
    for name in [".hidden.yml", "../x.yml", "/abs.yml", "a//b.yml", "sp ace.yml", "a/.b", "é.yml", ""] {
        assert!(RelPath::parse(name, 12).is_err(), "{name:?}");
    }
    // A path above the depth limit, and a path in an excluded folder.
    let deep = rel("a/b/c/d/e/f/g/h/i/j/k/l.txt");
    let result = make(&[NewFile { path: deep, kind: NewFileKind::Upload, text: Some("x\n".to_string()) }], &empty());
    assert!(result.is_ok(), "12 segments are permitted");
    let mut small = limits();
    small.max_file_depth = 3;
    let result = new_files(&[file("a/b/c/d.txt", NewFileKind::Upload, Some("x\n"))], &empty(), &small);
    assert!(matches!(result, Err(EditError::Invalid(_))), "{result:?}");
    let result = make(&[file("secrets/key.txt", NewFileKind::Upload, Some("x\n"))], &empty());
    assert!(matches!(result, Err(EditError::Invalid(_))), "{result:?}");
}

#[test]
fn p2_14_one_request_has_at_most_256_files() {
    let many: Vec<NewFile> = (0..256).map(|i| file(&format!("f{i}.txt"), NewFileKind::Upload, Some("x\n"))).collect();
    assert_eq!(make(&many, &empty()).unwrap().len(), 256);
    let too_many: Vec<NewFile> =
        (0..257).map(|i| file(&format!("f{i}.txt"), NewFileKind::Upload, Some("x\n"))).collect();
    assert!(matches!(make(&too_many, &empty()), Err(EditError::Invalid(_))));
}

#[test]
fn p2_14_the_text_of_each_new_file_reads_with_the_strict_reader_and_the_folder_reader() {
    use pupitre_core::folder;
    let mut map = empty();
    let made = make(
        &[
            file("inventories/production/hosts.yml", NewFileKind::HostsFile, None),
            file("inventories/production/host_vars/web-01.yml", NewFileKind::HostVars, None),
            file("playbooks/site.yml", NewFileKind::Playbook, None),
        ],
        &map,
    )
    .unwrap();
    for entry in made {
        map.insert(entry);
    }
    let model = folder::read(&map, &limits()).unwrap();
    assert!(model.refused.is_empty(), "{:?}", model.refused);
    assert_eq!(model.playbooks.len(), 1);
    assert_eq!(model.inventories.len(), 1);
}
