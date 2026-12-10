// SPDX-License-Identifier: MIT OR Apache-2.0
//! The access layer (section 3): the trait `Access`, the enum `AnyAccess`, the mode `open`, the
//! nodes of the resource tree (3.7, 3.8) and the action document of 3.12.
//!
//! The mode `open` is here. The mode `authzen` is in `authzen.rs`, with the link to the PDP in
//! `tls.rs`, the public keys in `keys.rs` and the events in `events.rs`. The node of a request
//! (3.10) is in `nodes.rs`. The options route (3.16) is in `options.rs`. The server calls only
//! this interface (3.23).

mod authzen;
mod document;
mod events;
mod keys;
pub mod nodes;
pub mod options;
mod tls;

use std::fmt;
use std::future::Future;

use pupitre_core::action::Action;

pub use authzen::{AuthzenAccess, IDLE_CLOSE_AFTER, MAX_RESPONSE_BYTES, MAX_TOKEN_BYTES};
pub use document::{
    DocumentFacts, action_document, action_document_bytes, library_document, most_questions_of_one_item, published,
};
pub use events::{AccessCounters, AccessEvent, MAX_EVENTS};
pub use keys::{check_public_keys, parse_public_keys};
pub use tls::PdpLink;

/// The name of the question of a route with no action (3.20).
pub const ACCESS_ACTION: &str = "access";

/// The subject of a request: the `sub` of the identity token (3.4), or `-` in the mode `open`
/// (3.2). Pupitre keeps no subject in a run record or a file version (3.1).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Subject(String);

impl Subject {
    /// The subject of the mode `open` (3.2).
    pub const ANONYMOUS: &'static str = "-";

    /// Check a subject (3.6, P 4.1): 1 to 256 bytes of UTF-8 with no control character.
    pub fn parse(text: &str) -> Result<Subject, String> {
        if text.is_empty() || text.len() > 256 || text.chars().any(char::is_control) {
            return Err(format!("a subject has 1 to 256 bytes with no control character, found {} bytes", text.len()));
        }
        Ok(Subject(text.to_owned()))
    }

    /// The subject `-`.
    pub fn anonymous() -> Subject {
        Subject(Self::ANONYMOUS.to_owned())
    }

    /// The subject as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A node of the resource tree (3.7). The server builds it from the volume, never from a value
/// of the request (3.8).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Node {
    /// The service.
    Service,
    /// `volume:<v>`
    Volume(String),
    /// `volume:<v>/inventory:<i>`
    Inventory {
        /// The id of the volume.
        volume: String,
        /// The name of the inventory.
        inventory: String,
    },
    /// `volume:<v>/inventory:<i>/playbook:<p>`: a pair (1.6).
    Playbook {
        /// The id of the volume.
        volume: String,
        /// The name of the inventory.
        inventory: String,
        /// The path of the playbook.
        playbook: String,
    },
}

impl Node {
    /// The type of the node.
    pub fn node_type(&self) -> pupitre_core::action::NodeType {
        use pupitre_core::action::NodeType;
        match self {
            Node::Service => NodeType::Service,
            Node::Volume(_) => NodeType::Volume,
            Node::Inventory { .. } => NodeType::Inventory,
            Node::Playbook { .. } => NodeType::Playbook,
        }
    }

    /// The pairs `(type, id)` from the volume to the node, without the service (3.8).
    pub fn segments(&self) -> Vec<(&'static str, &str)> {
        match self {
            Node::Service => Vec::new(),
            Node::Volume(v) => vec![("volume", v)],
            Node::Inventory { volume, inventory } => vec![("volume", volume), ("inventory", inventory)],
            Node::Playbook { volume, inventory, playbook } => {
                vec![("volume", volume), ("inventory", inventory), ("playbook", playbook)]
            }
        }
    }

    /// The chain of the ancestors, from the service to the parent of the node (3.8). The service
    /// has no ancestor.
    pub fn ancestors(&self) -> Vec<Node> {
        match self {
            Node::Service => Vec::new(),
            Node::Volume(_) => vec![Node::Service],
            Node::Inventory { volume, .. } => vec![Node::Service, Node::Volume(volume.clone())],
            Node::Playbook { volume, inventory, .. } => vec![
                Node::Service,
                Node::Volume(volume.clone()),
                Node::Inventory { volume: volume.clone(), inventory: inventory.clone() },
            ],
        }
    }

