// SPDX-License-Identifier: MIT OR Apache-2.0
//! The routes of the server (5.7) and the rule of each route (3.9, 3.10, 3.20).
//!
//! The table of 5.7 has one row for each route. A row has a method, a path, the query parameters
//! that the route names, the kind of body, the listener, the feature that turns the route off (3.3)
//! and the rule. The rule is either one use of an action on a node (`Rule::Use`), or one of the
//! rules of 3.20 for a route with no action.
//!
//! A route of the router with no rule gives `403 forbidden`, asks nothing and writes the log line
//! `access.no_rule` (3.20). A test fails when a route of the router has no rule.

use std::sync::OnceLock;

use http::Method;
use pupitre_core::action::Action;

/// The identity of a route. One variant for each row of 5.7.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RouteId {
    /// `GET /api/session` (5.8)
    Session,
    /// `GET /api/tree` (5.9)
    Tree,
    /// `POST /api/pair` (5.10)
    Pair,
    /// `GET /api/plan` (5.11)
    Plan,
    /// `GET /api/matrix` (5.12)
    Matrix,
    /// `GET /api/options` (5.13)
    Options,
    /// `GET /api/files` (5.14)
    FileGet,
    /// `PUT /api/files` (5.15)
    FilePut,
    /// `PATCH /api/files` (5.16)
    FilePatch,
    /// `POST /api/files` (5.17)
    FilesCreate,
    /// `GET /api/rules` (5.18)
    Rules,
    /// `GET /api/runs` (5.19)
    RunList,
    /// `GET /api/runs/{r}` (5.19)
    RunGet,
    /// `GET /api/runs/{r}/events` (5.20)
    RunEvents,
    /// `GET /api/runs/{r}/output` (5.20)
    RunOutput,
    /// `POST /api/runs` (5.21)
    RunStart,
    /// `POST /api/runs/{r}/signer` (5.22)
    RunSigner,
    /// `POST /api/runs/{r}/cancel` (5.23)
    RunCancel,
    /// `GET /api/seal-key` (5.24)
    SealKey,
    /// `GET /api/keys` (5.25)
    KeyList,
    /// `GET /api/keys/{name}` (5.25)
    KeyGet,
    /// `PUT /api/keys/{name}` (5.25)
    KeyPut,
    /// `DELETE /api/keys/{name}` (5.25)
    KeyDelete,
    /// `GET /.well-known/procurauth/actions` (3.12, 5.26)
    WellKnownActions,
    /// `GET /.well-known/procurauth/resources` (3.16, 5.26)
    WellKnownResources,
    /// `GET /`: the page shell (5.28)
    Page,
    /// `GET /static/{build}/{file}` (5.28)
    Static,
    /// `GET /livez` (5.27)
    Livez,
    /// `GET /readyz` (5.27)
    Readyz,
    /// `GET /metrics` (5.27)
    Metrics,
}

/// The listener of a route (5.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Listener {
    /// `server.listen`: below `server.base_path` (5.2).
    Main,
    /// `server.ops_listen`: no base path.
    Ops,
}

/// The node of a request, as the column Node of 5.7 gives it (3.10). The handler builds the node
/// from the volume and from the request, never from a value that the caller sends (3.8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeSpec {
    /// The service (3.9, `key.read` and `key.write`).
    Service,
    /// The volume.
    Volume,
    /// The volume and the inventory of the query or of the body: two questions (3.10).
    VolumeAndInventory,
    /// The inventory of the path, or the volume (3.10).
    VolumeOrInventory,
    /// The inventory of the query (3.10).
    Inventory,
    /// The inventory of the run (3.10).
    RunInventory,
    /// The pair of the request: the playbook under the inventory (3.10).
    Pair,
    /// The pair of the run (3.10).
    RunPair,
    /// The volume and the inventories, with the display filter (3.15).
    Display,
}

impl NodeSpec {
    /// The text of the column Node of 5.7.
    pub fn spec_text(self) -> &'static str {
        match self {
            NodeSpec::Service => "service",
            NodeSpec::Volume => "volume",
            NodeSpec::VolumeAndInventory => "volume and inventory",
            NodeSpec::VolumeOrInventory => "volume or inventory",
            NodeSpec::Inventory => "inventory",
            NodeSpec::RunInventory => "inventory of the run",
            NodeSpec::Pair => "pair",
            NodeSpec::RunPair => "pair of the run",
            NodeSpec::Display => "volume, inventories (display filter, 3.15)",
        }
    }
}

