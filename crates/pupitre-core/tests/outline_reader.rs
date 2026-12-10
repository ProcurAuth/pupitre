// SPDX-License-Identifier: MIT OR Apache-2.0
//! The reader and the writer of the outline (10.4, 10.8, 10.23, 2.10). The names of the tests start
//! with the number of the paragraph of the specification.

use pupitre_core::folder::model::{FileClass, FileEntry, FileMap};
use pupitre_core::json::{self, Json, ReadLimits};
use pupitre_core::plan::outline::{
    Limit, OutlineBounds, OutlineError, check_copy, outline_bytes, outline_json, parse_outline,
};
use pupitre_core::plan::testkit::{self, copy_of, layout, rel, sample_outline};
use pupitre_core::plan::types::Outline;

fn bounds() -> OutlineBounds {
    OutlineBounds { max_bytes: 8_388_608, max_files: 2000, max_steps: 5000, max_uses_per_step: 256, max_file_depth: 6 }
}

fn read(value: &Json) -> Result<Outline, OutlineError> {
    parse_outline(&json::to_canonical(value), &bounds())
}

/// The sample as a JSON value, then a change of it, then the reader.
fn changed(change: impl FnOnce(&mut Json)) -> Result<Outline, OutlineError> {
    let mut value = outline_json(&sample_outline());
    change(&mut value);
    read(&value)
}

fn member<'a>(value: &'a mut Json, path: &[&str]) -> &'a mut Json {
    let mut here = value;
    for name in path {
        here = match here {
            Json::Obj(map) => map.get_mut(*name).unwrap_or_else(|| panic!("no member {name}")),
            Json::Arr(items) => &mut items[name.parse::<usize>().expect("an index")],
            _ => panic!("not a container at {name}"),
        };
    }
    here
}

fn set_member(value: &mut Json, path: &[&str], name: &str, new: Json) {
    match member(value, path) {
        Json::Obj(map) => {
            map.insert(name.to_string(), new);
        }
        _ => panic!("not an object"),
    }
}

fn remove_member(value: &mut Json, path: &[&str], name: &str) {
    match member(value, path) {
        Json::Obj(map) => {
            map.remove(name).unwrap_or_else(|| panic!("no member {name}"));
        }
        _ => panic!("not an object"),
    }
}

fn form_error(result: Result<Outline, OutlineError>) -> String {
    match result {
        Err(OutlineError::Form(text)) => text,
        other => panic!("expected a form error, found {other:?}"),
    }
}

/// 10.8: the reader gives back the outline that the writer wrote, and the bytes are canonical (2.4).
#[test]
fn p10_8_the_outline_round_trips() {
    let outline = sample_outline();
    let bytes = outline_bytes(&outline);
    assert!(bytes.ends_with(b"}\n") && !bytes.ends_with(b"\n\n"));
    assert_eq!(parse_outline(&bytes, &bounds()).unwrap(), outline);
    assert_eq!(outline_bytes(&parse_outline(&bytes, &bounds()).unwrap()), bytes);
}

/// 10.8: the example has the members of the table, and a member that has no value is absent.
#[test]
fn p10_8_the_members_of_the_written_form() {
    let value = outline_json(&sample_outline());
    let names = |v: &Json| v.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    assert_eq!(names(&value), ["ansible", "files", "format", "playbook", "plays", "reserved", "sets", "status"]);
    let plays = value.as_object().unwrap()["plays"].as_array().unwrap();
    assert_eq!(
        names(&plays[0]),
        ["check_mode_off", "controller", "facts", "handlers", "hosts", "name", "play", "sets", "steps", "unknown"]
    );
    let step = &plays[0].as_object().unwrap()["steps"].as_array().unwrap()[0];
    assert_eq!(names(step), ["action", "file", "flags", "key", "line", "name", "role", "sets", "unknown", "uses"]);
    let plain = &plays[0].as_object().unwrap()["steps"].as_array().unwrap()[1];
    assert_eq!(names(plain), ["action", "defines", "file", "flags", "key", "line", "name", "sets", "unknown", "uses"]);
}

