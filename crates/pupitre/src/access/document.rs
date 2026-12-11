// SPDX-License-Identifier: MIT OR Apache-2.0
//! The action document of 3.12, built from the actions of `pupitre_core::action` (3.9).

use procurauth_pep::document::{ActionDocument, ActionDocumentBuilder, ServedDocument};
use pupitre_core::action::{Action, MAX_HOSTS, NodeType};
use pupitre_core::json::Json;

/// The three types below the service (3.12): the name, the parent and the description.
const TYPES: [(&str, &str, &str); 3] = [
    ("volume", "service", "The Ansible folder that the instance serves."),
    ("inventory", "volume", "One inventory of the volume."),
    ("playbook", "inventory", "One playbook, run against one inventory."),
];
/// The label of the ceiling `max_hosts` (3.12).
const CEILING_LABEL: &str = "Most hosts of one run";
/// The description of the ceiling `max_hosts` (3.12).
const CEILING_DESCRIPTION: &str = "The most hosts that one run can reach.";
/// The unit of the ceiling `max_hosts` (3.12).
const CEILING_UNIT: &str = "hosts";

/// The configuration values that decide which actions the document lists (3.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DocumentFacts {
    /// `runner.enabled`
    pub runner_enabled: bool,
    /// `runner.server_key_store`
    pub server_key_store: bool,
    /// `runner.max_hosts`: the `max` of the ceiling `max_hosts` (3.11).
    pub max_hosts: u64,
    /// `storage.read_only`: with `true`, the action `file.write` does not exist (3.3).
    pub read_only: bool,
}

/// The actions that 3.3 publishes, in the order of 3.9.
pub fn published(runner_enabled: bool, server_key_store: bool, read_only: bool) -> Vec<Action> {
    Action::ALL
        .into_iter()
        .filter(|a| !(read_only && *a == Action::FileWrite))
        .filter(|a| runner_enabled || !a.needs_runner())
        .filter(|a| (runner_enabled && server_key_store) || !a.needs_key_store())
        .collect()
}

/// The most questions that the display filter asks for one item of the options route and for its
/// parent (3.15, 3.16): the minimum of `access.options_max_questions`. For each type below the
/// service, count the published actions that list the type, and add the count of the parent type.
pub fn most_questions_of_one_item(actions: &[Action]) -> usize {
    let count = |t: NodeType| actions.iter().filter(|a| a.resource_types().contains(&t)).count();
    [
        (NodeType::Volume, None),
        (NodeType::Inventory, Some(NodeType::Volume)),
        (NodeType::Playbook, Some(NodeType::Inventory)),
    ]
    .into_iter()
    .map(|(t, parent)| count(t) + parent.map_or(0, count))
    .max()
    .unwrap_or(0)
}

/// The action document of 3.12, built with the builder of the library `procurauth-pep`. The
/// builder checks the rules of P 5.2, P 5.3 and P 6.1. The error is the first finding.
pub fn library_document(audience: &str, facts: DocumentFacts) -> Result<ActionDocument, String> {
    let mut builder = ActionDocumentBuilder::new(audience);
    for (name, parent, description) in TYPES {
        builder = builder.resource_type(name, parent, description);
    }
    let actions = published(facts.runner_enabled, facts.server_key_store, facts.read_only);
    for action in &actions {
        let types: Vec<&str> = action.resource_types().iter().map(|t| t.name()).collect();
        builder = builder.action(action.name(), &types, action.description(), action.ceilings());
    }
    if facts.runner_enabled {
        builder = builder.ceiling(MAX_HOSTS, CEILING_LABEL, CEILING_DESCRIPTION, CEILING_UNIT, 1, facts.max_hosts);
    }
    builder.build().map_err(|findings| {
        findings.first().map_or_else(|| "the action document is not valid".to_owned(), ToString::to_string)
    })
}

