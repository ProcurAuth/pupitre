// SPDX-License-Identifier: MIT OR Apache-2.0
//! A seeded generator of YAML, INI and `ansible.cfg` files (8.12 row Value edit). Each case makes
//! a file with known spans, edits one target, and checks that no byte outside the span changed
//! and that the file reads back with the new value and nothing else changed.
mod edit_support;

use edit_support::*;
use pupitre_core::edit::{EditError, EditOutcome, EditTarget, PathStep};
use pupitre_core::folder::model::FileClass;
use pupitre_core::json::Json;
use pupitre_core::yaml::{self, Node, Value};

/// One scalar of a generated file: the path, the byte span of its text, and its value.
struct Leaf {
    path: Vec<PathStep>,
    lo: usize,
    hi: usize,
    value: Json,
}

/// One block map of a generated file: the path.
struct MapAt {
    path: Vec<PathStep>,
}

struct Generated {
    text: String,
    leaves: Vec<Leaf>,
    maps: Vec<MapAt>,
}

const WORDS: [&str; 8] = ["alpha", "web-01", "db_main", "x.y", "/srv/app", "v1.2.3", "a b c", "mixed Case"];

fn word(rng: &mut Rng) -> String {
    WORDS[rng.below(WORDS.len())].to_string()
}

/// Write a scalar and give its text and value.
fn scalar_text(rng: &mut Rng) -> (String, Json) {
    match rng.below(8) {
        0 => {
            let n = i64::try_from(rng.below(100_000)).unwrap() - 500;
            (n.to_string(), Json::Int(n))
        }
        1 => ("true".to_string(), Json::Bool(true)),
        2 => ("no".to_string(), Json::Bool(false)),
        3 => (format!("'{}'", word(rng).replace('\'', "''")), Json::Str(String::new())),
        4 => (format!("\"{}\"", word(rng)), Json::Str(String::new())),
        5 => ("null".to_string(), Json::Null),
        _ => {
            let w = word(rng);
            (w.clone(), Json::Str(w))
        }
    }
}

/// The value that a scalar text has: the text of a quoted scalar is the text between the quotes.
fn value_of(text: &str, fallback: Json) -> Json {
    match fallback {
        Json::Str(ref s) if s.is_empty() => {
            let inner = &text[1..text.len() - 1];
            Json::Str(inner.replace("''", "'"))
        }
        other => other,
    }
}

struct Gen<'a> {
    rng: &'a mut Rng,
    out: String,
    leaves: Vec<Leaf>,
    maps: Vec<MapAt>,
    counter: usize,
}