/// 10.4 step 1: a file above `max_bytes` gives the limit before the reader looks at it.
#[test]
fn p10_4_the_size_bound() {
    let bytes = outline_bytes(&sample_outline());
    let tight = OutlineBounds { max_bytes: bytes.len() as u64, ..bounds() };
    assert!(parse_outline(&bytes, &tight).is_ok());
    let tighter = OutlineBounds { max_bytes: bytes.len() as u64 - 1, ..bounds() };
    assert_eq!(parse_outline(&bytes, &tighter), Err(OutlineError::Limit(Limit::MaxBytes)));
    // The text is not JSON, and it is above the bound: the bound comes first.
    assert_eq!(
        parse_outline(&[b'x'; 100], &OutlineBounds { max_bytes: 10, ..bounds() }),
        Err(OutlineError::Limit(Limit::MaxBytes))
    );
}

/// 2.10, 10.4 step 2: the strict reader refuses what 2.10 lists.
#[test]
fn p2_10_the_strict_reader_refuses_a_bad_text() {
    let good = String::from_utf8(outline_bytes(&sample_outline())).unwrap();
    let cases: Vec<(String, &str)> = vec![
        (good.replace("\"status\": \"partial\"", "\"status\": null"), "null"),
        (good.replace("\"line\": 3", "\"line\": 3.5"), "a fraction"),
        (good.replace("\"line\": 3", "\"line\": 1e1"), "an exponent"),
        (good.replace("\"line\": 3", "\"line\": 03"), "a zero at the start"),
        (good.replace("\"line\": 3", "\"line\": 9007199254740992"), "an integer above 2^53-1"),
        (good.replace("\"format\": 1,", "\"format\": 1,\n  \"format\": 1,"), "a duplicate name"),
        (format!("\u{feff}{good}"), "a byte order mark"),
        (format!("{good}{good}"), "a text after the value"),
        (good.replace("fast", "fa\\ud800st"), "a lone surrogate"),
        (good.replace("fast", "fa\\xst"), "a bad escape"),
    ];
    for (text, what) in cases {
        let result = parse_outline(text.as_bytes(), &bounds());
        assert!(matches!(result, Err(OutlineError::Json(_))), "{what}: {result:?}");
    }
    assert!(matches!(parse_outline(&[0xff, 0xfe], &bounds()), Err(OutlineError::Json(_))));
}

/// 2.4, 10.8: a text that is valid JSON of the right value but not in the canonical form is refused.
#[test]
fn p2_4_the_form_must_be_canonical() {
    let compact = json::to_compact(&outline_json(&sample_outline()));
    assert!(matches!(parse_outline(&compact, &bounds()), Err(OutlineError::NotCanonical(_))));
    let good = String::from_utf8(outline_bytes(&sample_outline())).unwrap();
    let no_newline = good.trim_end().to_string();
    assert!(matches!(parse_outline(no_newline.as_bytes(), &bounds()), Err(OutlineError::NotCanonical(_))));
    let tab = good.replacen("  ", "\t", 1);
    assert!(matches!(parse_outline(tab.as_bytes(), &bounds()), Err(OutlineError::NotCanonical(_))));
}

/// 10.8: the forms are closed. An unknown member, a missing member and a member of another type
/// are errors at every level.
#[test]
fn p10_8_the_members_are_closed() {
    let unknown_places: [&[&str]; 8] = [
        &[],
        &["plays", "0"],
        &["plays", "0", "steps", "0"],
        &["plays", "0", "steps", "0", "uses", "0"],
        &["plays", "0", "steps", "1", "defines", "0"],
        &["plays", "1", "steps", "0", "include"],
        &["sets", "0"],
        &["sets", "0", "variables", "0", "value"],
    ];
    for place in unknown_places {
        let text = form_error(changed(|v| set_member(v, place, "extra", Json::Int(1))));
        assert!(text.contains("extra") && text.contains("not known"), "{place:?}: {text}");
    }
    let required: [(&[&str], &str); 13] = [
        (&[], "ansible"),
        (&[], "files"),
        (&[], "playbook"),
        (&[], "plays"),
        (&[], "reserved"),
        (&[], "sets"),
        (&[], "status"),
        (&["plays", "0"], "check_mode_off"),
        (&["plays", "0"], "handlers"),
        (&["plays", "0", "steps", "0"], "key"),
        (&["plays", "0", "steps", "0"], "uses"),
        (&["sets", "0"], "variables"),
        (&["sets", "0", "variables", "0"], "value"),
    ];
    for (place, name) in required {
        let text = form_error(changed(|v| remove_member(v, place, name)));
        assert!(text.contains(name) && text.contains("missing"), "{place:?} {name}: {text}");
    }
    let wrong_type: [(&[&str], &str, Json); 6] = [
        (&[], "ansible", Json::Int(2)),
        (&["plays", "0"], "controller", Json::str("yes")),
        (&["plays", "0"], "play", Json::str("1")),
        (&["plays", "0", "steps", "0"], "line", Json::Int(-1)),
        (&["plays", "0", "steps", "0"], "flags", Json::str("when")),
        (&["plays", "0", "steps", "0", "uses", "0"], "open", Json::Bool(false)),
    ];
    for (place, name, new) in wrong_type {
        let text = form_error(changed(|v| set_member(v, place, name, new)));
        assert!(text.contains(name), "{place:?} {name}: {text}");
    }
    assert!(form_error(changed(|v| set_member(v, &[], "format", Json::Int(2)))).contains("format"));
    assert!(form_error(read(&Json::Arr(Vec::new()))).contains("object"));
}