    /// The node path of 3.8, without the service: `volume:main/inventory:production/playbook:a%2Fb.yml`.
    /// The last segment has each byte that is not an ASCII letter, a digit, `.`, `_` or `-` as `%XX`
    /// with upper-case hexadecimal digits. The service has the empty path.
    pub fn path(&self) -> String {
        let segments = self.segments();
        let mut parts: Vec<String> = Vec::with_capacity(segments.len());
        for (i, (kind, id)) in segments.iter().enumerate() {
            if i + 1 == segments.len() {
                parts.push(format!("{kind}:{}", escape_last(id)));
            } else {
                parts.push(format!("{kind}:{id}"));
            }
        }
        parts.join("/")
    }
}

/// Write the bytes of the last segment of a node path as `%XX` where 3.8 asks for it.
fn escape_last(id: &str) -> String {
    let mut out = String::with_capacity(id.len());
    for b in id.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The match of a question (P 4.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchMode {
    /// `node`: a decision about the node. The default.
    Node,
    /// `subtree`: for the display only (3.15). It never lets an operation run.
    Subtree,
}

/// One question: an action on a node with its chain (3.8, 3.10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    /// The action.
    pub action: Action,
    /// The node. The server builds it from the catalog (P 4.5).
    pub node: Node,
    /// The match.
    pub match_mode: MatchMode,
}

/// The question of a route with no action (3.20): `access` on the service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccessQuestion;

/// Whether a kept answer can serve a question (3.17).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CachePolicy {
    /// A read route: a kept answer can serve, and the answer can be kept.
    MayUseKept,
    /// A write route, a run route or the question of 3.14: no kept answer, and none is kept.
    Fresh,
}

/// The result of a `true` answer: the ceilings that apply (3.11).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Granted {
    /// The value of `context.limits.max_hosts`, when the answer has it.
    pub max_hosts: Option<u64>,
}

/// The process rule of 3.22 (step 9 of 3.13): true when a run request gives `403 apply_disabled`.
/// It applies only in the mode `open`, and only when `runner.allow_apply_in_open_mode = false`. The
/// requests that it refuses are an Apply, and a Check that holds hosts (4.5). A plain Check still
/// runs. The mode `authzen` has no such rule: the PDP decides.
pub fn apply_disabled(is_open: bool, is_apply: bool, check_holds_hosts: bool, allow_apply_in_open_mode: bool) -> bool {
    is_open && !allow_apply_in_open_mode && (is_apply || check_holds_hosts)
}

impl AnyAccess {
    /// True in the mode `open` (3.2).
    pub fn is_open(&self) -> bool {
        matches!(self, AnyAccess::Open(_))
    }
}

/// Why the count of hosts of a run request is refused (3.11, 4.4 step 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostsRefusal {
    /// `403 ceiling_exceeded`: the count is above the ceiling `max_hosts` of the answer. The value is
    /// the ceiling.
    CeilingExceeded {
        /// The ceiling of the answer.
        limit: u64,
    },
    /// `422 limit_exceeded`: the count is above `runner.max_hosts`. The value is the bound.
    LimitExceeded {
        /// `runner.max_hosts`.
        limit: u64,
    },
}

/// Check the count of hosts of a run request against the ceiling of the answer and against
/// `runner.max_hosts` (3.11). The ceiling comes first. A count of 0 is not this check: 4.4 step 4
/// refuses it as an invalid request. Pupitre never runs a part of the hosts.
pub fn check_hosts(granted: &Granted, count: usize, runner_max_hosts: u64) -> Result<(), HostsRefusal> {
    let count = u64::try_from(count).unwrap_or(u64::MAX);
    if let Some(limit) = granted.max_hosts
        && count > limit
    {
        return Err(HostsRefusal::CeilingExceeded { limit });
    }
    if count > runner_max_hosts {
        return Err(HostsRefusal::LimitExceeded { limit: runner_max_hosts });
    }
    Ok(())
}