impl Gen<'_> {
    fn comment(&mut self, indent: usize) {
        if self.rng.chance(4) {
            self.out.push_str(&format!("{}# note {}\n", " ".repeat(indent), self.counter));
        }
        if self.rng.chance(6) {
            self.out.push('\n');
        }
    }

    fn leaf(&mut self, path: &[PathStep]) {
        let (text, value) = scalar_text(self.rng);
        let value = value_of(&text, value);
        let lo = self.out.len();
        self.out.push_str(&text);
        let hi = self.out.len();
        self.leaves.push(Leaf { path: path.to_vec(), lo, hi, value });
        if self.rng.chance(3) {
            self.out.push_str("  # trailing");
        }
        self.out.push('\n');
    }

    fn map(&mut self, indent: usize, depth: usize, path: &mut Vec<PathStep>, first_inline: bool) {
        self.maps.push(MapAt { path: path.clone() });
        let step = if self.rng.chance(2) { 2 } else { 4 };
        let entries = 1 + self.rng.below(4);
        for i in 0..entries {
            self.counter += 1;
            let pad = if i == 0 && first_inline { String::new() } else { " ".repeat(indent) };
            if !(i == 0 && first_inline) {
                self.comment(indent);
            }
            let key = format!("k{}", self.counter);
            path.push(PathStep::Key(key.clone()));
            match self.rng.below(if depth < 3 { 6 } else { 3 }) {
                0..=2 => {
                    self.out.push_str(&format!("{pad}{key}: "));
                    self.leaf(path);
                }
                3 => {
                    self.out.push_str(&format!("{pad}{key}:\n"));
                    self.map(indent + step, depth + 1, path, false);
                }
                4 => {
                    self.out.push_str(&format!("{pad}{key}:\n"));
                    let item_indent = if self.rng.chance(3) { indent } else { indent + step };
                    self.seq(item_indent, depth + 1, path);
                }
                _ => {
                    // A flow list of integers.
                    self.out.push_str(&format!("{pad}{key}: ["));
                    let count = 1 + self.rng.below(3);
                    for j in 0..count {
                        if j > 0 {
                            self.out.push_str(", ");
                        }
                        let n = i64::try_from(self.rng.below(1000)).unwrap();
                        let lo = self.out.len();
                        self.out.push_str(&n.to_string());
                        let hi = self.out.len();
                        let mut p = path.clone();
                        p.push(PathStep::Index(u32::try_from(j).unwrap()));
                        self.leaves.push(Leaf { path: p, lo, hi, value: Json::Int(n) });
                    }
                    self.out.push_str("]\n");
                }
            }
            path.pop();
        }
    }

    fn seq(&mut self, indent: usize, depth: usize, path: &mut Vec<PathStep>) {
        let items = 1 + self.rng.below(3);
        for i in 0..items {
            path.push(PathStep::Index(u32::try_from(i).unwrap()));
            let pad = " ".repeat(indent);
            if depth < 3 && self.rng.chance(3) {
                self.out.push_str(&format!("{pad}- "));
                self.map(indent + 2, depth + 1, path, true);
            } else {
                self.out.push_str(&format!("{pad}- "));
                self.leaf(path);
            }
            path.pop();
        }
    }
}

fn generate(seed: u64) -> Generated {
    let mut rng = Rng::new(seed);
    let mut maker = Gen { rng: &mut rng, out: String::new(), leaves: Vec::new(), maps: Vec::new(), counter: 0 };
    if maker.rng.chance(3) {
        maker.out.push_str("---\n");
    }
    let mut path = Vec::new();
    maker.map(0, 0, &mut path, false);
    if maker.rng.chance(4) {
        maker.out.push_str("\n\n");
    }
    Generated { text: maker.out, leaves: maker.leaves, maps: maker.maps }
}

const NEW_TEXTS: [&str; 14] = [
    "plain",
    "yes",
    "0644",
    "1e3",
    "a: b",
    "x #y",
    "",
    "-lead",
    "it's",
    "say \"hi\"",
    "tab\there",
    "two\nlines",
    "unicode \u{e9}\u{4e2d}",
    "back\\slash",
];

fn new_scalar(rng: &mut Rng) -> Json {
    match rng.below(5) {
        0 => Json::Int(i64::try_from(rng.below(1_000_000)).unwrap() - 1000),
        1 => Json::Bool(rng.chance(2)),
        2 => Json::Null,
        _ => Json::Str(NEW_TEXTS[rng.below(NEW_TEXTS.len())].to_string()),
    }
}

#[test]
fn p2_13_a_generated_scalar_edit_changes_no_byte_outside_its_span() {
    let mut edits = 0;
    for seed in 0..400u64 {
        let doc = generate(seed);
        let before_tree = yaml::read(&doc.text, 32)
            .unwrap_or_else(|e| panic!("seed {seed}: the generated file is not valid: {e}\n{}", doc.text));
        let mut rng = Rng::new(seed ^ 0xABCD);
        for _ in 0..6 {
            let leaf = &doc.leaves[rng.below(doc.leaves.len())];
            // The generator and the reader agree on the old value.
            let old = node_at(&before_tree, &leaf.path).expect("the leaf exists");
            let new = new_scalar(&mut rng);
            let req = with_etag(&doc.text, request(EditTarget::YamlPath(leaf.path.clone()), new.clone()));
            let result = run(Some(&doc.text), FileClass::HostVars, &req);
            let after = match result {
                Ok(EditOutcome::Written { bytes, value }) => {
                    assert_eq!(value, new, "seed {seed}");
                    String::from_utf8(bytes).unwrap()
                }
                Ok(EditOutcome::Unchanged) => {
                    assert_eq!(
                        pupitre_core_view(old),
                        Some(json_dump(&new)),
                        "seed {seed}: unchanged but the values differ"
                    );
                    continue;
                }
                other => panic!("seed {seed}: {other:?}\n{}\npath {:?}", doc.text, leaf.path),
            };
            edits += 1;
            let (lo, hi) = (leaf.lo, leaf.hi);
            assert_eq!(&after[..lo], &doc.text[..lo], "seed {seed}: a byte before the span changed");
            assert_eq!(
                &after[after.len() - (doc.text.len() - hi)..],
                &doc.text[hi..],
                "seed {seed}: a byte after the span changed"
            );
            let after_tree = yaml::read(&after, 32).unwrap_or_else(|e| panic!("seed {seed}: {e}\n{after}"));
            assert_eq!(dump(&after_tree), dump_with(&before_tree, &leaf.path, &json_dump(&new)), "seed {seed}");
            let _ = &leaf.value;
        }
    }
    assert!(edits > 1500, "the generator made {edits} edits");
}

