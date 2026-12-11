// SPDX-License-Identifier: MIT OR Apache-2.0
//! The log events of 6.30: one enum variant for each event, with its fields. The enum gives the
//! name, the level and the fields of an event. It never holds a secret, a token, the content of a
//! file or a value that a person typed (6.29). The writer of the log lines is in the binary.

use crate::etag::Etag;
use crate::ids::RunId;
use crate::json::Json;
use crate::run::{BrokerReason, RunMode, RunReason, RunStatus};

/// The level of a log line (6.29).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    /// `error`.
    Error,
    /// `warn`.
    Warn,
    /// `info`.
    Info,
    /// `debug`.
    Debug,
}

impl Level {
    /// The name of the level, as it is in a log line.
    pub fn name(self) -> &'static str {
        match self {
            Level::Error => "error",
            Level::Warn => "warn",
            Level::Info => "info",
            Level::Debug => "debug",
        }
    }
}

/// The kind of a written file in `file.written` (6.30).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteKind {
    /// A creation (2.14).
    Create,
    /// A whole-file write (2.12).
    Save,
}

/// The action of `key.stored` (6.30).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAction {
    /// A key was stored.
    Put,
    /// A key was deleted.
    Delete,
}

/// A value that a field of an event can hold. The function gives `None` for an absent
/// optional field, so the line has no member for it.
pub trait FieldValue {
    /// The JSON value of the field.
    fn field_json(&self) -> Option<Json>;
}

impl FieldValue for String {
    fn field_json(&self) -> Option<Json> {
        Some(Json::str(self.clone()))
    }
}

impl FieldValue for bool {
    fn field_json(&self) -> Option<Json> {
        Some(Json::Bool(*self))
    }
}

impl FieldValue for u64 {
    fn field_json(&self) -> Option<Json> {
        Some(Json::Int(
            i64::try_from(*self).unwrap_or(crate::json::MAX_SAFE_INTEGER).min(crate::json::MAX_SAFE_INTEGER),
        ))
    }
}

impl FieldValue for u16 {
    fn field_json(&self) -> Option<Json> {
        Some(Json::Int(i64::from(*self)))
    }
}

impl FieldValue for Json {
    fn field_json(&self) -> Option<Json> {
        Some(self.clone())
    }
}

impl FieldValue for Vec<String> {
    fn field_json(&self) -> Option<Json> {
        Some(Json::Arr(self.iter().map(|s| Json::str(s.clone())).collect()))
    }
}

impl FieldValue for RunId {
    fn field_json(&self) -> Option<Json> {
        Some(Json::str(self.to_string()))
    }
}

impl FieldValue for Etag {
    fn field_json(&self) -> Option<Json> {
        Some(Json::str(self.to_hex()))
    }
}

impl FieldValue for WriteKind {
    fn field_json(&self) -> Option<Json> {
        Some(Json::str(match self {
            WriteKind::Create => "create",
            WriteKind::Save => "save",
        }))
    }
}

impl FieldValue for KeyAction {
    fn field_json(&self) -> Option<Json> {
        Some(Json::str(match self {
            KeyAction::Put => "put",
            KeyAction::Delete => "delete",
        }))
    }
}

macro_rules! named_field {
    ($($t:ty),+) => {
        $(impl FieldValue for $t {
            fn field_json(&self) -> Option<Json> {
                Some(Json::str(self.name()))
            }
        })+
    };
}
named_field!(RunMode, RunStatus, RunReason, BrokerReason);

impl<T: FieldValue> FieldValue for Option<T> {
    fn field_json(&self) -> Option<Json> {
        self.as_ref().and_then(FieldValue::field_json)
    }
}

macro_rules! events {
    ($($variant:ident $name:literal $level:ident { $($field:ident : $ty:ty),* $(,)? }),+ $(,)?) => {
        /// One log event of 6.30, with its fields.
        #[derive(Debug, Clone, PartialEq)]
        pub enum LogEvent {
            $(
                #[doc = concat!("The event `", $name, "`.")]
                $variant {
                    $(
                        #[doc = concat!("The field `", stringify!($field), "`.")]
                        $field: $ty,
                    )*
                },
            )+
        }

        impl LogEvent {
            /// The names of all events, in the order of the table of 6.30.
            pub const ALL_NAMES: &'static [&'static str] = &[$($name,)+];

            /// The name of the event, as it is in the field `event` of a log line.
            pub fn name(&self) -> &'static str {
                match self {
                    $(LogEvent::$variant { .. } => $name,)+
                }
            }

            /// The level of the event.
            pub fn level(&self) -> Level {
                match self {
                    $(LogEvent::$variant { .. } => Level::$level,)+
                }
            }

            /// The fields of the event, in the order of the table of 6.30. An absent optional
            /// field is not in the list. A trailing `_` of a Rust name is not part of the field
            /// name (`match_` is `match`).
            pub fn fields(&self) -> Vec<(&'static str, Json)> {
                let mut out: Vec<(&'static str, Json)> = Vec::new();
                match self {
                    $(LogEvent::$variant { $($field,)* } => {
                        $(
                            if let Some(value) = FieldValue::field_json($field) {
                                out.push((stringify!($field).trim_end_matches('_'), value));
                            }
                        )*
                    })+
                }
                out
            }
        }
    };
}