/// The rule of a route (3.9, 3.20).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    /// No token and no question (3.12, 3.20): the action document and the ops listener.
    NoToken,
    /// A token, then the question `access` on the service (3.20).
    Access,
    /// A token, then the question `access`, then the check of the channel of the run (3.20, 4.24).
    Channel,
    /// A token, then the display questions of 3.16.
    Options,
    /// A token, then one use of an action on a node (3.10).
    Use(Action, NodeSpec),
    /// A token, then `run.check` or `run.apply` as the mode of the request says, on the pair of the
    /// request (5.21).
    RunByRequestMode,
    /// A token, then `run.check` or `run.apply` as the mode of the run says, on the pair of the
    /// run (5.23).
    RunByRunMode,
}

/// The feature that turns a route off (3.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Feature {
    /// The route is always on.
    None,
    /// The route needs `runner.enabled = true`: it gives `404 not_found` without it (5.3).
    Runner,
    /// The route needs `runner.enabled = true` and `runner.server_key_store = true` (5.3).
    KeyStore,
}

/// The kind of body that a route reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyKind {
    /// No body. A body gives `400 bad_request`.
    None,
    /// A JSON body, within `server.max_request_bytes` (5.3).
    Json,
}

/// The query string of a route (5.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Query {
    /// The route names these parameters. Another parameter gives `400 bad_request`.
    Names(&'static [&'static str]),
    /// The route reads its own query string (the options route, 3.16).
    Own,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Seg {
    Lit(&'static str),
    Var(&'static str),
    /// The last variable `{file}` of a static path: it holds the rest of the path, with its `/`.
    Rest(&'static str),
}

/// One route of the router.
#[derive(Debug, Clone)]
pub struct RouteSpec {
    /// The identity.
    pub id: RouteId,
    /// The method. A `HEAD` request uses the route `GET` (5.3).
    pub method: Method,
    /// The pattern of the path, for example `/api/runs/{r}`.
    pub pattern: &'static str,
    /// `<method> <pattern>`: the label of the metrics and the first column of 5.7.
    pub label: String,
    /// The listener.
    pub listener: Listener,
    /// The query string.
    pub query: Query,
    /// The body that the route reads.
    pub body: BodyKind,
    /// The feature that turns the route off.
    pub feature: Feature,
    segs: Vec<Seg>,
}

/// The values of the variables of a pattern.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Params(Vec<(&'static str, String)>);

impl Params {
    /// The value of a variable.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.0.iter().find(|(n, _)| *n == name).map(|(_, v)| v.as_str())
    }
}

/// The result of a match.
#[derive(Debug)]
pub enum Matched {
    /// A route and its parameters.
    Route(&'static RouteSpec, Params),
    /// The path exists with other methods. The text is the value of `Allow` (5.3).
    MethodNotAllowed(String),
    /// No route has this path: `404 not_found` (5.2, 5.28).
    NotFound,
}

const NO_QUERY: Query = Query::Names(&[]);

fn parse_pattern(pattern: &'static str) -> Vec<Seg> {
    pattern
        .split('/')
        .filter(|s| !s.is_empty())
        .map(|s| match s.strip_prefix('{').and_then(|t| t.strip_suffix('}')) {
            Some("file") => Seg::Rest("file"),
            Some(name) => Seg::Var(name),
            None => Seg::Lit(s),
        })
        .collect()
}

fn build() -> Vec<RouteSpec> {
    let mut routes: Vec<RouteSpec> = Vec::new();
    let mut add =
        |id: RouteId, method: Method, pattern: &'static str, query: Query, body: BodyKind, feature: Feature| {
            let listener = match id {
                RouteId::Livez | RouteId::Readyz | RouteId::Metrics => Listener::Ops,
                _ => Listener::Main,
            };
            routes.push(RouteSpec {
                id,
                label: format!("{method} {pattern}"),
                method,
                pattern,
                listener,
                query,
                body,
                feature,
                segs: parse_pattern(pattern),
            });
        };
    use BodyKind::{Json, None as NoBody};
    use Feature::{KeyStore, None as Always, Runner};
    use RouteId::*;
    let names = Query::Names;
    add(Session, Method::GET, "/api/session", NO_QUERY, NoBody, Always);
    add(Tree, Method::GET, "/api/tree", NO_QUERY, NoBody, Always);
    add(Pair, Method::POST, "/api/pair", NO_QUERY, Json, Always);
    add(Plan, Method::GET, "/api/plan", names(&["inventory", "playbook", "host", "run"]), NoBody, Always);
    add(Matrix, Method::GET, "/api/matrix", names(&["inventory", "playbook", "hosts"]), NoBody, Always);
    add(Options, Method::GET, "/api/options", names(&["inventory", "playbook", "hosts"]), NoBody, Always);
    add(FileGet, Method::GET, "/api/files", names(&["path", "inventory", "playbook", "host"]), NoBody, Always);
    add(FilePut, Method::PUT, "/api/files", names(&["path"]), Json, Always);
    add(FilePatch, Method::PATCH, "/api/files", names(&["path"]), Json, Always);
    add(FilesCreate, Method::POST, "/api/files", NO_QUERY, Json, Always);
    add(Rules, Method::GET, "/api/rules", NO_QUERY, NoBody, Always);
    add(RunList, Method::GET, "/api/runs", names(&["inventory", "playbook", "limit", "after"]), NoBody, Runner);
    add(RunGet, Method::GET, "/api/runs/{r}", NO_QUERY, NoBody, Runner);
    add(RunEvents, Method::GET, "/api/runs/{r}/events", names(&["after", "limit"]), NoBody, Runner);
    add(RunOutput, Method::GET, "/api/runs/{r}/output", names(&["offset", "limit"]), NoBody, Runner);
    add(RunStart, Method::POST, "/api/runs", NO_QUERY, Json, Runner);
    add(RunSigner, Method::POST, "/api/runs/{r}/signer", NO_QUERY, Json, Runner);
    add(RunCancel, Method::POST, "/api/runs/{r}/cancel", NO_QUERY, NoBody, Runner);
    add(SealKey, Method::GET, "/api/seal-key", NO_QUERY, NoBody, Runner);
    add(KeyList, Method::GET, "/api/keys", NO_QUERY, NoBody, KeyStore);
    add(KeyGet, Method::GET, "/api/keys/{name}", NO_QUERY, NoBody, KeyStore);
    add(KeyPut, Method::PUT, "/api/keys/{name}", NO_QUERY, Json, KeyStore);
    add(KeyDelete, Method::DELETE, "/api/keys/{name}", NO_QUERY, NoBody, KeyStore);
    add(WellKnownActions, Method::GET, "/.well-known/procurauth/actions", NO_QUERY, NoBody, Always);
    // The options route reads its own query string (3.16): the table names no parameter.
    add(WellKnownResources, Method::GET, "/.well-known/procurauth/resources", Query::Own, NoBody, Always);
    // The page shell ignores its query string (5.3).
    add(Page, Method::GET, "/", Query::Own, NoBody, Always);
    add(Static, Method::GET, "/static/{build}/{file}", NO_QUERY, NoBody, Always);
    add(Livez, Method::GET, "/livez", NO_QUERY, NoBody, Always);
    add(Readyz, Method::GET, "/readyz", NO_QUERY, NoBody, Always);
    add(Metrics, Method::GET, "/metrics", NO_QUERY, NoBody, Always);
    routes
}

/// The routes of the router, in the order of 5.7.
pub fn all() -> &'static [RouteSpec] {
    static ROUTES: OnceLock<Vec<RouteSpec>> = OnceLock::new();
    ROUTES.get_or_init(build)
}

/// The rule of a route (3.9, 3.10, 3.20). A route with no rule gives `None`: the server then
/// answers `403 forbidden` and asks nothing (3.20).
pub fn rule_of(id: RouteId) -> Option<Rule> {
    use Action::{FileRead, FileWrite, KeyRead, KeyWrite};
    use NodeSpec::{Display, Service, Volume, VolumeAndInventory, VolumeOrInventory};
    Some(match id {
        RouteId::Session | RouteId::SealKey | RouteId::Page | RouteId::Static => Rule::Access,
        RouteId::RunSigner => Rule::Channel,
        RouteId::Tree => Rule::Use(FileRead, Display),
        RouteId::Pair | RouteId::Plan | RouteId::Matrix | RouteId::Options => Rule::Use(FileRead, VolumeAndInventory),
        RouteId::FileGet => Rule::Use(FileRead, VolumeOrInventory),
        RouteId::FilePut | RouteId::FilePatch | RouteId::FilesCreate => Rule::Use(FileWrite, VolumeOrInventory),
        RouteId::Rules => Rule::Use(FileRead, Volume),
        RouteId::RunList => Rule::Use(FileRead, NodeSpec::Inventory),
        RouteId::RunGet | RouteId::RunEvents | RouteId::RunOutput => Rule::Use(FileRead, NodeSpec::RunInventory),
        RouteId::RunStart => Rule::RunByRequestMode,
        RouteId::RunCancel => Rule::RunByRunMode,
        RouteId::KeyList | RouteId::KeyGet => Rule::Use(KeyRead, Service),
        RouteId::KeyPut | RouteId::KeyDelete => Rule::Use(KeyWrite, Service),
        RouteId::WellKnownActions | RouteId::Livez | RouteId::Readyz | RouteId::Metrics => Rule::NoToken,
        RouteId::WellKnownResources => Rule::Options,
    })
}

fn match_segments(segs: &[Seg], parts: &[&str]) -> Option<Params> {
    let mut params = Vec::new();
    let mut i = 0;
    for seg in segs {
        match seg {
            Seg::Lit(text) => {
                if parts.get(i) != Some(text) {
                    return None;
                }
                i += 1;
            }
            Seg::Var(name) => {
                params.push((*name, (*parts.get(i)?).to_string()));
                i += 1;
            }
            Seg::Rest(name) => {
                if i >= parts.len() {
                    return None;
                }
                params.push((*name, parts[i..].join("/")));
                return Some(Params(params));
            }
        }
    }
    (i == parts.len()).then_some(Params(params))
}

/// Remove the base path from a request path (5.2). The result has no leading `/`. A path outside
/// the base path gives `None`.
pub fn strip_base<'a>(base_path: &str, path: &'a str) -> Option<&'a str> {
    let rest = path.strip_prefix(base_path.trim_end_matches('/'))?;
    rest.strip_prefix('/')
}