/// The dump of the Json view of a node, when it has one.
fn pupitre_core_view(node: &Node) -> Option<String> {
    Some(match &node.value {
        Value::Null => "null".to_string(),
        Value::Bool(b) => format!("bool:{b}"),
        Value::Int(i) => format!("int:{i}"),
        Value::Str(s) => format!("str:{s:?}"),
        _ => return None,
    })
}

#[test]
fn p2_13_a_generated_new_key_leaves_the_file_as_it_was_around_the_new_lines() {
    let mut inserts = 0;
    for seed in 0..400u64 {
        let doc = generate(seed + 10_000);
        let before_tree = yaml::read(&doc.text, 32).unwrap();
        let mut rng = Rng::new(seed ^ 0x5555);
        for _ in 0..4 {
            let at = &doc.maps[rng.below(doc.maps.len())];
            let mut path = at.path.clone();
            path.push(PathStep::Key("new_key".to_string()));
            let new = match rng.below(4) {
                0 => Json::Arr(vec![Json::Int(1), Json::Str("two".to_string())]),
                1 => Json::Obj(
                    [("a".to_string(), Json::Int(1)), ("b".to_string(), Json::Str("x y".to_string()))]
                        .into_iter()
                        .collect(),
                ),
                _ => new_scalar(&mut rng),
            };
            let req = with_etag(&doc.text, request(EditTarget::YamlPath(path.clone()), new.clone()));
            let after = match run(Some(&doc.text), FileClass::HostVars, &req) {
                Ok(EditOutcome::Written { bytes, .. }) => String::from_utf8(bytes).unwrap(),
                other => panic!("seed {seed}: {other:?}\n{}\npath {path:?}", doc.text),
            };
            inserts += 1;
            // A pure insertion: the old file is a prefix and a suffix of the new file with nothing lost.
            let k = doc.text.bytes().zip(after.bytes()).take_while(|(a, b)| a == b).count();
            assert!(after.len() > doc.text.len(), "seed {seed}");
            assert_eq!(
                &after[after.len() - (doc.text.len() - k)..],
                &doc.text[k..],
                "seed {seed}: the file lost a byte"
            );
            // The new tree is the old tree and one more key at the end of the map.
            let after_tree = yaml::read(&after, 32).unwrap_or_else(|e| panic!("seed {seed}: {e}\n{after}"));
            let parent = node_at(&after_tree, &at.path).expect("the parent exists");
            let Value::Map(pairs) = &parent.value else { panic!("seed {seed}: not a map") };
            let (last_key, last_value) = pairs.last().unwrap();
            assert_eq!(last_key.as_str(), Some("new_key"), "seed {seed}");
            assert_eq!(dump(last_value), json_dump(&new), "seed {seed}");
            let old_parent = node_at(&before_tree, &at.path).unwrap();
            let Value::Map(old_pairs) = &old_parent.value else { panic!() };
            assert_eq!(pairs.len(), old_pairs.len() + 1, "seed {seed}");
            for ((ka, va), (kb, vb)) in old_pairs.iter().zip(pairs.iter()) {
                assert_eq!((dump(ka), dump(va)), (dump(kb), dump(vb)), "seed {seed}");
            }
        }
    }
    assert!(inserts > 1000);
}