/// The bytes that the route of 3.12 serves: the document of the library as compact JSON.
pub fn action_document_bytes(audience: &str, facts: DocumentFacts) -> Result<Vec<u8>, String> {
    let document = library_document(audience, facts)?;
    let served = ServedDocument::new(&document).map_err(|findings| {
        findings.first().map_or_else(|| "the action document is not valid".to_owned(), ToString::to_string)
    })?;
    Ok(served.body().to_vec())
}

/// The action document of 3.12 as a JSON value, built from the actions of 3.9. With
/// `runner.enabled = false` it has no member `limits` (P 5.2a).
pub fn action_document(audience: &str, facts: DocumentFacts) -> Json {
    let resource_types = TYPES
        .iter()
        .map(|(name, parent, description)| {
            Json::object([
                ("description", Json::str(*description)),
                ("name", Json::str(*name)),
                ("parent", Json::str(*parent)),
            ])
        })
        .collect();
    let actions = published(facts.runner_enabled, facts.server_key_store, facts.read_only)
        .into_iter()
        .map(|a| {
            let mut pairs = vec![
                ("description", Json::str(a.description())),
                ("name", Json::str(a.name())),
                ("resource_types", Json::Arr(a.resource_types().iter().map(|t| Json::str(t.name())).collect())),
            ];
            if !a.ceilings().is_empty() {
                pairs.push(("limits", Json::Arr(a.ceilings().iter().map(|c| Json::str(*c)).collect())));
            }
            Json::object(pairs)
        })
        .collect();
    let mut pairs = vec![
        ("actions", Json::Arr(actions)),
        ("resource_types", Json::Arr(resource_types)),
        ("server", Json::str(audience)),
    ];
    if facts.runner_enabled {
        pairs.push((
            "limits",
            Json::Arr(vec![Json::object([
                ("description", Json::str(CEILING_DESCRIPTION)),
                ("kind", Json::str("ceiling")),
                ("label", Json::str(CEILING_LABEL)),
                ("max", Json::Int(i64::try_from(facts.max_hosts).unwrap_or(i64::MAX))),
                ("min", Json::Int(1)),
                ("name", Json::str(MAX_HOSTS)),
                ("unit", Json::str(CEILING_UNIT)),
            ])]),
        ));
    }
    Json::object(pairs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pupitre_core::json::{self, ReadLimits};

    const FULL: DocumentFacts =
        DocumentFacts { runner_enabled: true, server_key_store: true, max_hosts: 100, read_only: false };

    /// The JSON block of 3.12 in the specification. The heading `### 3.12 The action document`
    /// starts the search.
    fn block_of_3_12() -> Json {
        let heading = "### 3.12 The action document";
        let text = include_str!("../../../../docs/03-access.md");
        let section =
            text.split(heading).nth(1).unwrap_or_else(|| panic!("the heading {heading:?} is not in docs/03-access.md"));
        let block = section
            .split("```json\n")
            .nth(1)
            .unwrap_or_else(|| panic!("the section {heading:?} has no JSON block"))
            .split("```")
            .next()
            .unwrap_or_default();
        json::parse(block.as_bytes(), ReadLimits::bytes(65_536)).unwrap()
    }

    fn names(doc: &Json) -> Vec<String> {
        doc.as_object()
            .and_then(|m| m.get("actions"))
            .and_then(Json::as_array)
            .unwrap()
            .iter()
            .filter_map(|a| a.as_object().and_then(|o| o.get("name")).and_then(Json::as_str).map(str::to_owned))
            .collect()
    }

    #[test]
    fn p3_12_the_document_is_the_block_of_the_specification_member_for_member() {
        let doc = action_document("pupitre", FULL);
        assert_eq!(doc, block_of_3_12());
        let bytes = json::to_compact(&doc);
        assert!(bytes.len() < 8192, "the document has 8 KiB at most (3.12)");
    }

    #[test]
    fn p3_12_the_bytes_of_the_library_are_the_compact_form_of_the_document() {
        for (runner, store, max) in [
            (true, true, 100u64),
            (true, true, 1),
            (true, true, 9_007_199_254_740_991),
            (true, false, 100),
            (false, false, 100),
        ] {
            let facts =
                DocumentFacts { runner_enabled: runner, server_key_store: store, max_hosts: max, read_only: false };
            let bytes = action_document_bytes("pupitre", facts).unwrap();
            let expected = json::to_compact(&action_document("pupitre", facts));
            assert_eq!(String::from_utf8_lossy(&bytes), String::from_utf8_lossy(&expected));
        }
        // The builder of the library refuses a bad service id.
        assert!(action_document_bytes("", FULL).is_err());
        assert!(action_document_bytes("a\nb", FULL).is_err());
    }

    #[test]
    fn p3_3_the_published_actions_follow_the_configuration() {
        let all = ["file.read", "file.write", "run.check", "run.apply", "key.read", "key.write"];
        assert_eq!(names(&action_document("pupitre", FULL)), all);
        let no_store = DocumentFacts { server_key_store: false, ..FULL };
        assert_eq!(names(&action_document("pupitre", no_store)), &all[..4]);
        let off = DocumentFacts { runner_enabled: false, server_key_store: false, max_hosts: 100, read_only: false };
        let doc = action_document("pupitre", off);
        assert_eq!(names(&doc), &all[..2]);
        assert!(!doc.as_object().unwrap().contains_key("limits"), "P 5.2a");
        // `runner.server_key_store` has no effect without the runner (3.3).
        let store_only =
            DocumentFacts { runner_enabled: false, server_key_store: true, max_hosts: 100, read_only: false };
        assert_eq!(names(&action_document("pupitre", store_only)), &all[..2]);
    }

    #[test]
    fn p3_3_a_read_only_store_does_not_publish_file_write() {
        let all = ["file.read", "run.check", "run.apply", "key.read", "key.write"];
        let read_only = DocumentFacts { read_only: true, ..FULL };
        let doc = action_document("pupitre", read_only);
        assert_eq!(names(&doc), all);
        // The library builder accepts the document and serves the same bytes (3.12, 5 actions at most).
        let bytes = action_document_bytes("pupitre", read_only).unwrap();
        assert_eq!(String::from_utf8_lossy(&bytes), String::from_utf8_lossy(&json::to_compact(&doc)));
        assert!(!String::from_utf8_lossy(&bytes).contains("file.write"));
        assert!(bytes.len() < 8192);
        // Without the runner, `file.read` is the only action.
        let off = DocumentFacts { runner_enabled: false, server_key_store: false, read_only: true, ..FULL };
        assert_eq!(names(&action_document("pupitre", off)), ["file.read"]);
        assert!(action_document_bytes("pupitre", off).is_ok());
        // The other actions keep their rules.
        let no_store = DocumentFacts { server_key_store: false, read_only: true, ..FULL };
        assert_eq!(names(&action_document("pupitre", no_store)), &all[..3]);
        // `file.read` still lists the three types.
        assert!(String::from_utf8_lossy(&json::to_compact(&doc)).contains("\"name\":\"file.read\""));
    }

    #[test]
    fn p3_12_the_document_has_no_resources_and_no_approval() {
        let text = String::from_utf8(json::to_compact(&action_document("pupitre", FULL))).unwrap();
        assert!(!text.contains("\"resources\""));
        assert!(!text.contains("\"approval\""));
    }

    #[test]
    fn p3_15_the_most_questions_of_one_item() {
        // Four actions list the volume and the inventory. Two list the playbook.
        assert_eq!(most_questions_of_one_item(&published(true, true, false)), 8);
        assert_eq!(most_questions_of_one_item(&published(false, false, false)), 4);
        // With `storage.read_only = true`, `file.write` is not published: the number is smaller by one for an item
        // of the type `volume` or `inventory` (3.15).
        assert_eq!(most_questions_of_one_item(&published(true, true, true)), 6);
        assert_eq!(most_questions_of_one_item(&published(false, false, true)), 2);
    }
}
