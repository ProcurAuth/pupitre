// SPDX-License-Identifier: MIT OR Apache-2.0
//! The options route (3.16, P 5.6 to P 5.8) as a function.
//!
//! `options_route` reads the query string, walks the children that the tree gives, asks the
//! display questions of 3.15 and builds the answer. The handler implements `OptionsTree` over the
//! volume and maps `OptionsError` to `400 invalid_options_request` or `503 pdp_unavailable`.
//!
//! The cursor is the base64url text, with no padding, of its body and of a tag of 32 bytes. The
//! body is `<type>` U+000A `<parent>` U+000A `<last shown id>` U+000A `<count of skipped children>`.
//! The skipped children are the children that the walk examined after the last shown id and did
//! not show. The tag is the HMAC-SHA256 with the cursor key (2.27) over four parts, as 5.6 tells:
//! the list `options`, the subject, the empty filter and the body. Each part is its length as 4
//! bytes big-endian, then its bytes. So only the server makes a cursor, and a cursor of one
//! subject is not a cursor of another one. The cursor never holds the id of a child that the
//! subject cannot see.

use procurauth_core::names::decode_id;
use pupitre_core::action::{Action, NodeType};
use pupitre_core::folder::model::{InventoryName, VolumeId};
use pupitre_core::json::Json;
use pupitre_store::mac::DerivedKey;

use super::keys::{base64url, base64url_decode};
use super::{Access, MatchMode, Node, Subject, published};

/// The longest search text, in bytes (3.16).
pub const MAX_Q_BYTES: usize = 256;
/// The longest cursor, in bytes (3.16).
pub const MAX_CURSOR_BYTES: usize = 2048;
/// The most digits in the count of a cursor.
const MAX_COUNT_DIGITS: usize = 9;
/// The length of the tag of a cursor, in bytes.
const TAG_BYTES: usize = 32;
/// The name of the list in the tag of a cursor (5.6, 3.16).
const LIST_NAME: &[u8] = b"options";

/// The configuration values that the options route reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OptionsSettings {
    /// `runner.enabled`: the run actions are published (3.3).
    pub runner_enabled: bool,
    /// `runner.server_key_store`: the key actions are published (3.3).
    pub server_key_store: bool,
    /// `storage.read_only`: the action `file.write` is not published (3.3).
    pub read_only: bool,
    /// `access.options_max_questions` (3.15).
    pub max_questions: u32,
    /// `access.options_page_items` (3.16).
    pub page_items: u32,
}

/// The tree that the options route lists (3.7): the one volume, its inventories and its playbooks.
pub trait OptionsTree {
    /// The id of the volume.
    fn volume(&self) -> String;
    /// The names of the inventories. The order is free: the route sorts them.
    fn inventories(&self) -> Vec<String>;
    /// The paths of the playbooks of the volume. The order is free: the route sorts them.
    fn playbooks(&self) -> Vec<String>;
}

/// Why the route gives no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OptionsError {
    /// The query is not valid: `400 invalid_options_request`. The text says which rule it breaks.
    InvalidRequest(String),
    /// The PDP gave no valid answer: `503 pdp_unavailable`. The route never gives an empty list
    /// for a failure (3.16).
    PdpUnavailable,
}

impl std::fmt::Display for OptionsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OptionsError::InvalidRequest(text) => f.write_str(text),
            OptionsError::PdpUnavailable => f.write_str("pdp_unavailable"),
        }
    }
}

impl std::error::Error for OptionsError {}

fn bad(text: impl Into<String>) -> OptionsError {
    OptionsError::InvalidRequest(text.into())
}

/// The query of a request, after the checks of P 5.7 and 3.16.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptionsQuery {
    /// The node whose children the route lists, or `None` for the service.
    pub parent: Option<Node>,
    /// The type of the children.
    pub child_type: NodeType,
    /// The search text.
    pub q: Option<String>,
    /// The most items of the page.
    pub limit: u32,
    /// The id after which the page starts, and the count of the examined children to skip.
    pub after: Option<(String, u64)>,
}

/// The type of the children of a node: the type below it in the tree (3.16). A playbook has none.
fn child_type_of(parent: Option<&Node>) -> Option<NodeType> {
    match parent {
        None => Some(NodeType::Volume),
        Some(Node::Volume(_)) => Some(NodeType::Inventory),
        Some(Node::Inventory { .. }) => Some(NodeType::Playbook),
        Some(Node::Playbook { .. } | Node::Service) => None,
    }
}

fn type_of_name(name: &str) -> Option<NodeType> {
    match name {
        "volume" => Some(NodeType::Volume),
        "inventory" => Some(NodeType::Inventory),
        "playbook" => Some(NodeType::Playbook),
        _ => None,
    }
}