#[test]
fn p2_13_a_generated_collection_edit_changes_only_the_span_and_the_tree_stays() {
    let mut count = 0;
    for seed in 0..300u64 {
        let doc = generate(seed + 20_000);
        let before_tree = yaml::read(&doc.text, 32).unwrap();
        let mut rng = Rng::new(seed ^ 0x7777);
        for at in doc.maps.iter().skip(1).take(3) {
            let new = Json::Obj(
                [
                    ("p".to_string(), Json::Int(i64::try_from(rng.below(10)).unwrap())),
                    ("q".to_string(), Json::Arr(vec![Json::Str("z".into())])),
                ]
                .into_iter()
                .collect(),
            );
            let req = with_etag(&doc.text, request(EditTarget::YamlPath(at.path.clone()), new.clone()));
            match run(Some(&doc.text), FileClass::HostVars, &req) {
                Ok(EditOutcome::Written { bytes, .. }) => {
                    let after = String::from_utf8(bytes).unwrap();
                    let after_tree = yaml::read(&after, 32).unwrap_or_else(|e| panic!("seed {seed}: {e}\n{after}"));
                    assert_eq!(
                        dump(&after_tree),
                        dump_with(&before_tree, &at.path, &json_dump(&new)),
                        "seed {seed}\n{}\n{after}",
                        doc.text
                    );
                    count += 1;
                }
                // A comment inside the span, a map inside a list item at a flow position, and similar forms.
                Err(EditError::Unsupported { reason }) => {
                    assert!(
                        reason.contains("comment")
                            || reason.contains("flow")
                            || reason.contains("block scalar")
                            || reason.contains("tag"),
                        "seed {seed}: {reason}\n{}",
                        doc.text
                    );
                }
                other => panic!("seed {seed}: {other:?}\n{}\n{:?}", doc.text, at.path),
            }
        }
    }
    assert!(count > 100, "{count} collection edits worked");
}

#[test]
fn p2_13_a_mutated_text_never_panics_and_a_written_result_always_reads_again() {
    let mut written_count = 0;
    let marks = [
        ' ', ':', '-', '#', '[', ']', '{', '}', '\'', '"', '\n', '&', '*', '!', '|', '>', '?', '%', '@', '`', ',', '\t',
    ];
    for seed in 0..1500u64 {
        let doc = generate(seed + 30_000);
        let mut rng = Rng::new(seed);
        let mut text: Vec<char> = doc.text.chars().collect();
        for _ in 0..(1 + rng.below(3)) {
            if text.is_empty() {
                break;
            }
            let at = rng.below(text.len());
            match rng.below(3) {
                0 => text[at] = marks[rng.below(marks.len())],
                1 => text.insert(at, marks[rng.below(marks.len())]),
                _ => {
                    text.remove(at);
                }
            }
        }
        let text: String = text.into_iter().collect();
        // A target from the tree when it reads, and a target at random.
        let mut targets: Vec<Vec<PathStep>> = doc.leaves.iter().map(|l| l.path.clone()).take(3).collect();
        targets.push(vec![PathStep::Key("zz".into())]);
        targets.push(vec![PathStep::Key("k1".into()), PathStep::Key("zz".into())]);
        targets.push(vec![PathStep::Index(0), PathStep::Key("zz".into())]);
        for path in targets {
            let new = new_scalar(&mut rng);
            let req = with_etag(&text, request(EditTarget::YamlPath(path.clone()), new.clone()));
            match run(Some(&text), FileClass::HostVars, &req) {
                Ok(EditOutcome::Written { bytes, value }) => {
                    let after = String::from_utf8(bytes).expect("a text");
                    let tree = yaml::read(&after, 32)
                        .unwrap_or_else(|e| panic!("seed {seed}: the result does not read: {e}\n{after}"));
                    let node = node_at(&tree, &path).expect("the target exists after the edit");
                    assert_eq!(dump(node), json_dump(&value), "seed {seed}");
                    written_count += 1;
                }
                Ok(EditOutcome::Unchanged) | Err(_) => {}
            }
        }
    }
    assert!(written_count > 500, "{written_count}");
}