/// A refusal of the access layer (3.21). The server maps it to the error of 5.4.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// `401 unauthenticated`
    Unauthenticated,
    /// `403 forbidden`, with the use action of the route.
    Forbidden {
        /// The use action of the route (3.21).
        action: &'static str,
    },
    /// `403 approval_cannot_wait` (3.19)
    ApprovalCannotWait,
    /// `404 not_found` after the question of 3.14.
    NotFound,
    /// `503 pdp_unavailable` (3.18)
    PdpUnavailable,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::Unauthenticated => f.write_str("unauthenticated"),
            Refusal::Forbidden { action } => write!(f, "forbidden: {action}"),
            Refusal::ApprovalCannotWait => f.write_str("approval_cannot_wait"),
            Refusal::NotFound => f.write_str("not_found"),
            Refusal::PdpUnavailable => f.write_str("pdp_unavailable"),
        }
    }
}

/// The result of the display filter (3.15).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Visibility {
    /// The indexes of the visible items, in order.
    pub visible: Vec<usize>,
    /// The index of the first item that the budget of questions did not reach, when the budget
    /// stopped the walk. The list route then gives a `next` cursor (5.6).
    pub stopped_at: Option<usize>,
}

/// The interface of the access layer (3.23).
pub trait Access: Send + Sync {
    /// Check the identity token (3.4). `values` are the values of the header
    /// `access.identity.header`, one for each copy of the header.
    fn authenticate(&self, values: &[&[u8]]) -> Result<Subject, Refusal>;
    /// Ask the question of a route with no action (3.20).
    fn decide_access(&self, subject: &Subject) -> impl Future<Output = Result<(), Refusal>> + Send;
    /// Ask the use of an operation (3.10). The answer gives the ceilings.
    fn decide(
        &self,
        subject: &Subject,
        question: &Question,
        policy: CachePolicy,
    ) -> impl Future<Output = Result<Granted, Refusal>> + Send;
    /// The question of 3.14 for an unknown item: the use action on the service, never kept.
    /// The answer is `NotFound` after a `true` answer, else the refusal.
    fn decide_unknown(&self, subject: &Subject, action: Action) -> impl Future<Output = Refusal> + Send;
    /// The display filter of 3.15: for each item, the actions to ask, in order. One request asks
    /// at most `budget` questions.
    fn visible(
        &self,
        subject: &Subject,
        items: &[(Node, Vec<Action>, MatchMode)],
        budget: u32,
    ) -> impl Future<Output = Result<Visibility, Refusal>> + Send;
    /// The display filter with the count of the questions that it asked. The options route
    /// (3.16) uses the count to bound a walk. A layer that asks no question gives a count of 0.
    fn visible_counted(
        &self,
        subject: &Subject,
        items: &[(Node, Vec<Action>, MatchMode)],
        budget: u32,
    ) -> impl Future<Output = Result<(Visibility, u32), Refusal>> + Send {
        async move { Ok((self.visible(subject, items, budget).await?, 0)) }
    }
    /// The bytes of the action document (3.12), or `None` in the mode `open`.
    fn action_document(&self) -> Option<&[u8]>;
}

/// The mode `open` (3.22): no token and no question. The subject is `-`.
#[derive(Debug, Clone, Copy, Default)]
pub struct OpenAccess;

impl Access for OpenAccess {
    fn authenticate(&self, _values: &[&[u8]]) -> Result<Subject, Refusal> {
        Ok(Subject::anonymous())
    }

    async fn decide_access(&self, _subject: &Subject) -> Result<(), Refusal> {
        Ok(())
    }

    async fn decide(&self, _subject: &Subject, _question: &Question, _policy: CachePolicy) -> Result<Granted, Refusal> {
        Ok(Granted::default())
    }

    async fn decide_unknown(&self, _subject: &Subject, _action: Action) -> Refusal {
        Refusal::NotFound
    }

    async fn visible(
        &self,
        _subject: &Subject,
        items: &[(Node, Vec<Action>, MatchMode)],
        _budget: u32,
    ) -> Result<Visibility, Refusal> {
        Ok(Visibility { visible: (0..items.len()).collect(), stopped_at: None })
    }

    fn action_document(&self) -> Option<&[u8]> {
        None
    }
}

/// The access layer of the process: an enum, with no `dyn` (1.5).
#[derive(Debug)]
pub enum AnyAccess {
    /// The mode `open`.
    Open(OpenAccess),
    /// The mode `authzen`.
    Authzen(Box<AuthzenAccess>),
}