/// The id of a playbook is a path of 1 to 256 bytes with no control character (P 4.1).
fn valid_path_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 256 && !id.chars().any(char::is_control)
}

fn valid_id(child_type: NodeType, id: &str) -> bool {
    match child_type {
        NodeType::Volume => VolumeId::parse(id).is_ok(),
        NodeType::Inventory => InventoryName::parse(id).is_ok(),
        NodeType::Playbook => valid_path_id(id),
        NodeType::Service => false,
    }
}

/// The child node of a parent, or `None` when the id breaks the rule of its type.
fn child_node(parent: Option<&Node>, child_type: NodeType, id: &str) -> Option<Node> {
    if !valid_id(child_type, id) {
        return None;
    }
    match (parent, child_type) {
        (None, NodeType::Volume) => Some(Node::Volume(id.to_owned())),
        (Some(Node::Volume(v)), NodeType::Inventory) => {
            Some(Node::Inventory { volume: v.clone(), inventory: id.to_owned() })
        }
        (Some(Node::Inventory { volume, inventory }), NodeType::Playbook) => {
            Some(Node::Playbook { volume: volume.clone(), inventory: inventory.clone(), playbook: id.to_owned() })
        }
        _ => None,
    }
}

/// The input of the tag of a cursor: the four parts of 5.6, each with its length (4 bytes, big-endian).
fn tag_input(subject: &Subject, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for part in [LIST_NAME, subject.as_str().as_bytes(), b"", body] {
        // A part is far below 4 GiB: the cursor has 2,048 bytes at most and a subject 256 bytes.
        let length = u32::try_from(part.len()).unwrap_or(u32::MAX);
        out.extend_from_slice(&length.to_be_bytes());
        out.extend_from_slice(part);
    }
    out
}

/// The cursor of 3.16 for a subject.
pub fn make_cursor(
    key: &DerivedKey,
    subject: &Subject,
    child_type: NodeType,
    parent_text: &str,
    last_shown: Option<&str>,
    skipped_after: u64,
) -> String {
    let body = format!("{}\n{parent_text}\n{}\n{skipped_after}", child_type.name(), last_shown.unwrap_or(""));
    seal_cursor(key, subject, &body)
}

/// The text of a cursor with a body for a subject: the base64url text of the body and its tag.
pub fn seal_cursor(key: &DerivedKey, subject: &Subject, body: &str) -> String {
    let tag = key.sign(&tag_input(subject, body.as_bytes()));
    let mut sealed = body.as_bytes().to_vec();
    sealed.extend_from_slice(&tag);
    base64url(&sealed)
}

/// Read the cursor. It must be a cursor that this route made for the same subject, type and
/// parent. The tag is checked before the body is read.
fn read_cursor(
    text: &str,
    key: &DerivedKey,
    subject: &Subject,
    child_type: NodeType,
    parent_text: &str,
) -> Result<(String, u64), OptionsError> {
    let own = || -> Option<(String, u64)> {
        let sealed = base64url_decode(text)?;
        let split = sealed.len().checked_sub(TAG_BYTES)?;
        let (body, tag) = sealed.split_at(split);
        if !key.verify(&tag_input(subject, body), tag) {
            return None;
        }
        let decoded = std::str::from_utf8(body).ok()?;
        let mut parts = decoded.splitn(4, '\n');
        let (t, p, id, count) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
        let canonical = !count.is_empty()
            && count.len() <= MAX_COUNT_DIGITS
            && count.bytes().all(|b| b.is_ascii_digit())
            && (count == "0" || !count.starts_with('0'));
        if t != child_type.name() || p != parent_text || !canonical {
            return None;
        }
        if !id.is_empty() && !valid_id(child_type, id) {
            return None;
        }
        Some((id.to_owned(), count.parse().ok()?))
    };
    own().ok_or_else(|| bad("the parameter `after` is not a cursor of this route for this type and this parent"))
}

/// Decode the value of a parameter one time (P 5.7). A `+` stays a `+`, so it is not valid.
fn decode(name: &str, value: &str) -> Result<String, OptionsError> {
    decode_id(value).map_err(|e| bad(format!("the parameter `{name}` has a percent-encoding that is not valid: {e}")))
}