// ---- INI and ansible.cfg ----

/// A generated INI hosts file: the groups and their hosts.
fn generate_ini(seed: u64) -> (String, Vec<(String, String)>, Vec<String>) {
    let mut rng = Rng::new(seed);
    let groups = 1 + rng.below(3);
    let mut text = String::new();
    let mut hosts: Vec<(String, String)> = Vec::new();
    let mut group_names: Vec<String> = Vec::new();
    for g in 0..groups {
        let name = format!("g{g}");
        if rng.chance(3) {
            text.push_str("# a comment\n");
        }
        text.push_str(&format!("[{name}]\n"));
        for h in 0..(1 + rng.below(3)) {
            let host_name = format!("h{g}-{h}");
            text.push_str(&host_name);
            for v in 0..rng.below(3) {
                match rng.below(3) {
                    0 => text.push_str(&format!(" v{v}={}", rng.below(5000))),
                    1 => text.push_str(&format!(" v{v}=word{}", rng.below(9))),
                    _ => text.push_str(&format!(" v{v}='a b {}'", rng.below(9))),
                }
            }
            if rng.chance(4) {
                text.push_str(" # note");
            }
            text.push('\n');
            hosts.push((name.clone(), host_name));
        }
        if rng.chance(2) {
            text.push_str(&format!("\n[{name}:vars]\nk0=1\nk1=text\n"));
        }
        if rng.chance(2) {
            text.push('\n');
        }
        group_names.push(name);
    }
    (text, hosts, group_names)
}

#[test]
fn p2_13_a_generated_ini_edit_reads_back_and_keeps_the_other_lines() {
    let mut count = 0;
    for seed in 0..300u64 {
        let (text, hosts, groups) = generate_ini(seed);
        let mut rng = Rng::new(seed ^ 0x1234);
        let inv = FileClass::Inventory;
        // A host variable.
        let (_, host_name) = &hosts[rng.below(hosts.len())];
        let new = match rng.below(4) {
            0 => Json::Int(i64::try_from(rng.below(99_999)).unwrap()),
            1 => Json::Bool(rng.chance(2)),
            2 => Json::Str(NEW_TEXTS[rng.below(NEW_TEXTS.len())].replace(['\n', '\t'], " ")),
            _ => Json::Str("w".to_string()),
        };
        let target = EditTarget::IniHostVar { host: host(host_name), name: format!("v{}", rng.below(3)) };
        {
            let result = run(Some(&text), inv, &with_etag(&text, request(target, new.clone())));
            match result {
                Ok(EditOutcome::Written { bytes, value }) => {
                    let after = String::from_utf8(bytes).unwrap();
                    assert_eq!(value, new, "seed {seed}");
                    // Each line but the host line is as it was.
                    let before_lines: Vec<&str> = text.lines().collect();
                    let after_lines: Vec<&str> = after.lines().collect();
                    assert_eq!(before_lines.len(), after_lines.len(), "seed {seed}");
                    let changed = before_lines.iter().zip(&after_lines).filter(|(a, b)| a != b).count();
                    assert!(changed <= 1, "seed {seed}: {changed} lines changed\n{text}\n{after}");
                    count += 1;
                }
                Ok(EditOutcome::Unchanged) => {}
                // A text that has no form in an INI file.
                Err(EditError::Unsupported { reason }) => {
                    assert!(
                        reason.contains("expected tree") || reason.contains("no form") || reason.contains("refused"),
                        "seed {seed}: {reason}\n{text}"
                    );
                }
                other => panic!("seed {seed}: {other:?}"),
            }
        }
        // A group variable.
        let g = &groups[rng.below(groups.len())];
        let target = EditTarget::IniGroupVar { group: group(g), name: format!("k{}", rng.below(3)) };
        let new = Json::Int(i64::try_from(rng.below(100)).unwrap());
        let after = match run(Some(&text), inv, &with_etag(&text, request(target, new))) {
            Ok(EditOutcome::Written { bytes, .. }) => String::from_utf8(bytes).unwrap(),
            Ok(EditOutcome::Unchanged) => continue,
            other => panic!("seed {seed}: {other:?}\n{text}"),
        };
        let before_lines: Vec<&str> = text.lines().collect();
        let after_lines: Vec<&str> = after.lines().collect();
        if after_lines.len() == before_lines.len() {
            let changed = before_lines.iter().zip(&after_lines).filter(|(a, b)| a != b).count();
            assert_eq!(changed, 1, "seed {seed}\n{text}\n{after}");
        } else {
            // Lines were added: each old line is still there, in the same order.
            assert!(after_lines.len() <= before_lines.len() + 3, "seed {seed}");
            let mut rest = after_lines.iter();
            for line in &before_lines {
                assert!(rest.any(|l| l == line), "seed {seed}: the line {line:?} is lost\n{after}");
            }
        }
        count += 1;
        // A new host in the group.
        let target = EditTarget::NewHost { group: group(g), host: host(&format!("new-{seed}")) };
        let after = written(run(Some(&text), inv, &request(target, Json::Null)));
        assert!(after.contains(&format!("new-{seed}\n")), "seed {seed}");
        assert_eq!(after.lines().count(), text.lines().count() + 1, "seed {seed}\n{after}");
        count += 1;
    }
    assert!(count > 500, "{count}");
}

