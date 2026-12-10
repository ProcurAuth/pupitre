// SPDX-License-Identifier: MIT OR Apache-2.0
//! Tests of a labelled block inside a block with no label (6.12): `app { item "a" { } }`.

use hclconf::{check_text, BlockDesc, CapturedEnvironment, KeyDesc, Kind, Ref, Schema, TextRule, Value};

static BLOCKS: [BlockDesc; 4] = [
    BlockDesc::new("app", "app", "The application."),
    BlockDesc::new("app.item", "item", "An item.").labelled(0, 3, "first"),
    BlockDesc::new("app.after", "after", "The block after the items."),
    BlockDesc::new("tail", "tail", "A block after the application."),
];

static KEYS: [KeyDesc; 4] = [
    KeyDesc::new("app.name", Kind::Text { min: 1, max: 20, rule: TextRule::NoControl }, "The name.")
        .both(Ref::Str("x")),
    KeyDesc::new("app.item.size", Kind::Integer { min: 0, max: 100 }, "The size.").both(Ref::Int(5)),
    KeyDesc::new("app.after.flag", Kind::Bool, "The flag.").both(Ref::Bool(false)),
    KeyDesc::new("tail.last", Kind::Integer { min: 0, max: 9 }, "The last key.").both(Ref::Int(1)),
];

static SCHEMA: Schema = Schema { blocks: &BLOCKS, keys: &KEYS };

fn env() -> CapturedEnvironment {
    CapturedEnvironment::from_pairs(Vec::<(String, String)>::new())
}

#[test]
fn a_labelled_block_inside_a_block_with_no_label_is_valid() {
    assert_eq!(SCHEMA.validate(), Ok(()));
}

#[test]
fn the_label_check_of_a_path_sees_the_block_and_the_blocks_above() {
    // A key path inside a labelled block has a label, at any depth.
    assert!(SCHEMA.path_has_label("app.item"));
    assert!(!SCHEMA.path_has_label("app"));
    assert!(!SCHEMA.path_has_label("app.after"));
}

const FILE: &str = r#"
app {
  name = "demo"
  after {
    flag = true
  }
  item "a" {
    size = 7
  }
}

tail {
  last = 2
}
"#;

#[test]
fn the_keys_are_reported_in_the_order_of_the_table() {
    let checked = check_text(FILE, &SCHEMA, &env()).expect("valid file");
    let paths: Vec<&str> = checked.keys().iter().map(|k| k.path).collect();
    assert_eq!(paths, vec!["app.name", "app.item.size", "app.after.flag", "tail.last"]);
}

#[test]
fn the_labelled_block_has_one_label() {
    let checked = check_text(FILE, &SCHEMA, &env()).expect("valid file");
    assert_eq!(checked.labels("app.item"), vec!["a"]);
    let size = checked.get_in("a", "app.item.size").expect("size");
    assert_eq!(size.value, Value::Int(7));
    assert_eq!(size.sub_label, None);
    // The keys outside the labelled block have no label.
    assert!(checked.get("app.after.flag").is_some());
    assert!(checked.has_block("app.after"));
}

#[test]
fn the_labelled_blocks_come_in_file_order_with_their_keys() {
    let text = "app {\n  name = \"x\"\n  after {\n    flag = false\n  }\n  item \"b\" {\n    size = 1\n  }\n  item \"a\" {\n    size = 2\n  }\n}\ntail {\n  last = 1\n}\n";
    let checked = check_text(text, &SCHEMA, &env()).expect("valid file");
    assert_eq!(checked.labels("app.item"), vec!["b", "a"]);
    let sizes: Vec<(Option<&str>, &Value)> =
        checked.keys().iter().filter(|k| k.path == "app.item.size").map(|k| (k.label.as_deref(), &k.value)).collect();
    assert_eq!(sizes, vec![(Some("b"), &Value::Int(1)), (Some("a"), &Value::Int(2))]);
}

#[test]
fn a_block_without_its_label_is_an_error() {
    let errors = check_text("app {\n  item {\n  }\n}\n", &SCHEMA, &env()).expect_err("no label");
    assert!(errors.iter().any(|e| e.to_string().contains("expected one label")), "{errors:?}");
}
