// SPDX-License-Identifier: MIT OR Apache-2.0
//! Tests of the mode `open` (3.2, 3.22): no token, no question, the subject `-`, and the process
//! rule of the Apply.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use pupitre::access::{
    Access, AnyAccess, CachePolicy, Granted, MatchMode, Node, OpenAccess, Question, Refusal, apply_disabled,
};
use pupitre_core::action::Action;

fn open() -> AnyAccess {
    AnyAccess::Open(OpenAccess)
}

#[tokio::test]
async fn p3_22_the_mode_open_sends_no_question_and_the_subject_is_a_dash() {
    let access = open();
    assert!(access.is_open());
    // No token is read: the values of the header, whatever they are, give the subject `-`.
    assert_eq!(access.authenticate(&[]).unwrap().as_str(), "-");
    assert_eq!(access.authenticate(&[b"anything", b"two copies"]).unwrap().as_str(), "-");
    let subject = access.authenticate(&[]).unwrap();
    for action in Action::ALL {
        let q = Question { action, node: Node::Service, match_mode: MatchMode::Node };
        for policy in [CachePolicy::Fresh, CachePolicy::MayUseKept] {
            // No ceiling: `runner.max_hosts` alone applies (3.11, 3.22).
            assert_eq!(access.decide(&subject, &q, policy).await, Ok(Granted { max_hosts: None }));
        }
    }
    assert_eq!(access.decide_access(&subject).await, Ok(()));
    assert_eq!(access.decide_unknown(&subject, Action::FileRead).await, Refusal::NotFound);
}

#[test]
fn p3_22_the_mode_open_has_no_action_document() {
    assert!(open().action_document().is_none());
}

#[test]
fn p3_22_an_apply_is_refused_unless_the_key_allows_it() {
    // The rows of 3.22: `runner.allow_apply_in_open_mode = false`.
    assert!(apply_disabled(true, true, false, false), "an Apply");
    assert!(apply_disabled(true, false, true, false), "a Check that holds hosts");
    assert!(!apply_disabled(true, false, false, false), "a plain Check still runs");
    // `runner.allow_apply_in_open_mode = true`: each run request runs.
    assert!(!apply_disabled(true, true, false, true));
    assert!(!apply_disabled(true, false, true, true));
    // The mode `authzen` has no such rule: the PDP decides.
    assert!(!apply_disabled(false, true, true, false));
}

#[test]
fn p3_22_the_error_has_the_status_and_the_code_of_the_table() {
    use pupitre::server::error::{ApiError, Code};
    let e = ApiError::new(Code::ApplyDisabled);
    assert_eq!(e.code.status(), http::StatusCode::FORBIDDEN);
    assert_eq!(e.code.as_str(), "apply_disabled");
}