/// 10.7, 10.8: the closed lists of the reasons, the sources, the kinds, the flags, the ways and the status.
#[test]
fn p10_8_the_enums_are_closed() {
    let cases: [(&[&str], &str); 7] = [
        (&["plays", "1", "steps", "0", "unknown", "0"], "reason"),
        (&["sets", "0"], "source"),
        (&["sets", "0", "variables", "0", "value"], "kind"),
        (&["plays", "0"], "facts"),
        (&["plays", "0", "steps", "1", "defines", "0"], "how"),
        (&[], "status"),
        (&["plays", "0", "steps", "0", "flags"], "0"),
    ];
    for (place, name) in cases {
        let text = form_error(changed(|v| {
            if name == "0" {
                *member(v, &["plays", "0", "steps", "0", "flags", "0"]) = Json::str("delegate");
            } else {
                set_member(v, place, name, Json::str("other"));
            }
        }));
        assert!(text.contains("other") || text.contains("delegate"), "{name}: {text}");
    }
}

/// 10.9: a key has 64 lower-case hexadecimal characters, and two steps never have the same key.
#[test]
fn p10_9_the_keys() {
    for bad in ["", "abc", &"A".repeat(64), &"g".repeat(64), &"a".repeat(65)] {
        let text = form_error(changed(|v| set_member(v, &["plays", "0", "steps", "0"], "key", Json::str(bad))));
        assert!(text.contains("key") && text.contains("hexadecimal"), "{bad}: {text}");
    }
    let mut value = outline_json(&sample_outline());
    let first = member(&mut value, &["plays", "0", "steps", "0", "key"]).clone();
    set_member(&mut value, &["plays", "1", "steps", "0"], "key", first);
    assert!(form_error(read(&value)).contains("two steps have this key"));
}

/// 10.8: the numbers of the plays and the ids of the sets follow the order, and each reference exists.
#[test]
fn p10_8_numbers_and_references() {
    assert!(form_error(changed(|v| set_member(v, &["plays", "1"], "play", Json::Int(3)))).contains("expected 2"));
    assert!(form_error(changed(|v| set_member(v, &["sets", "1"], "id", Json::Int(5)))).contains("expected 2"));
    assert!(
        form_error(changed(|v| set_member(v, &["plays", "0"], "sets", Json::Arr(vec![Json::Int(9)]))))
            .contains("does not exist")
    );
    assert!(
        form_error(changed(|v| set_member(v, &["plays", "0", "steps", "0"], "sets", Json::Arr(vec![Json::Int(9)]))))
            .contains("does not exist")
    );
}

/// 10.8: the flags and the reserved names are in byte order, with no duplicate. A handler has the flag `handler`.
#[test]
fn p10_8_order_and_handler_flag() {
    let flags = Json::Arr(vec![Json::str("when"), Json::str("notify")]);
    assert!(
        form_error(changed(|v| set_member(v, &["plays", "0", "steps", "0"], "flags", flags))).contains("byte order")
    );
    let reserved = Json::Arr(vec![Json::str("omit"), Json::str("groups")]);
    assert!(form_error(changed(|v| set_member(v, &[], "reserved", reserved))).contains("byte order"));
    let twice = Json::Arr(vec![Json::str("groups"), Json::str("groups")]);
    assert!(form_error(changed(|v| set_member(v, &[], "reserved", twice))).contains("duplicate"));
    assert!(
        form_error(changed(|v| set_member(v, &["plays", "0", "handlers", "0"], "flags", Json::Arr(Vec::new()))))
            .contains("handler")
    );
}