events! {
    ServerStart "server.start" Info { version: String, listen: String, ops_listen: String },
    ServerConfig "server.config" Info { config: Json, sources: Json },
    ServerStop "server.stop" Info { reason: String },
    AccessModeOpen "access.mode_open" Warn { message: String },
    AccessPdpPlainHttp "access.pdp_plain_http" Warn { message: String },
    RunnerApplyInOpenMode "runner.apply_in_open_mode" Warn { message: String },
    TelemetryPlainHttp "telemetry.plain_http" Warn { message: String },
    AccessDecision "access.decision" Info {
        subject: String, action: String, resource: String, match_: String, decision: String, cached: bool
    },
    AccessNoRule "access.no_rule" Error { method: String, route: String },
    ServerInternalError "server.internal_error" Error { route: String, detail: String },
    StoreUnavailable "store.unavailable" Warn { method: String, detail: String },
    AccessPdpFailed "access.pdp_failed" Warn { action: String, resource: String, error: String },
    AccessPdpInvalidAnswer "access.pdp_invalid_answer" Warn { action: String, resource: String, error: String },
    AccessCeilingUnenforceable "access.ceiling_unenforceable" Warn { action: String, resource: String, error: String },
    HttpRequest "http.request" Info { method: String, route: String, status: u16, duration_ms: u64 },
    FileWritten "file.written" Info {
        volume: String, path: String, kind: WriteKind, version: u64, etag_before: Option<Etag>, etag_after: Etag
    },
    FileEdit "file.edit" Info {
        volume: String, path: String, target: String, version: u64, etag_before: Option<Etag>, etag_after: Etag
    },
    FileChanged "file.changed" Info { volume: String, path: String },
    VolumeRescanRejected "volume.rescan_rejected" Warn { volume: String, path: String, reason: String },
    VolumeLimitExceeded "volume.limit_exceeded" Error { volume: String, limit: String },
    VolumePollFailed "volume.poll_failed" Error { volume: String, error: String },
    VolumeCleanupCut "volume.cleanup_cut" Warn { volume: String, path: String },
    StoreSeedDone "store.seed.done" Info {
        path: String, files: u64, created: u64, unchanged: u64, kept: u64, deleted: u64, kept_paths: Vec<String>,
        duration_ms: u64
    },
    StoreMacInvalid "store.mac_invalid" Warn { run: String, result: String },
    RunCreated "run.created" Info {
        run: RunId, mode: RunMode, volume: String, inventory: String, playbook: String, hosts: u64
    },
    RunRefused "run.refused" Warn {
        mode: RunMode, inventory: String, playbook: String, code: String, hosts: Option<Vec<String>>
    },
    RunStarted "run.started" Info { run: RunId, mode: RunMode, node: String, hosts: u64 },
    RunFinished "run.finished" Info {
        run: RunId, mode: RunMode, node: Option<String>, hosts: u64, status: RunStatus, reason: Option<RunReason>,
        run_hash: Option<String>
    },
    RunCancel "run.cancel" Info { run: RunId },
    RunAdopted "run.adopted" Warn { run: RunId },
    RunLost "run.lost" Warn { run: RunId, reason: RunReason },
    RunModuleRefused "run.module_refused" Warn { run: RunId, action: String },
    RunSsh "run.ssh" Warn { run: RunId, host: String, reason: BrokerReason, count: u64 },
    RunInputsOpened "run.inputs_opened" Info { run: RunId },
    RunInputsExpired "run.inputs_expired" Warn { run: RunId },
    RelayAttached "relay.attached" Info { run: RunId },
    RelayDetached "relay.detached" Info { run: RunId },
    RelayMacRefused "relay.mac_refused" Warn { run: RunId, n: u64 },
    LeaseSealKeyRefused "lease.seal_key_refused" Warn { generation: u64 },
    RunSignerLost "run.signer_lost" Warn { run: RunId, grace: String },
    KeyStoreIgnored "key.store_ignored" Warn { count: u64 },
    KeyStored "key.stored" Info { name: String, action: KeyAction, fingerprint: String },
    RunnerSandbox "runner.sandbox" Info { mode: String, abi: String },
    RunnerSandboxNone "runner.sandbox_none" Warn { message: String },
    RunnerLeaseTaken "runner.lease_taken" Info { generation: u64 },
    RunnerLeaseLost "runner.lease_lost" Warn { generation: u64 },
    RunnerSealKey "runner.seal_key" Info { seal_key_id: String },
    RunnerStoreError "runner.store_error" Error { error: String },
    PlanFailed "plan.failed" Warn { run: Option<RunId>, reason: String, limit: Option<String> },
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run() -> RunId {
        RunId::parse("0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1a42").unwrap()
    }

    fn s(text: &str) -> String {
        text.to_string()
    }

    fn etag() -> Etag {
        Etag::of(b"x")
    }

    /// One value of each variant, with each optional field set.
    fn samples() -> Vec<LogEvent> {
        use LogEvent::*;
        vec![
            ServerStart { version: s("0.1.1"), listen: s("127.0.0.1:8080"), ops_listen: s("127.0.0.1:8081") },
            ServerConfig {
                config: Json::object([("a", Json::Int(1))]),
                sources: Json::object::<[(&str, Json); 0], &str>([]),
            },
            ServerStop { reason: s("signal") },
            AccessModeOpen { message: s("m") },
            AccessPdpPlainHttp { message: s("m") },
            RunnerApplyInOpenMode { message: s("m") },
            TelemetryPlainHttp { message: s("m") },
            AccessDecision {
                subject: s("u"),
                action: s("file.read"),
                resource: s("r"),
                match_: s("rule"),
                decision: s("allow"),
                cached: false,
            },
            AccessNoRule { method: s("GET"), route: s("/x") },
            ServerInternalError { route: s("GET /x"), detail: s("d") },
            StoreUnavailable { method: s("get"), detail: s("d") },
            AccessPdpFailed { action: s("a"), resource: s("r"), error: s("e") },
            AccessPdpInvalidAnswer { action: s("a"), resource: s("r"), error: s("e") },
            AccessCeilingUnenforceable { action: s("a"), resource: s("r"), error: s("e") },
            HttpRequest { method: s("GET"), route: s("/x"), status: 200, duration_ms: 3 },
            FileWritten {
                volume: s("ops"),
                path: s("a.yml"),
                kind: WriteKind::Save,
                version: 2,
                etag_before: Some(etag()),
                etag_after: etag(),
            },
            FileEdit {
                volume: s("ops"),
                path: s("a.yml"),
                target: s("t"),
                version: 2,
                etag_before: Some(etag()),
                etag_after: etag(),
            },
            FileChanged { volume: s("ops"), path: s("a.yml") },
            VolumeRescanRejected { volume: s("ops"), path: s("a.yml"), reason: s("r") },
            VolumeLimitExceeded { volume: s("ops"), limit: s("limits.max_volume_files") },
            VolumePollFailed { volume: s("ops"), error: s("e") },
            VolumeCleanupCut { volume: s("ops"), path: s("playbooks") },
            StoreSeedDone {
                path: s("/opt/seed"),
                files: 4,
                created: 1,
                unchanged: 1,
                kept: 1,
                deleted: 1,
                kept_paths: vec![s("site.yml")],
                duration_ms: 12,
            },
            StoreMacInvalid { run: s("r"), result: s("bad") },
            RunCreated {
                run: run(),
                mode: RunMode::Check,
                volume: s("ops"),
                inventory: s("i"),
                playbook: s("p"),
                hosts: 2,
            },
            RunRefused {
                mode: RunMode::Apply,
                inventory: s("i"),
                playbook: s("p"),
                code: s("host_busy"),
                hosts: Some(vec![s("h")]),
            },
            RunStarted { run: run(), mode: RunMode::Check, node: s("n"), hosts: 1 },
            RunFinished {
                run: run(),
                mode: RunMode::Check,
                node: Some(s("n")),
                hosts: 1,
                status: RunStatus::Failed,
                reason: Some(RunReason::Timeout),
                run_hash: Some(s("sha256:0")),
            },
            RunCancel { run: run() },
            RunAdopted { run: run() },
            RunLost { run: run(), reason: RunReason::ProcessGone },
            RunModuleRefused { run: run(), action: s("a") },
            RunSsh { run: run(), host: s("h"), reason: BrokerReason::Kex, count: 4 },
            RunInputsOpened { run: run() },
            RunInputsExpired { run: run() },
            RelayAttached { run: run() },
            RelayDetached { run: run() },
            RelayMacRefused { run: run(), n: 3 },
            LeaseSealKeyRefused { generation: 5 },
            RunSignerLost { run: run(), grace: s("10m") },
            KeyStoreIgnored { count: 2 },
            KeyStored { name: s("k"), action: KeyAction::Put, fingerprint: s("SHA256:x") },
            RunnerSandbox { mode: s("landlock"), abi: s("6") },
            RunnerSandboxNone { message: s("m") },
            RunnerLeaseTaken { generation: 1 },
            RunnerLeaseLost { generation: 1 },
            RunnerSealKey { seal_key_id: s("k1") },
            RunnerStoreError { error: s("e") },
            PlanFailed { run: Some(run()), reason: s("limit"), limit: Some(s("max_files")) },
        ]
    }

    /// The backticked words of a text, outside parentheses.
    fn words(text: &str) -> Vec<String> {
        let mut depth = 0;
        let mut out = Vec::new();
        let mut word: Option<String> = None;
        for c in text.chars() {
            match (c, depth) {
                ('(', _) => depth += 1,
                (')', _) => depth -= 1,
                ('`', 0) => match word.take() {
                    Some(w) => out.push(w),
                    None => word = Some(String::new()),
                },
                (c, 0) => {
                    if let Some(w) = word.as_mut() {
                        w.push(c);
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// The rows of the table of 6.30: the names, the level and the field names of each event.
    fn table() -> Vec<(String, String, Vec<String>)> {
        let spec = include_str!("../../../docs/06-configuration.md");
        let start = spec.find("### 6.30 The log events").expect("section 6.30");
        let end = spec[start..].find("### 6.31").expect("section 6.31") + start;
        let mut rows = Vec::new();
        for line in spec[start..end].lines().filter(|l| l.starts_with("| `")) {
            let cols: Vec<&str> = line.trim_matches('|').splitn(3, '|').collect();
            let names = words(cols[0]);
            let level = cols[1].trim().to_string();
            let field_text = cols[2].split(": ").next().unwrap_or("");
            let all = words(field_text);
            for name in &names {
                let mut fields: Vec<String> = Vec::new();
                // "`run`, `mode`, `node`, `hosts`, and for `run.finished` also `status`...":
                // the words after an event name belong to that event only.
                let marker = all.iter().position(|w| w.contains('.'));
                for (i, w) in all.iter().enumerate() {
                    let extra = marker.is_some_and(|m| i > m);
                    if w.contains('.') || (extra && name != &all[marker.unwrap_or(0)]) || fields.contains(w) {
                        continue;
                    }
                    fields.push(w.clone());
                }
                if name == "server.config" {
                    fields = vec!["config".to_string(), "sources".to_string()];
                }
                rows.push((name.clone(), level.clone(), fields));
            }
        }
        rows
    }

    #[test]
    fn p6_30_the_event_names_are_the_names_of_the_table() {
        let mut from_table: Vec<String> = table().into_iter().map(|(n, _, _)| n).collect();
        let mut from_code: Vec<String> = LogEvent::ALL_NAMES.iter().map(|n| (*n).to_string()).collect();
        from_table.sort();
        from_code.sort();
        assert_eq!(from_code, from_table);
        assert_eq!(from_code.len(), 49);
        let mut unique = from_code.clone();
        unique.dedup();
        assert_eq!(unique.len(), from_code.len(), "an event name occurs two times");
    }

    #[test]
    fn p6_30_each_variant_has_the_level_and_the_fields_of_the_table() {
        let rows = table();
        let samples = samples();
        assert_eq!(samples.len(), LogEvent::ALL_NAMES.len(), "one sample for each event");
        for event in &samples {
            let (_, level, fields) = rows
                .iter()
                .find(|(name, _, _)| name == event.name())
                .unwrap_or_else(|| panic!("{} is not in the table", event.name()));
            assert_eq!(event.level().name(), level, "{}", event.name());
            let mut got: Vec<String> = event.fields().iter().map(|(n, _)| (*n).to_string()).collect();
            let mut want = fields.clone();
            got.sort();
            want.sort();
            assert_eq!(got, want, "the fields of {}", event.name());
        }
    }

    /// 6.29: only the line `access.decision` names a person, in its field `subject`.
    #[test]
    fn p6_29_only_access_decision_has_the_field_subject() {
        for event in samples() {
            let has = event.fields().iter().any(|(n, _)| *n == "subject");
            assert_eq!(has, event.name() == "access.decision", "{}", event.name());
        }
    }

    #[test]
    fn p6_30_an_absent_optional_field_has_no_member() {
        let event = LogEvent::RunFinished {
            run: run(),
            mode: RunMode::Apply,
            node: Some(s("n")),
            hosts: 1,
            status: RunStatus::Passed,
            reason: None,
            run_hash: None,
        };
        let names: Vec<&str> = event.fields().iter().map(|(n, _)| *n).collect();
        assert_eq!(names, ["run", "mode", "node", "hosts", "status"]);
        let decision = LogEvent::AccessDecision {
            subject: s("u"),
            action: s("a"),
            resource: s("r"),
            match_: s("m"),
            decision: s("d"),
            cached: true,
        };
        assert!(decision.fields().iter().any(|(n, v)| *n == "match" && *v == Json::str("m")));
    }
}