macro_rules! dispatch {
    ($self:ident, $a:ident => $call:expr) => {
        match $self {
            AnyAccess::Open($a) => $call,
            AnyAccess::Authzen($a) => $call,
        }
    };
}

impl Access for AnyAccess {
    fn authenticate(&self, values: &[&[u8]]) -> Result<Subject, Refusal> {
        dispatch!(self, a => a.authenticate(values))
    }
    async fn decide_access(&self, subject: &Subject) -> Result<(), Refusal> {
        dispatch!(self, a => a.decide_access(subject).await)
    }
    async fn decide(&self, subject: &Subject, question: &Question, policy: CachePolicy) -> Result<Granted, Refusal> {
        dispatch!(self, a => a.decide(subject, question, policy).await)
    }
    async fn decide_unknown(&self, subject: &Subject, action: Action) -> Refusal {
        dispatch!(self, a => a.decide_unknown(subject, action).await)
    }
    async fn visible(
        &self,
        subject: &Subject,
        items: &[(Node, Vec<Action>, MatchMode)],
        budget: u32,
    ) -> Result<Visibility, Refusal> {
        dispatch!(self, a => a.visible(subject, items, budget).await)
    }
    async fn visible_counted(
        &self,
        subject: &Subject,
        items: &[(Node, Vec<Action>, MatchMode)],
        budget: u32,
    ) -> Result<(Visibility, u32), Refusal> {
        match self {
            AnyAccess::Open(_) => Ok((Visibility { visible: (0..items.len()).collect(), stopped_at: None }, 0)),
            AnyAccess::Authzen(a) => a.visible_counted(subject, items, budget).await,
        }
    }
    fn action_document(&self) -> Option<&[u8]> {
        dispatch!(self, a => a.action_document())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn p3_22_the_mode_open_asks_nothing() {
        let a = AnyAccess::Open(OpenAccess);
        let subject = a.authenticate(&[]).unwrap();
        assert_eq!(subject.as_str(), "-");
        let q = Question { action: Action::RunApply, node: Node::Service, match_mode: MatchMode::Node };
        assert_eq!(a.decide(&subject, &q, CachePolicy::Fresh).await, Ok(Granted::default()));
        assert_eq!(a.decide_unknown(&subject, Action::FileRead).await, Refusal::NotFound);
        assert!(a.action_document().is_none());
        let items = vec![(Node::Service, vec![Action::FileRead], MatchMode::Subtree); 3];
        assert_eq!(a.visible(&subject, &items, 1).await.unwrap().visible, vec![0, 1, 2]);
    }

    fn pair() -> Node {
        Node::Playbook {
            volume: "main".to_owned(),
            inventory: "production".to_owned(),
            playbook: "playbooks/site.yml".to_owned(),
        }
    }

    #[test]
    fn p3_8_the_node_path_escapes_the_last_segment() {
        assert_eq!(pair().path(), "volume:main/inventory:production/playbook:playbooks%2Fsite.yml");
        assert_eq!(Node::Volume("main".to_owned()).path(), "volume:main");
        assert_eq!(
            Node::Inventory { volume: "main".to_owned(), inventory: "production".to_owned() }.path(),
            "volume:main/inventory:production"
        );
        assert_eq!(Node::Service.path(), "");
    }

    #[test]
    fn p3_8_the_chain_starts_at_the_service_and_ends_at_the_parent() {
        let chain = pair().ancestors();
        assert_eq!(chain.len(), 3);
        assert_eq!(chain[0], Node::Service);
        assert_eq!(chain[1], Node::Volume("main".to_owned()));
        assert_eq!(chain[2].path(), "volume:main/inventory:production");
        assert!(Node::Service.ancestors().is_empty());
    }

    #[test]
    fn p3_6_a_subject_follows_p4_1() {
        assert!(Subject::parse("key:9b1c04e2aa71f0c3").is_ok());
        assert!(Subject::parse("").is_err());
        assert!(Subject::parse("a\nb").is_err());
        assert!(Subject::parse(&"x".repeat(257)).is_err());
        assert_eq!(Subject::anonymous().as_str(), "-");
    }
}
