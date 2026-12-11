// SPDX-License-Identifier: MIT OR Apache-2.0
//! The errors of the API (5.4): the closed list of codes, their statuses, their fixed messages
//! and their extra members. An error body never holds a value of the request, a detail of the
//! PDP, a path of the server or a secret.

use bytes::Bytes;
use http::StatusCode;
use pupitre_core::error::{FieldError, errors_json};
use pupitre_core::json::{self, Json};

/// The codes of 5.4. One row is the variant, the text of `error`, the HTTP status, the fixed
/// text of `message` and the doc comment. The rows follow the order of the table of 5.4 of the
/// specification, grouped by status.
macro_rules! codes {
    ($($variant:ident, $text:literal, $status:ident, $message:literal, $doc:literal;)*) => {
        /// A code of 5.4.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Code {
            $(#[doc = $doc] $variant,)*
        }

        impl Code {
            /// The codes of 5.4, in the order of its table.
            pub const ALL: &'static [Code] = &[$(Code::$variant),*];

            /// The text of the member .
            pub fn as_str(self) -> &'static str {
                match self { $(Code::$variant => $text,)* }
            }

            /// The HTTP status of the code (5.4).
            pub fn status(self) -> StatusCode {
                match self { $(Code::$variant => StatusCode::$status,)* }
            }

            /// The fixed English text of the member  (5.4).
            pub fn message(self) -> &'static str {
                match self { $(Code::$variant => $message,)* }
            }
        }
    };
}

