// SPDX-License-Identifier: MIT OR Apache-2.0
//! The tree (5.9): the volume, the inventories and the playbooks, with the display filter of
//! 3.15. The Volume view (12.17) reads it and no other route.

use http::StatusCode;
use pupitre_core::action::Action;
use pupitre_core::folder::model::{InventoryName, RelPath};
use pupitre_core::json::Json;

use super::{HandlerResult, Request};
use crate::access::{Access, MatchMode, Node};
use crate::server::ctx::refusal_error_for;
use crate::server::error::ApiError;
use crate::server::response::json_response;
use crate::server::state::{ModeSettings, State};

fn int(n: usize) -> Json {
    Json::Int(i64::try_from(n).unwrap_or(i64::MAX))
}

/// True when the subject sees the path. A path below `<inventories_dir>/<name>/`, with a `<name>` that follows
/// the rule of an inventory name (2.1), is of the node of that inventory (3.10). The subject sees it only when
/// `name` is an inventory in `seen`: the list holds what the subject sees, so a folder that is no inventory of
/// the model is not seen. Each other path is of the volume node, and the caller has checked that node.
fn path_is_seen(path: &str, inventories_dir: &RelPath, seen: &[String]) -> bool {
    let prefix = format!("{}/", inventories_dir.as_str());
    let Some((name, _)) = path.strip_prefix(&prefix).and_then(|rest| rest.split_once('/')) else {
        return true;
    };
    match InventoryName::parse(name) {
        Ok(_) => seen.iter().any(|s| s == name),
        Err(_) => true,
    }
}

/// GET /api/tree: the tree of 5.9.
pub async fn get(state: &State, request: Request) -> HandlerResult {
    let snapshot = state.volume.current();
    let model = &snapshot.model;
    let volume = state.volume_id.clone();
    let budget = match &state.settings.mode {
        ModeSettings::Open => u32::MAX,
        ModeSettings::Authzen { options_max_questions, .. } => *options_max_questions,
    };
    // The questions of 3.15, in this order: the volume with `subtree`, the volume with `node`, then
    // each inventory with `subtree`.
    let mut items = vec![
        (Node::Volume(volume.clone()), vec![Action::FileRead], MatchMode::Subtree),
        (Node::Volume(volume.clone()), vec![Action::FileRead], MatchMode::Node),
    ];
    for inv in &model.inventories {
        items.push((
            Node::Inventory { volume: volume.clone(), inventory: inv.name.as_str().to_string() },
            vec![Action::FileRead],
            MatchMode::Subtree,
        ));
    }
    let visibility = state
        .access
        .visible(&request.subject, &items, budget)
        .await
        .map_err(|r| refusal_error_for(&r, Action::FileRead.name()))?;
    let seen = |i: usize| visibility.visible.contains(&i);
    // A subject who sees nothing below the volume has no right on the tree.
    if !seen(0) {
        return Err(ApiError::forbidden(Action::FileRead.name()));
    }
    let volume_data = seen(1);
    let mut seen_inventories: Vec<String> = Vec::new();
    let mut inventories = Vec::new();
    for (i, inv) in model.inventories.iter().enumerate() {
        if seen(2 + i) {
            seen_inventories.push(inv.name.as_str().to_string());
            inventories.push(Json::object([
                ("name", Json::str(inv.name.as_str())),
                ("hosts_file", inv.hosts_file.as_ref().map_or(Json::Null, |p| Json::str(p.as_str()))),
            ]));
        }
    }
    let settings = &state.settings;
    let mut volume_pairs: Vec<(&str, Json)> = vec![("id", Json::str(volume))];
    let mut playbooks: Vec<Json> = Vec::new();
    if volume_data {
        let dir = &state.volume.layout().inventories_dir;
        volume_pairs.push(("profile", Json::str(settings.profile.name())));
        if let Some(path) = &settings.volume.path {
            volume_pairs.push(("path", Json::str(path.clone())));
        }
        if let Some(secs) = settings.volume.rescan_interval_s {
            volume_pairs.push(("rescan_interval_s", Json::Int(i64::try_from(secs).unwrap_or(i64::MAX))));
        }
        if let Some(keep) = settings.volume.history_keep {
            volume_pairs.push(("history_keep", Json::Int(i64::from(keep))));
        }
        volume_pairs.push(("inventories_dir", Json::str(settings.volume.inventories_dir.clone())));
        volume_pairs.push(("playbooks_dir", Json::str(settings.volume.playbooks_dir.clone())));
        volume_pairs.push(("revision", Json::Int(i64::try_from(snapshot.revision).unwrap_or(i64::MAX))));
        let files = snapshot.files.iter().filter(|f| path_is_seen(f.path.as_str(), dir, &seen_inventories)).count();
        let refused: Vec<&pupitre_core::folder::model::RefusedFile> =
            model.refused.iter().filter(|r| path_is_seen(&r.path, dir, &seen_inventories)).collect();
        volume_pairs.push((
            "counts",
            Json::object([
                ("playbooks", int(model.playbooks.len())),
                ("inventories", int(inventories.len())),
                ("roles", int(model.roles.len())),
                ("files", int(files)),
                ("refused", int(refused.len())),
            ]),
        ));
        let listed = refused.iter().map(|r| {
            let mut rules: Vec<&str> = r.problems.iter().map(|p| p.rule.as_str()).collect();
            rules.sort_unstable();
            rules.dedup();
            Json::object([
                ("path", Json::str(r.path.clone())),
                ("rules", Json::Arr(rules.into_iter().map(Json::str).collect())),
            ])
        });
        volume_pairs.push(("refused_files", Json::Arr(listed.collect())));
        playbooks = model.playbooks.iter().map(|p| Json::object([("path", Json::str(p.path.as_str()))])).collect();
    }
    let body = Json::object([
        ("volume", Json::object(volume_pairs)),
        ("inventories", Json::Arr(inventories)),
        ("playbooks", Json::Arr(playbooks)),
    ]);
    Ok(json_response(StatusCode::OK, &body))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir() -> RelPath {
        RelPath::parse("inventories", 16).expect("a path")
    }

    /// 3.15, 3.10: the list holds what the subject sees. A folder that is not in the list is not seen, so a folder
    /// that is no inventory of the model is not shown. A path of the volume node is seen.
    #[test]
    fn path_is_seen_keeps_only_the_inventories_that_the_subject_sees() {
        let seen = vec!["production".to_string()];
        assert!(path_is_seen("inventories/production/group_vars/a.yml", &dir(), &seen));
        assert!(!path_is_seen("inventories/staging/group_vars/a.yml", &dir(), &seen));
        assert!(!path_is_seen("inventories/ghost/group_vars/a.yml", &dir(), &seen));
        assert!(!path_is_seen("inventories/ghost/group_vars/a.yml", &dir(), &[]));
        // A file in the inventories folder, a name that breaks the rule of 2.1, and a path elsewhere.
        assert!(path_is_seen("inventories/bad.yml", &dir(), &seen));
        assert!(path_is_seen("inventories/_notes/a.yml", &dir(), &seen));
        assert!(path_is_seen("playbooks/site.yml", &dir(), &seen));
    }
}