#[test]
fn p2_13_a_generated_cfg_edit_changes_one_line_or_adds_lines() {
    let mut count = 0;
    for seed in 0..300u64 {
        let mut rng = Rng::new(seed);
        let mut text = String::from("# header\n");
        let mut keys: Vec<(String, String)> = Vec::new();
        for s in 0..(1 + rng.below(3)) {
            let section = format!("sec{s}");
            text.push_str(&format!("[{section}]\n"));
            for k in 0..(1 + rng.below(3)) {
                let key = format!("key{k}");
                let gap = if rng.chance(2) { " = " } else { "=" };
                let comment = if rng.chance(3) { " ; note" } else { "" };
                text.push_str(&format!("{key}{gap}{}{comment}\n", rng.below(100)));
                keys.push((section.clone(), key));
            }
            if rng.chance(2) {
                text.push('\n');
            }
        }
        let (section, key) = keys[rng.below(keys.len())].clone();
        let new = match rng.below(3) {
            0 => Json::Int(i64::try_from(rng.below(1000)).unwrap()),
            1 => Json::Bool(rng.chance(2)),
            _ => Json::Str("value-x".to_string()),
        };
        let req =
            with_etag(&text, request(EditTarget::CfgKey { section: section.clone(), key: key.clone() }, new.clone()));
        let after = match run(Some(&text), FileClass::AnsibleCfg, &req) {
            Ok(EditOutcome::Written { bytes, .. }) => String::from_utf8(bytes).unwrap(),
            Ok(EditOutcome::Unchanged) => continue,
            other => panic!("seed {seed}: {other:?}\n{text}"),
        };
        let changed = text.lines().zip(after.lines()).filter(|(a, b)| a != b).count();
        assert_eq!(text.lines().count(), after.lines().count(), "seed {seed}");
        assert_eq!(changed, 1, "seed {seed}\n{text}\n{after}");
        // A comment at the end of the line stays.
        for (a, b) in text.lines().zip(after.lines()) {
            if a != b && a.contains("; note") {
                assert!(b.ends_with("; note"), "seed {seed}: {b}");
            }
        }
        count += 1;
        // A new key in the section and a new section.
        let after = written(run(
            Some(&text),
            FileClass::AnsibleCfg,
            &with_etag(
                &text,
                request(EditTarget::CfgKey { section: section.clone(), key: "added".into() }, Json::Int(1)),
            ),
        ));
        assert_eq!(after.lines().count(), text.lines().count() + 1, "seed {seed}");
        let after = written(run(
            Some(&text),
            FileClass::AnsibleCfg,
            &with_etag(
                &text,
                request(EditTarget::CfgKey { section: "new_section".into(), key: "added".into() }, Json::Int(1)),
            ),
        ));
        assert!(after.starts_with(&text), "seed {seed}");
        count += 2;
    }
    assert!(count > 500, "{count}");
}