/// 10.8: the status is `partial` exactly when a play or a step has an entry `unknown`.
#[test]
fn p10_8_the_status_follows_the_unknown_members() {
    assert!(form_error(changed(|v| set_member(v, &[], "status", Json::str("complete")))).contains("partial"));
    let mut plain = sample_outline();
    plain.plays[1].steps[0].unknown.clear();
    plain.status = testkit::status_of(&plain.plays);
    assert!(parse_outline(&outline_bytes(&plain), &bounds()).is_ok());
    plain.status = pupitre_core::plan::types::OutlineStatus::Partial;
    assert!(form_error(read(&outline_json(&plain))).contains("complete"));
}

/// 10.8: a path in the outline is a path of 2.1 in the form of the volume. It is never absolute.
#[test]
fn p10_8_the_paths_are_relative_forms() {
    for bad in ["/etc/passwd", "../x.yml", "a//b.yml", "roles/./x.yml", "", "a/b/c/d/e/f/g.yml"] {
        for place in [
            &["playbook"][..],
            &["plays", "0", "steps", "0", "file"][..],
            &["sets", "0", "file"][..],
            &["plays", "1", "steps", "0", "unknown", "0", "file"][..],
        ] {
            let (parent, name) = place.split_at(place.len() - 1);
            let text = form_error(changed(|v| set_member(v, parent, name[0], Json::str(bad))));
            assert!(text.contains("path"), "{bad} {place:?}: {text}");
        }
    }
    let text = form_error(changed(|v| {
        set_member(v, &["files"], "/abs/path.yml", Json::str("a".repeat(64)));
    }));
    assert!(text.contains("path"), "{text}");
    let text = form_error(changed(|v| set_member(v, &["files"], "playbooks/site.yml", Json::str("xyz"))));
    assert!(text.contains("hexadecimal"), "{text}");
}

/// 10.23: the bounds of the files, of the steps and of the uses give a limit, not a form error.
#[test]
fn p10_23_the_counts_give_a_limit() {
    let bytes = outline_bytes(&sample_outline());
    let files = sample_outline().files.len() as u32;
    assert!(parse_outline(&bytes, &OutlineBounds { max_files: files, ..bounds() }).is_ok());
    assert_eq!(
        parse_outline(&bytes, &OutlineBounds { max_files: files - 1, ..bounds() }),
        Err(OutlineError::Limit(Limit::MaxFiles))
    );
    // Four steps: two in the first play, one handler, one in the second play.
    assert!(parse_outline(&bytes, &OutlineBounds { max_steps: 4, ..bounds() }).is_ok());
    assert_eq!(
        parse_outline(&bytes, &OutlineBounds { max_steps: 3, ..bounds() }),
        Err(OutlineError::Limit(Limit::MaxSteps))
    );
    // One use in the first step.
    assert!(parse_outline(&bytes, &OutlineBounds { max_uses_per_step: 1, ..bounds() }).is_ok());
    assert_eq!(
        parse_outline(&bytes, &OutlineBounds { max_uses_per_step: 0, ..bounds() }),
        Err(OutlineError::Limit(Limit::MaxUsesPerStep))
    );
    for (limit, key) in [
        (Limit::MaxBytes, "runner.plan.max_bytes"),
        (Limit::MaxFiles, "runner.plan.max_files"),
        (Limit::MaxSteps, "runner.plan.max_steps"),
        (Limit::MaxUsesPerStep, "runner.plan.max_uses_per_step"),
    ] {
        assert_eq!(limit.key(), key);
    }
}

/// 2.10, 10.4: a depth of 16 levels is the bound of the reader. A path in a value has at most 8 names.
#[test]
fn p10_8_the_depth_bounds() {
    let deep = Json::Arr((0..9).map(|n| Json::str(format!("n{n}"))).collect());
    let text = form_error(changed(|v| {
        set_member(v, &["sets", "0", "variables", "0", "value"], "kind", Json::str("object"));
        set_member(v, &["sets", "0", "variables", "0", "value"], "paths", Json::Arr(vec![deep]));
    }));
    assert!(text.contains("1 to 8"), "{text}");
    let mut nested = Json::Arr(Vec::new());
    for _ in 0..20 {
        nested = Json::Arr(vec![nested]);
    }
    let bytes = json::to_canonical(&nested);
    assert!(json::parse(&bytes, ReadLimits::bytes(1 << 20)).is_err());
}