codes! {
    BadRequest, "bad_request", BAD_REQUEST, "The request does not have the shape of its route.", "A request that does not have the shape of its route (5.3).";
    InvalidOptionsRequest, "invalid_options_request", BAD_REQUEST, "The query string of the options request is not valid.", "A query of the options route that is not valid (3.16).";
    Unauthenticated, "unauthenticated", UNAUTHORIZED, "A valid identity token is necessary.", "No valid token (3.4).";
    Forbidden, "forbidden", FORBIDDEN, "You have no right for this operation.", "The PDP refuses the action, or the route has no rule (3.21). Has `action`.";
    ApprovalCannotWait, "approval_cannot_wait", FORBIDDEN, "This operation needs an approval and cannot wait for it.", "The PDP asks for an approval (3.19). The body is a fixed text.";
    CeilingExceeded, "ceiling_exceeded", FORBIDDEN, "The run reaches more hosts than the ceiling permits.", "More hosts than the effective `max_hosts` (3.11, 4.4). Has `ceiling` and `limit`.";
    ApplyDisabled, "apply_disabled", FORBIDDEN, "An apply is off in the mode open.", "The mode `open` with `runner.allow_apply_in_open_mode = false` (3.22, 4.4).";
    CrossSiteRequest, "cross_site_request", FORBIDDEN, "The request comes from another site.", "A write that comes from another site (7.4).";
    ReadOnlyStore, "read_only_store", FORBIDDEN, "The store is read-only.", "A write of a file with `storage.read_only = true` (2.32, 3.13).";
    WrongChannel, "wrong_channel", FORBIDDEN, "The channel does not match the run.", "The channel of the signer route does not match the run (4.24).";
    NotFound, "not_found", NOT_FOUND, "No such item.", "An unknown route, file, inventory, playbook, run or key (3.14).";
    MethodNotAllowed, "method_not_allowed", METHOD_NOT_ALLOWED, "The route does not accept this method.", "A known path with another method (5.3).";
    RequestTimeout, "request_timeout", REQUEST_TIMEOUT, "The body did not arrive in time.", "The body is too slow (7.10).";
    Conflict, "conflict", CONFLICT, "The file changed after your read.", "The file changed after the read of the caller (5.5, 2.12). Has `etag` and `value`.";
    AlreadyExists, "already_exists", CONFLICT, "The item already exists.", "A create where the file, the key or the host name exists (2.13, 2.14, 5.25).";
    HostBusy, "host_busy", CONFLICT, "A live run holds a host of the request.", "A live run holds a host of the request (4.5). Has `hosts`.";
    RunnerBusy, "runner_busy", CONFLICT, "The runner has reached the cap of live runs.", "The cap of live runs is reached (4.6). Has `limit`.";
    SealKeyChanged, "seal_key_changed", CONFLICT, "The sealed inputs use another seal key.", "The sealed inputs use another seal key (4.9, 5.24).";
    RunFinished, "run_finished", CONFLICT, "The run has already ended.", "A stop or a reply for a run that has ended (4.24, 4.29).";
    PayloadTooLarge, "payload_too_large", PAYLOAD_TOO_LARGE, "The body is larger than the limit.", "A body above its cap (7.10).";
    UriTooLong, "uri_too_long", URI_TOO_LONG, "The request target is longer than 8,192 bytes.", "The request target is too long (7.10).";
    UnsupportedMediaType, "unsupported_media_type", UNSUPPORTED_MEDIA_TYPE, "The body must have the media type application/json.", "The body has another media type (5.3).";
    MisdirectedRequest, "misdirected_request", MISDIRECTED_REQUEST, "The header Host is not in the list of hosts that the server serves.", "The header `Host` is not on the list (7.4).";
    InvalidFile, "invalid_file", UNPROCESSABLE_ENTITY, "The text of the file is not valid.", "The text of a file is not valid (2.4, 2.5, 2.13, 2.14). Has `errors`.";
    EditUnsupported, "edit_unsupported", UNPROCESSABLE_ENTITY, "The file or the value cannot take a value edit.", "The file or the value cannot take a value edit (2.13). Has `reason`.";
    FileRefused, "file_refused", UNPROCESSABLE_ENTITY, "A file of the run is refused.", "A file of the run is refused (2.7, 4.4). Has `files`.";
    InvalidRunRequest, "invalid_run_request", UNPROCESSABLE_ENTITY, "The run request is not valid.", "The run request is not valid (4.4). Has `errors`.";
    InvalidKey, "invalid_key", UNPROCESSABLE_ENTITY, "The stored key is not valid.", "The stored key is not valid (5.25, 11.5). Has `errors`.";
    LimitExceeded, "limit_exceeded", UNPROCESSABLE_ENTITY, "A count or a size is above a limit.", "A count or a size is above a limit (7.10). Has `limit`.";
    PlanFailed, "plan_failed", UNPROCESSABLE_ENTITY, "The helper cannot make the plan.", "The helper cannot make the plan of the pair (10.20). Has `reason`.";
    PreconditionRequired, "precondition_required", PRECONDITION_REQUIRED, "The request needs one precondition header.", "A write has no precondition header (5.5).";
    HeadersTooLarge, "headers_too_large", REQUEST_HEADER_FIELDS_TOO_LARGE, "The headers are larger than the limit.", "The headers are too large (7.10).";
    InternalError, "internal_error", INTERNAL_SERVER_ERROR, "The server has a defect. The log has the details.", "A defect that the code finds and reports.";
    ServerBusy, "server_busy", SERVICE_UNAVAILABLE, "The server is busy. Try again.", "The server has no room for the request (7.10).";
    PdpUnavailable, "pdp_unavailable", SERVICE_UNAVAILABLE, "The decision service did not answer in time.", "The PDP does not answer (3.18).";
    StoreUnavailable, "store_unavailable", SERVICE_UNAVAILABLE, "The store did not answer.", "The store does not answer (2.11).";
    StoreOverLimit, "store_over_limit", SERVICE_UNAVAILABLE, "The store holds more than a limit. Delete items, or ask the operator.", "The store is above a limit. Not retryable (2.30). Has `limit`.";
    RunnerUnavailable, "runner_unavailable", SERVICE_UNAVAILABLE, "No runner node is ready.", "No runner node holds the lease, or the runner is off (4.7).";
}

impl Code {
    /// True for the codes of 503, except `store_over_limit` (5.4). A try again cannot help while
    /// the store holds more than a limit: a person must reduce the count.
    pub fn retryable(self) -> bool {
        self.status() == StatusCode::SERVICE_UNAVAILABLE && self != Code::StoreOverLimit
    }

    /// The value of `Retry-After` in seconds (5.4): only `server_busy` has the header.
    pub fn retry_after(self) -> Option<u64> {
        match self {
            Code::ServerBusy => Some(1),
            _ => None,
        }
    }
}