/// Match a method and a path below the base path (5.2). The ops listener has no base path: give
/// the path with its leading `/` removed.
pub fn route(listener: Listener, method: &Method, rel: &str) -> Matched {
    let parts: Vec<&str> = if rel.is_empty() { Vec::new() } else { rel.split('/').collect() };
    if parts.iter().any(|p| p.is_empty()) {
        return Matched::NotFound;
    }
    let wanted = if *method == Method::HEAD { &Method::GET } else { method };
    let mut allowed: Vec<&Method> = Vec::new();
    for spec in all().iter().filter(|s| s.listener == listener) {
        let Some(params) = match_segments(&spec.segs, &parts) else { continue };
        if spec.method == *wanted {
            return Matched::Route(spec, params);
        }
        if !allowed.contains(&&spec.method) {
            allowed.push(&spec.method);
        }
    }
    if allowed.is_empty() {
        return Matched::NotFound;
    }
    let mut names: Vec<String> = allowed.iter().map(|m| m.as_str().to_string()).collect();
    if names.iter().any(|n| n == "GET") {
        names.push("HEAD".to_string());
    }
    names.sort();
    Matched::MethodNotAllowed(names.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(method: Method, path: &str) -> (RouteId, Params) {
        match route(Listener::Main, &method, path) {
            Matched::Route(spec, params) => (spec.id, params),
            other => panic!("{path}: {other:?}"),
        }
    }

    #[test]
    fn p5_2_the_base_path_is_removed() {
        assert_eq!(strip_base("/", "/api/session"), Some("api/session"));
        assert_eq!(strip_base("/", "/"), Some(""));
        assert_eq!(strip_base("/console/", "/console/api/session"), Some("api/session"));
        assert_eq!(strip_base("/console/", "/console/"), Some(""));
        assert_eq!(strip_base("/console/", "/api/session"), None);
        assert_eq!(strip_base("/console/", "/consolex/api"), None);
        assert_eq!(strip_base("/console/", "/console"), None);
    }

    #[test]
    fn p5_7_a_route_has_its_parameters() {
        let (id, p) = found(Method::GET, "api/runs/0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1a42/events");
        assert_eq!(id, RouteId::RunEvents);
        assert_eq!(p.get("r"), Some("0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1a42"));
        let (id, p) = found(Method::PUT, "api/keys/deploy-key");
        assert_eq!((id, p.get("name")), (RouteId::KeyPut, Some("deploy-key")));
        let (id, p) = found(Method::GET, "static/abcdef123456/js/main.js");
        assert_eq!(id, RouteId::Static);
        // The `{file}` of 5.7 holds the rest of the path.
        assert_eq!((p.get("build"), p.get("file")), (Some("abcdef123456"), Some("js/main.js")));
        assert_eq!(found(Method::GET, "").0, RouteId::Page);
        assert_eq!(found(Method::POST, "api/runs").0, RouteId::RunStart);
        assert_eq!(found(Method::GET, "api/runs").0, RouteId::RunList);
        assert_eq!(found(Method::PATCH, "api/files").0, RouteId::FilePatch);
    }

    #[test]
    fn p5_3_head_uses_the_get_route() {
        assert_eq!(found(Method::HEAD, "api/session").0, RouteId::Session);
        assert!(matches!(route(Listener::Main, &Method::HEAD, "api/runs/x/cancel"), Matched::MethodNotAllowed(_)));
    }

    #[test]
    fn p5_3_another_method_gives_the_allow_list() {
        let Matched::MethodNotAllowed(allow) = route(Listener::Main, &Method::DELETE, "api/files") else { panic!() };
        assert_eq!(allow, "GET, HEAD, PATCH, POST, PUT");
        let Matched::MethodNotAllowed(allow) = route(Listener::Main, &Method::OPTIONS, "api/session") else { panic!() };
        assert_eq!(allow, "GET, HEAD");
        let Matched::MethodNotAllowed(allow) = route(Listener::Main, &Method::PATCH, "api/keys/k") else { panic!() };
        assert_eq!(allow, "DELETE, GET, HEAD, PUT");
    }

    #[test]
    fn p5_28_an_unknown_path_gives_not_found() {
        for path in ["api/nothing", ".well-known/other", "some/page", "runs", "api//session", "api/session/"] {
            assert!(matches!(route(Listener::Main, &Method::GET, path), Matched::NotFound), "{path}");
        }
    }

    #[test]
    fn p5_1_the_ops_routes_are_on_the_ops_listener_only() {
        assert!(matches!(route(Listener::Ops, &Method::GET, "livez"), Matched::Route(..)));
        assert!(matches!(route(Listener::Main, &Method::GET, "livez"), Matched::NotFound));
        assert!(matches!(route(Listener::Ops, &Method::GET, "api/session"), Matched::NotFound));
    }

    #[test]
    fn p3_20_each_route_of_the_router_has_a_rule() {
        for spec in all() {
            assert!(rule_of(spec.id).is_some(), "{} has no rule", spec.label);
        }
    }

    #[test]
    fn p5_7_no_two_routes_have_one_label() {
        let mut seen = std::collections::BTreeSet::new();
        for spec in all() {
            assert!(seen.insert(spec.label.clone()), "{}", spec.label);
        }
    }

    #[test]
    fn p3_3_the_routes_of_5_19_to_5_25_need_the_runner() {
        for spec in all() {
            let runner_route = spec.pattern.starts_with("/api/runs")
                || spec.pattern == "/api/seal-key"
                || spec.pattern.starts_with("/api/keys");
            assert_eq!(spec.feature != Feature::None, runner_route, "{}", spec.label);
            assert_eq!(spec.feature == Feature::KeyStore, spec.pattern.starts_with("/api/keys"), "{}", spec.label);
        }
    }
}