/// The parent node of a `parent` value: the path form of 3.8, with each id decoded one more
/// time (P 5.7). A parent has the type `volume` or `inventory`: a playbook has no child.
fn read_parent(text: &str) -> Result<Node, OptionsError> {
    let not_a_path = || bad("the parameter `parent` is not a node path");
    let mut ids: Vec<(&str, String)> = Vec::new();
    for segment in text.split('/') {
        let (kind, id) = segment.split_once(':').ok_or_else(not_a_path)?;
        ids.push((kind, decode("parent", id)?));
    }
    match ids.as_slice() {
        [("volume", v)] if valid_id(NodeType::Volume, v) => Ok(Node::Volume(v.clone())),
        [("volume", v), ("inventory", i)] if valid_id(NodeType::Volume, v) && valid_id(NodeType::Inventory, i) => {
            Ok(Node::Inventory { volume: v.clone(), inventory: i.clone() })
        }
        _ => Err(not_a_path()),
    }
}

/// Read and check the raw query string of the route, without the `?` (P 5.7, 3.16). The cursor key
/// and the subject check the cursor.
pub fn parse_query(
    raw: &str,
    page_items: u32,
    key: &DerivedKey,
    subject: &Subject,
) -> Result<OptionsQuery, OptionsError> {
    const NAMES: [&str; 5] = ["parent", "type", "q", "limit", "after"];
    let mut values: [Option<&str>; 5] = [None; 5];
    for pair in raw.split('&').filter(|p| !p.is_empty()) {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        // An unknown parameter has no effect (P 5.7).
        if let Some(index) = NAMES.iter().position(|n| *n == name) {
            if values[index].is_some() {
                return Err(bad(format!("the parameter `{name}` occurs more than one time")));
            }
            values[index] = Some(value);
        }
    }
    let one = |index: usize| values[index].map(|v| decode(NAMES[index], v)).transpose();
    let parent_text = one(0)?;
    let type_text = one(1)?.ok_or_else(|| bad("the parameter `type` is absent"))?;
    let q = one(2)?;
    let after_text = one(4)?;
    let parent = parent_text.as_deref().map(read_parent).transpose()?;
    let child_type = type_of_name(&type_text).ok_or_else(|| bad("the parameter `type` is not a type of the tree"))?;
    if child_type_of(parent.as_ref()) != Some(child_type) {
        return Err(bad("the parameter `type` is not the type of the children of `parent`"));
    }
    if q.as_ref().is_some_and(|q| q.len() > MAX_Q_BYTES) {
        return Err(bad(format!("the parameter `q` has more than {MAX_Q_BYTES} bytes")));
    }
    let limit = match values[3] {
        None => page_items,
        Some(text) => {
            let digits = !text.is_empty() && text.len() <= MAX_COUNT_DIGITS && text.bytes().all(|b| b.is_ascii_digit());
            match text.parse::<u32>() {
                Ok(n) if digits && (1..=page_items).contains(&n) => n,
                _ => {
                    return Err(bad(format!("the parameter `limit` is not a whole number from 1 to {page_items}")));
                }
            }
        }
    };
    let parent_path = parent.as_ref().map(Node::path).unwrap_or_default();
    let after = match after_text {
        None => None,
        Some(text) => {
            if text.len() > MAX_CURSOR_BYTES {
                return Err(bad(format!("the parameter `after` has more than {MAX_CURSOR_BYTES} bytes")));
            }
            Some(read_cursor(&text, key, subject, child_type, &parent_path)?)
        }
    };
    Ok(OptionsQuery { parent, child_type, q, limit, after })
}

fn fold(text: &str) -> String {
    text.to_ascii_lowercase()
}

/// The children of a parent with their ids, as the tree holds them (3.16). A parent that does
/// not exist has no child.
fn children_of(tree: &impl OptionsTree, parent: Option<&Node>, child_type: NodeType) -> Vec<String> {
    match (parent, child_type) {
        (None, NodeType::Volume) => vec![tree.volume()],
        (Some(Node::Volume(v)), NodeType::Inventory) if *v == tree.volume() => tree.inventories(),
        (Some(Node::Inventory { volume, inventory }), NodeType::Playbook)
            if *volume == tree.volume() && tree.inventories().contains(inventory) =>
        {
            tree.playbooks()
        }
        _ => Vec::new(),
    }
}