/// 10.8: the kinds of a value. `paths` belong to an object or a list, `uses` to a template, and a
/// value of Ansible Vault has no text.
#[test]
fn p10_8_the_value_forms() {
    let value_place = ["sets", "0", "variables", "0", "value"];
    let text =
        form_error(changed(|v| set_member(v, &value_place, "paths", Json::Arr(vec![Json::Arr(vec![Json::str("a")])]))));
    assert!(text.contains("only an object or a list"), "{text}");
    let uses =
        Json::Arr(vec![Json::object([("name", Json::str("x")), ("fields", Json::Arr(vec![Json::str("args")]))])]);
    let text = form_error(changed(|v| set_member(v, &value_place, "uses", uses)));
    assert!(text.contains("only a template"), "{text}");
    let text = form_error(changed(|v| set_member(v, &value_place, "kind", Json::str("encrypted"))));
    assert!(text.contains("no text"), "{text}");
}

/// 10.7: a `class` belongs to `load_error`, and a `plugin` to `lookup`.
#[test]
fn p10_7_class_and_plugin() {
    let place = ["plays", "1", "steps", "0", "unknown", "0"];
    let text = form_error(changed(|v| set_member(v, &place, "class", Json::str("template_src"))));
    assert!(text.contains("load_error"), "{text}");
    let text = form_error(changed(|v| {
        set_member(v, &place, "reason", Json::str("encrypted"));
    }));
    assert!(text.contains("plugin"), "{text}");
}

/// 10.4 steps 3 and 4: the outline holds no path and no hash that the copy does not hold.
#[test]
fn p10_4_the_check_against_the_copy() {
    let outline = sample_outline();
    let copy = copy_of(&outline);
    assert_eq!(check_copy(&outline, &copy), Ok(()));
    // A file of the member `files` that the copy does not hold.
    let mut missing = outline.clone();
    missing.files.insert(rel("playbooks/other.yml"), "a".repeat(64));
    assert!(matches!(check_copy(&missing, &copy), Err(OutlineError::Copy(t)) if t.contains("playbooks/other.yml")));
    // A hash that is not the hash of the file.
    let mut wrong = outline.clone();
    *wrong.files.get_mut(&rel("playbooks/site.yml")).unwrap() = "b".repeat(64);
    assert!(matches!(check_copy(&wrong, &copy), Err(OutlineError::Copy(t)) if t.contains("hash")));
    // The file of a step, the file of a set and the playbook.
    let mut step = outline.clone();
    step.plays[0].steps[0].file = "roles/none/tasks/main.yml".into();
    assert!(matches!(check_copy(&step, &copy), Err(OutlineError::Copy(t)) if t.contains("roles/none")));
    let mut set = outline.clone();
    set.sets[0].file = "roles/none/defaults/main.yml".into();
    assert!(matches!(check_copy(&set, &copy), Err(OutlineError::Copy(t)) if t.contains("roles/none")));
    let mut other = FileMap::new(layout());
    other.insert(FileEntry::new(rel("playbooks/other.yml"), b"x".to_vec(), FileClass::Playbook));
    assert!(matches!(check_copy(&outline, &other), Err(OutlineError::Copy(t)) if t.contains("playbook")));
}

/// The output of the helper (ansible-core 2.19) for the fixture `full` of the helper tests, and the
/// files of that fixture, read from the tree of the runner crate.
fn golden() -> (Vec<u8>, FileMap) {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let bytes = std::fs::read(root.join("tests/outline_golden/full.json")).expect("the golden outline");
    let fixture = root.join("../pupitre-runner/tests/plan/fixtures/full");
    let mut map = FileMap::new(layout());
    let mut stack = vec![fixture.clone()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else {
                let text = path.strip_prefix(&fixture).unwrap().to_string_lossy().replace('\\', "/");
                map.insert(FileEntry::new(rel(&text), std::fs::read(&path).unwrap(), FileClass::Other));
            }
        }
    }
    (bytes, map)
}

/// 10.4, 10.8: the output of a real helper passes the reader and the check against the copy, and the
/// writer of the core gives the same bytes as the writer of the helper (2.4).
#[test]
fn p10_8_the_output_of_the_helper_is_read_and_written_back_byte_for_byte() {
    let (bytes, copy) = golden();
    let outline = parse_outline(&bytes, &bounds()).expect("the reader accepts the helper output");
    assert_eq!(check_copy(&outline, &copy), Ok(()));
    assert_eq!(outline_bytes(&outline), bytes);
    assert!(!outline.plays.is_empty() && !outline.sets.is_empty());
    assert!(outline.plays.iter().flat_map(|p| p.steps.iter()).any(|s| s.include.is_some()));
}