/// An error answer: a code and its extra members.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiError {
    /// The code.
    pub code: Code,
    extra: Vec<(&'static str, Json)>,
    /// The value of the header `Allow` of a `405`.
    pub allow: Option<String>,
    /// True when the connection closes after the answer.
    pub close: bool,
}

impl ApiError {
    /// An error with no extra member.
    pub fn new(code: Code) -> ApiError {
        ApiError { code, extra: Vec::new(), allow: None, close: false }
    }

    /// `400 bad_request`
    pub fn bad_request() -> ApiError {
        ApiError::new(Code::BadRequest)
    }

    /// `404 not_found`
    pub fn not_found() -> ApiError {
        ApiError::new(Code::NotFound)
    }

    /// `403 forbidden` with the use action (3.21).
    pub fn forbidden(action: &str) -> ApiError {
        ApiError::new(Code::Forbidden).with("action", Json::str(action))
    }

    /// `405 method_not_allowed` with the header `Allow`.
    pub fn method_not_allowed(allow: String) -> ApiError {
        let mut e = ApiError::new(Code::MethodNotAllowed);
        e.allow = Some(allow);
        e
    }

    /// An error with a list `errors` (5.4).
    pub fn with_errors(code: Code, errors: &[FieldError]) -> ApiError {
        ApiError::new(code).with("errors", errors_json(errors))
    }

    /// `409 conflict`, with the current etag when the file has one.
    pub fn conflict(current: Option<&pupitre_core::etag::Etag>) -> ApiError {
        let e = ApiError::new(Code::Conflict);
        match current {
            Some(etag) => e.with("etag", Json::str(etag.to_hex())),
            None => e,
        }
    }

    /// `409 conflict` of a value edit: the current etag and the current value (2.13).
    pub fn conflict_value(current: &pupitre_core::etag::Etag, value: Json) -> ApiError {
        ApiError::new(Code::Conflict).with("etag", Json::str(current.to_hex())).with("value", value)
    }

    /// `403 ceiling_exceeded` with the ceiling and the limit (3.11).
    pub fn ceiling_exceeded(ceiling: &str, limit: u32) -> ApiError {
        ApiError::new(Code::CeilingExceeded)
            .with("ceiling", Json::str(ceiling))
            .with("limit", Json::Int(i64::from(limit)))
    }

    /// `422 limit_exceeded` with the key of the limit.
    pub fn limit_exceeded(limit: &str) -> ApiError {
        ApiError::new(Code::LimitExceeded).with("limit", Json::str(limit))
    }

    /// `422 plan_failed` with the reason of the failed plan (10.20). The reason is a name of the closed list of
    /// 10.20 other than `limit`: it is never a line of `helper.log`.
    pub fn plan_failed(reason: &str) -> ApiError {
        ApiError::new(Code::PlanFailed).with("reason", Json::str(reason))
    }

    /// `503 store_over_limit` with the key of the limit (2.30).
    pub fn store_over_limit(limit: &str) -> ApiError {
        ApiError::new(Code::StoreOverLimit).with("limit", Json::str(limit))
    }

    /// Add one extra member.
    #[must_use]
    pub fn with(mut self, name: &'static str, value: Json) -> ApiError {
        self.extra.push((name, value));
        self
    }

    /// Close the connection after the answer.
    #[must_use]
    pub fn closing(mut self) -> ApiError {
        self.close = true;
        self
    }

    /// The compact body (5.4). The body of `approval_cannot_wait` is exactly
    /// `{"error":"approval_cannot_wait"}` (P 17.7a).
    pub fn body(&self) -> Bytes {
        if self.code == Code::ApprovalCannotWait {
            return Bytes::from_static(br#"{"error":"approval_cannot_wait"}"#);
        }
        let mut pairs: Vec<(String, Json)> = vec![
            ("error".to_string(), Json::str(self.code.as_str())),
            ("message".to_string(), Json::str(self.code.message())),
            ("retryable".to_string(), Json::Bool(self.code.retryable())),
        ];
        for (name, value) in &self.extra {
            pairs.push(((*name).to_string(), value.clone()));
        }
        Bytes::from(json::to_compact(&Json::object(pairs)))
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code.as_str())
    }
}

impl std::error::Error for ApiError {}