/// Build the answer of the route (3.16): `{"items": [...], "next": null or text}`.
///
/// `cursor_key` makes and checks the cursors (2.27). The route never changes a value of the query to
/// make it fit.
pub async fn options_route<A: Access>(
    access: &A,
    subject: &Subject,
    raw_query: &str,
    tree: &impl OptionsTree,
    settings: &OptionsSettings,
    cursor_key: &DerivedKey,
) -> Result<Json, OptionsError> {
    let OptionsSettings { runner_enabled, server_key_store, read_only, max_questions, page_items } = *settings;
    let query = parse_query(raw_query, page_items, cursor_key, subject)?;
    let parent_path = query.parent.as_ref().map(Node::path).unwrap_or_default();
    let (after_id, after_skip) = match &query.after {
        Some((id, count)) => ((!id.is_empty()).then_some(id.as_str()), *count),
        None => (None, 0),
    };
    // The children in the byte order of the id, with the cursor and the skip. The search does
    // not filter here: it runs on the visible children, so the questions to the PDP never
    // depend on the names that the subject cannot see (3.16).
    let mut children = children_of(tree, query.parent.as_ref(), query.child_type);
    children.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
    children.dedup();
    let needle = query.q.as_deref().map(fold);
    // The label of a child is its id (3.16).
    let found = |id: &str| needle.as_deref().is_none_or(|n| fold(id).contains(n));
    let candidates: Vec<(Node, String)> = children
        .into_iter()
        .filter(|id| after_id.is_none_or(|a| id.as_bytes() > a.as_bytes()))
        .filter_map(|id| child_node(query.parent.as_ref(), query.child_type, &id).map(|n| (n, id)))
        .skip(usize::try_from(after_skip).unwrap_or(usize::MAX))
        .collect();
    // Only the actions that this server publishes (3.3), in the order of 3.9.
    let served = published(runner_enabled, server_key_store, read_only);
    let listing =
        |ty: NodeType| -> Vec<Action> { served.iter().copied().filter(|a| a.resource_types().contains(&ty)).collect() };
    let actions = listing(query.child_type);
    let limit = query.limit as usize;
    let mut remaining = max_questions;
    // Before the walk, the display question on the parent, with the match `subtree`, inside the
    // budget (3.16, last rule). A `false` answer gives the answer of a parent that does not exist:
    // no item and no `next`. The route asks it for an unknown parent too, so the two cases cost the
    // same questions and a PDP failure shows for both.
    if let Some(parent) = &query.parent {
        let item = [(parent.clone(), listing(parent.node_type()), MatchMode::Subtree)];
        let (visibility, asked) =
            access.visible_counted(subject, &item, remaining).await.map_err(|_| OptionsError::PdpUnavailable)?;
        // A parent that the budget did not reach has no answer: the route fails closed.
        if visibility.stopped_at.is_some() {
            return Err(OptionsError::PdpUnavailable);
        }
        if !visibility.visible.contains(&0) {
            return Ok(Json::object([("items", Json::Arr(Vec::new())), ("next", Json::Null)]));
        }
        remaining = remaining.saturating_sub(asked);
    }
    let mut shown: Vec<usize> = Vec::new();
    let mut index = 0usize;
    while shown.len() < limit && index < candidates.len() && remaining > 0 {
        // A window never holds more items than the page still needs.
        let take = (limit - shown.len()).min(candidates.len() - index);
        let window: Vec<(Node, Vec<Action>, MatchMode)> = candidates[index..index + take]
            .iter()
            .map(|(n, _)| (n.clone(), actions.clone(), MatchMode::Subtree))
            .collect();
        let (visibility, asked) =
            access.visible_counted(subject, &window, remaining).await.map_err(|_| OptionsError::PdpUnavailable)?;
        remaining = remaining.saturating_sub(asked);
        let processed = visibility.stopped_at.unwrap_or(take);
        shown.extend(
            visibility
                .visible
                .iter()
                .filter(|i| **i < processed)
                .map(|i| index + i)
                .filter(|&i| found(&candidates[i].1)),
        );
        index += processed;
        if visibility.stopped_at.is_some() {
            break;
        }
    }
    // A walk that could not end one item has no progress: a cursor would repeat the request.
    // `AuthzenAccess::new` refuses a budget that is too small, so this is a fault of the caller.
    if index == 0 && !candidates.is_empty() {
        return Err(OptionsError::PdpUnavailable);
    }
    let has_children = !matches!(query.child_type, NodeType::Playbook);
    let items: Vec<Json> = shown
        .iter()
        .map(|&i| {
            let id = candidates[i].1.as_str();
            Json::object([("has_children", Json::Bool(has_children)), ("id", Json::str(id)), ("label", Json::str(id))])
        })
        .collect();
    // The cursor: the last shown id and the count of the children that the walk examined and did
    // not show after it (hidden, or visible and not in the search). With no shown item, the place
    // of the request moves by what the walk examined. At the end of the children there is no cursor.
    let next = if index >= candidates.len() {
        Json::Null
    } else if let Some(&last) = shown.last() {
        let skipped = (index - (last + 1)) as u64;
        Json::str(make_cursor(
            cursor_key,
            subject,
            query.child_type,
            &parent_path,
            Some(candidates[last].1.as_str()),
            skipped,
        ))
    } else {
        Json::str(make_cursor(cursor_key, subject, query.child_type, &parent_path, after_id, after_skip + index as u64))
    };
    Ok(Json::object([("items", Json::Arr(items)), ("next", next)]))
}
