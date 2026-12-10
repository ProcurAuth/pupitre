// SPDX-License-Identifier: MIT OR Apache-2.0
//! Runs: the statuses and transitions of 4.36, the reasons of 4.28 and 4.22, the run
//! request of 4.3 with its strict reader (2.10), the run record of 4.35 with its canonical bytes
//! (2.9), and the two MAC inputs of 2.22. The module holds the bytes of the MAC inputs only. The
//! store computes the HMAC with the run key (2.27).

use std::collections::BTreeMap;
use std::fmt;

use crate::error::FieldError;
use crate::folder::model::{HostName, InventoryName, RelPath, VolumeId};
use crate::ids::RunId;
use crate::json::{self, Json, JsonError, Members, ReadLimits};
use crate::time::UtcMillis;

/// The deepest path that a record can hold: the top of the range of `limits.max_file_depth` (6.14).
const RECORD_PATH_DEPTH: usize = 16;
/// The most bytes of one run record (4.35). A record holds no file content.
pub const MAX_RECORD_BYTES: usize = 1 << 20;
/// The text before the canonical bytes of the immutable part (2.22).
pub const IMMUTABLE_MAC_PREFIX: &[u8] = b"pupitre run mac v1\n";
/// The text before the immutable MAC in the input of the state MAC (2.22).
pub const STATE_MAC_PREFIX: &[u8] = b"pupitre run state mac v1\n";

macro_rules! closed_enum {
    ($(#[$doc:meta])* $name:ident { $($(#[$vdoc:meta])* $variant:ident => $text:expr,)+ }) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum $name {
            $($(#[$vdoc])* $variant,)+
        }

        impl $name {
            /// The closed list, in the order of the specification.
            pub const ALL: &'static [$name] = &[$($name::$variant,)+];

            /// The name, as the specification writes it.
            pub fn name(self) -> &'static str {
                match self {
                    $($name::$variant => $text,)+
                }
            }

            /// The value of a name, or `None`.
            pub fn from_name(name: &str) -> Option<$name> {
                $name::ALL.iter().copied().find(|v| v.name() == name)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.name())
            }
        }
    };
}

closed_enum!(
    /// The mode of a run (4.2).
    RunMode {
        /// `check`: `--check --diff`.
        Check => "check",
        /// `apply`.
        Apply => "apply",
    }
);

closed_enum!(
    /// The status of a run (4.36).
    RunStatus {
        /// The run is inserted and waits for the runner node.
        Starting => "starting",
        /// The child runs.
        Running => "running",
        /// The run ended with no failure. Final.
        Passed => "passed",
        /// The run failed. Final.
        Failed => "failed",
        /// A person or the loss of the page stopped the run. Final.
        Canceled => "canceled",
        /// The runner node lost the run. Final.
        Lost => "lost",
    }
);

impl RunStatus {
    /// True for `starting` and `running`: a live run (4.6).
    pub fn is_live(self) -> bool {
        matches!(self, RunStatus::Starting | RunStatus::Running)
    }

    /// True for the statuses that never change (4.36).
    pub fn is_final(self) -> bool {
        !self.is_live()
    }

    /// True when the table of 4.36 permits the change from `self` to `next`. The table has 8
    /// rows. A change to the same status is not a row of the table.
    pub fn may_become(self, next: RunStatus) -> bool {
        use RunStatus::{Canceled, Failed, Lost, Passed, Running, Starting};
        matches!(
            (self, next),
            (Starting, Running | Failed | Canceled | Lost) | (Running, Passed | Failed | Canceled | Lost)
        )
    }
}

closed_enum!(
    /// The reason of a run record (4.28).
    RunReason {
        /// The child ended with another exit code than 0.
        ExitCode => "exit_code",
        /// An adopted child ended and a host has `failed` or `unreachable` above 0.
        HostFailed => "host_failed",
        /// An adopted child ended with no `stats` event.
        LostExit => "lost_exit",
        /// A check of the Run variables failed at the start (4.8).
        InvalidValues => "invalid_values",
        /// The analysis at the start found a refused file in the run copy.
        FileRefused => "file_refused",
        /// A host of the run has no pinned host key.
        HostKeyMissing => "host_key_missing",
        /// A task uses a module outside `playbooks.modules` (4.25).
        ModuleRefused => "module_refused",
        /// The runner node cannot open the sealed inputs (4.9).
        SealedUnreadable => "sealed_unreadable",
        /// The sealed inputs reached `runner.input_ttl` or are absent (4.9).
        InputsExpired => "inputs_expired",
        /// The vault password has fewer than 8 bytes (4.9).
        SecretTooShort => "secret_too_short",
        /// The run copy or the manifest cannot be written (4.8).
        SnapshotFailed => "snapshot_failed",
        /// A program of the run cannot start (4.21).
        SpawnFailed => "spawn_failed",
        /// A step of the sandbox fails (4.20).
        SandboxFailed => "sandbox_failed",
        /// The record has no valid MAC (4.8).
        RecordNotAuthentic => "record_not_authentic",
        /// The run reached `runner.run_timeout` (4.30).
        Timeout => "timeout",
        /// The relay stayed `detached` for `runner.signer_lost_grace` (4.24).
        SignerLost => "signer_lost",
        /// The runner node cannot find the child after a restart (4.31).
        ProcessGone => "process_gone",
        /// Another runner node held the run (4.32).
        NodeChanged => "node_changed",
    }
);

closed_enum!(
    /// The reason that the broker gives the client of a refusal or a failure (4.22).
    BrokerReason {
        /// The peer of the socket is not a process of the run.
        Peer => "peer",
        /// A refused message of the client.
        Request => "request",
        /// A host key that is not pinned, or a signature of the host that does not verify.
        HostKey => "host_key",
        /// The TCP connection, the key exchange or the channel failed.
        Connect => "connect",
        /// The host has no key exchange method of the list of the broker.
        Kex => "kex",
        /// The signer or the host refused the authentication.
        Auth => "auth",
        /// `runner.ssh_connect_timeout` passed.
        Timeout => "timeout",
        /// 2 x `runner.forks` sessions.
        Limit => "limit",
    }
);

closed_enum!(
    /// A key exchange method of the broker (4.22, item 8), in the order of the broker.
    KexMethod {
        /// The post-quantum method: ML-KEM-768 and X25519.
        Mlkem768X25519Sha256 => "mlkem768x25519-sha256",
        /// X25519.
        Curve25519Sha256 => "curve25519-sha256",
        /// X25519, with the name of libssh.
        Curve25519Sha256Libssh => "curve25519-sha256@libssh.org",
        /// ECDH with P-256.
        EcdhSha2Nistp256 => "ecdh-sha2-nistp256",
        /// ECDH with P-384.
        EcdhSha2Nistp384 => "ecdh-sha2-nistp384",
    }
);

impl KexMethod {
    /// True for the post-quantum method.
    pub fn is_post_quantum(self) -> bool {
        self == KexMethod::Mlkem768X25519Sha256
    }
}

closed_enum!(
    /// The type of a page key (4.4, 6.12 `runner.key_types`).
    KeyType {
        /// `ed25519`.
        Ed25519 => "ed25519",
        /// `ecdsa-p256`.
        EcdsaP256 => "ecdsa-p256",
        /// `ecdsa-p384`.
        EcdsaP384 => "ecdsa-p384",
        /// `rsa`.
        Rsa => "rsa",
    }
);

closed_enum!(
    /// The place where the page keeps the key (4.3, 11.6).
    Place {
        /// The key is in the page for this run only.
        Page => "page",
        /// The key is stored in the browser.
        ThisBrowser => "this browser",
        /// The key is stored on the server, encrypted.
        Server => "server",
    }
);

closed_enum!(
    /// The source of an Ansible option (10.17).
    OptionSource {
        /// The `ansible.cfg` of the folder.
        File => "file",
        /// A forced option, or `runner.forks` (4.12).
        Pupitre => "pupitre",
        /// The default of ansible-core.
        Default => "default",
    }
);

/// An error of a strict reader: the JSON text is not valid, or a member breaks its rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    /// The text is not valid JSON under 2.10.
    Json(JsonError),
    /// The text is valid JSON, and these members break their rules. The list has the item
    /// form of 5.4.
    Fields(Vec<FieldError>),
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ParseError::Json(e) => write!(f, "{e}"),
            ParseError::Fields(errors) => {
                let texts: Vec<String> = errors.iter().map(ToString::to_string).collect();
                f.write_str(&texts.join("; "))
            }
        }
    }
}

impl std::error::Error for ParseError {}

// ---------------------------------------------------------------------------------------------
// The closed object reader.

/// A reader of one closed object. Each `take` gives a typed member. Each fault goes to the
/// list of errors, and the reader goes on, so one read gives all the faults (4.4).
struct Obj<'a> {
    place: String,
    members: Members,
    errors: &'a mut Vec<FieldError>,
}

fn show(value: &Json) -> String {
    let mut text = String::from_utf8_lossy(&json::to_compact(value)).into_owned();
    if text.len() > 80 {
        let mut end = 80;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text.push_str("...");
    }
    text
}

impl<'a> Obj<'a> {
    fn open(value: &Json, place: &str, errors: &'a mut Vec<FieldError>) -> Option<Obj<'a>> {
        match Members::of(value) {
            Ok(members) => Some(Obj { place: place.to_string(), members, errors }),
            Err(_) => {
                errors.push(FieldError::new(place, format!("expected an object, found {}", show(value))));
                None
            }
        }
    }

    fn path(&self, name: &str) -> String {
        if self.place.is_empty() { name.to_string() } else { format!("{}.{name}", self.place) }
    }

    fn fail(&mut self, name: &str, expected: &str, found: &Json) {
        let path = self.path(name);
        self.errors.push(FieldError::new(path, format!("expected {expected}, found {}", show(found))));
    }

    fn missing(&mut self, name: &str, expected: &str) {
        let path = self.path(name);
        self.errors.push(FieldError::new(path, format!("expected {expected}, found no member")));
    }

    /// The raw member. A missing member of a necessary name is an error.
    fn raw(&mut self, name: &str, expected: &str, required: bool) -> Option<Json> {
        let value = self.members.take(name);
        if value.is_none() && required {
            self.missing(name, expected);
        }
        value
    }

    fn text(&mut self, name: &str, required: bool, min: usize, max: usize) -> Option<String> {
        let expected = format!("a text of {min} to {max} bytes");
        match self.raw(name, &expected, required)? {
            Json::Str(s) if (min..=max).contains(&s.len()) => Some(s),
            other => {
                self.fail(name, &expected, &other);
                None
            }
        }
    }

    fn flag(&mut self, name: &str, required: bool) -> Option<bool> {
        match self.raw(name, "a boolean", required)? {
            Json::Bool(b) => Some(b),
            other => {
                self.fail(name, "a boolean", &other);
                None
            }
        }
    }

    fn int(&mut self, name: &str, required: bool) -> Option<i64> {
        match self.raw(name, "an integer", required)? {
            Json::Int(n) => Some(n),
            other => {
                self.fail(name, "an integer", &other);
                None
            }
        }
    }

    fn count(&mut self, name: &str, required: bool) -> Option<u64> {
        match self.raw(name, "an integer of 0 or more", required)? {
            Json::Int(n) if n >= 0 => Some(n.unsigned_abs()),
            other => {
                self.fail(name, "an integer of 0 or more", &other);
                None
            }
        }
    }

    fn list(&mut self, name: &str, required: bool) -> Option<Vec<Json>> {
        match self.raw(name, "an array", required)? {
            Json::Arr(items) => Some(items),
            other => {
                self.fail(name, "an array", &other);
                None
            }
        }
    }

    fn object(&mut self, name: &str, required: bool) -> Option<Json> {
        match self.raw(name, "an object", required)? {
            value @ Json::Obj(_) => Some(value),
            other => {
                self.fail(name, "an object", &other);
                None
            }
        }
    }

    fn named<T>(&mut self, name: &str, required: bool, parse: impl Fn(&str) -> Option<T>, expected: &str) -> Option<T> {
        match self.raw(name, expected, required)? {
            Json::Str(s) => match parse(&s) {
                Some(v) => Some(v),
                None => {
                    self.fail(name, expected, &Json::Str(s));
                    None
                }
            },
            other => {
                self.fail(name, expected, &other);
                None
            }
        }
    }

    fn id<T, E>(
        &mut self,
        name: &str,
        required: bool,
        parse: impl Fn(&str) -> Result<T, E>,
        expected: &str,
    ) -> Option<T> {
        self.named(name, required, |s| parse(s).ok(), expected)
    }

    fn time(&mut self, name: &str, required: bool) -> Option<UtcMillis> {
        self.named(name, required, UtcMillis::parse, "a time of the form 2026-12-01T10:00:00.000Z")
    }

    /// Report each member that no `take` read.
    fn finish(self) {
        let place = self.place.clone();
        for name in self.members.finish() {
            let path = if place.is_empty() { name } else { format!("{place}.{name}") };
            self.errors.push(FieldError::new(path, "unknown member"));
        }
    }
}

fn is_hex(text: &str, len: usize) -> bool {
    text.len() == len && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn is_base64(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
}

/// The public key text of OpenSSH: the type, one space, the base64 key, and no comment (4.3).
fn is_openssh_public_key(text: &str) -> bool {
    let mut parts = text.split(' ');
    matches!((parts.next(), parts.next(), parts.next()), (Some(t), Some(k), None)
        if !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'@' | b'.')) && is_base64(k))
}

// ---------------------------------------------------------------------------------------------
// The run request.

/// One Run variable of a request or of a record: its name and its typed value (4.3, 4.35).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunVarValue {
    /// The name of the Run variable.
    pub name: String,
    /// The typed value. It is never `null` (2.10).
    pub value: Json,
}

impl RunVarValue {
    fn to_json(&self) -> Json {
        Json::object([("name", Json::str(&self.name)), ("value", self.value.clone())])
    }

    fn read(value: &Json, place: &str, errors: &mut Vec<FieldError>) -> Option<RunVarValue> {
        let mut o = Obj::open(value, place, errors)?;
        let name = o.text("name", true, 1, 255);
        let value = o.raw("value", "a value", true);
        o.finish();
        Some(RunVarValue { name: name?, value: value? })
    }
}

fn read_vars(items: Vec<Json>, place: &str, errors: &mut Vec<FieldError>) -> Vec<RunVarValue> {
    let mut out = Vec::new();
    for (i, item) in items.iter().enumerate() {
        if let Some(v) = RunVarValue::read(item, &format!("{place}[{i}]"), errors) {
            out.push(v);
        }
    }
    out
}

/// The public part of the page key in a run request (4.3, 5.21).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestKey {
    /// The type of the key.
    pub key_type: KeyType,
    /// The type and the base64 key of OpenSSH, with one space and no comment.
    pub public_key: String,
    /// The place of the key.
    pub place: Place,
}

/// The sealed inputs of a run request (4.9, 5.21, 11.11). The four members are base64 text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sealed {
    /// The id of the seal key that the page used.
    pub key_id: String,
    /// The ephemeral X25519 public key.
    pub epk: String,
    /// The nonce of AES-256-GCM.
    pub nonce: String,
    /// The cipher text.
    pub ciphertext: String,
}

/// The body of `POST /api/runs` (4.3, 5.21). The reader checks the shape and the types. The
/// checks of 4.4 that need the folder, the limits or the configuration are the work of the
/// server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunRequest {
    /// The name of the inventory.
    pub inventory: InventoryName,
    /// The path of the playbook.
    pub playbook: RelPath,
    /// The mode.
    pub mode: RunMode,
    /// The selected hosts, in order.
    pub hosts: Vec<HostName>,
    /// The values of the Run variables, in order.
    pub vars: Vec<RunVarValue>,
    /// The public part of the page key. Absent when no selected host uses SSH.
    pub key: Option<RequestKey>,
    /// The SHA-256 of the channel, as 64 lower-case hexadecimal characters.
    pub channel_hash: Option<String>,
    /// The sealed inputs. Absent when the pair needs no vault password.
    pub sealed: Option<Sealed>,
}

impl RunRequest {
    /// Read a request body with the strict reader of 2.10 and the members of 5.21. `max_bytes`
    /// is `server.max_request_bytes`. An unknown member, a repeated member and each type error
    /// give an error. The reader repairs nothing.
    pub fn parse(body: &[u8], max_bytes: usize) -> Result<RunRequest, ParseError> {
        let value = json::parse(body, ReadLimits::bytes(max_bytes)).map_err(ParseError::Json)?;
        let mut errors = Vec::new();
        let request = RunRequest::read(&value, &mut errors);
        match (request, errors.is_empty()) {
            (Some(r), true) => Ok(r),
            _ => Err(ParseError::Fields(errors)),
        }
    }

    fn read(value: &Json, errors: &mut Vec<FieldError>) -> Option<RunRequest> {
        let mut o = Obj::open(value, "", errors)?;
        let inventory = o.id("inventory", true, InventoryName::parse, "an inventory name (2.1)");
        let playbook = o.id("playbook", true, |s| RelPath::parse(s, RECORD_PATH_DEPTH), "a path (2.1)");
        let mode = o.named("mode", true, RunMode::from_name, "check or apply");
        let hosts_raw = o.list("hosts", true);
        let vars_raw = o.list("vars", true);
        let key_raw = o.object("key", false);
        let channel_hash = o.text("channel_hash", false, 0, 1024);
        let sealed_raw = o.object("sealed", false);
        o.finish();

        let mut hosts = Vec::new();
        for (i, item) in hosts_raw.unwrap_or_default().iter().enumerate() {
            match item.as_str().map(HostName::parse) {
                Some(Ok(h)) => hosts.push(h),
                _ => errors.push(FieldError::new(
                    format!("hosts[{i}]"),
                    format!("expected a host name (2.1), found {}", show(item)),
                )),
            }
        }
        let vars = read_vars(vars_raw.unwrap_or_default(), "vars", errors);
        let key = key_raw.and_then(|k| {
            let mut o = Obj::open(&k, "key", errors)?;
            let key_type = o.named("type", true, KeyType::from_name, "ed25519, ecdsa-p256, ecdsa-p384 or rsa");
            let public_key = o.text("public_key", true, 1, 2048);
            let place = o.named("place", true, Place::from_name, "page, this browser or server");
            o.finish();
            if let Some(p) = &public_key
                && !is_openssh_public_key(p)
            {
                errors.push(FieldError::new(
                    "key.public_key",
                    "expected the type and the base64 key of OpenSSH, with one space and no comment",
                ));
            }
            Some(RequestKey { key_type: key_type?, public_key: public_key?, place: place? })
        });
        if let Some(h) = &channel_hash
            && !is_hex(h, 64)
        {
            errors.push(FieldError::new("channel_hash", "expected 64 lower-case hexadecimal characters"));
        }
        let sealed = sealed_raw.and_then(|s| {
            let mut o = Obj::open(&s, "sealed", errors)?;
            let key_id = o.text("key_id", true, 1, 64);
            let epk = o.text("epk", true, 1, 4096);
            let nonce = o.text("nonce", true, 1, 4096);
            let ciphertext = o.text("ciphertext", true, 1, 16384);
            o.finish();
            for (name, v) in [("epk", &epk), ("nonce", &nonce), ("ciphertext", &ciphertext)] {
                if v.as_deref().is_some_and(|t| !is_base64(t)) {
                    errors.push(FieldError::new(format!("sealed.{name}"), "expected base64 text"));
                }
            }
            Some(Sealed { key_id: key_id?, epk: epk?, nonce: nonce?, ciphertext: ciphertext? })
        });
        Some(RunRequest {
            inventory: inventory?,
            playbook: playbook?,
            mode: mode?,
            hosts,
            vars,
            key,
            channel_hash,
            sealed,
        })
    }
}

// ---------------------------------------------------------------------------------------------
// The run record.

/// The key of a run, as the record keeps it (4.35).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordKey {
    /// The type of the key.
    pub key_type: KeyType,
    /// The type and the base64 key of OpenSSH, with one space and no comment.
    pub public_key: String,
    /// The fingerprint of the public key.
    pub fingerprint: String,
    /// The place of the key.
    pub place: Place,
}

/// One Ansible option in effect (4.35, 10.17).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOption {
    /// The section of `ansible.cfg`.
    pub section: String,
    /// The key.
    pub key: String,
    /// The value in effect, as text.
    pub value: String,
    /// The source of the value.
    pub source: OptionSource,
}

/// The versions that a run used (4.35).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Versions {
    /// The version of ansible-core.
    pub ansible: String,
    /// The version of Pupitre.
    pub pupitre: String,
    /// The hash of the callback plugin: the SHA-256 as 64 lower-case hexadecimal characters.
    pub callback: String,
    /// The value of `runner.sandbox`.
    pub sandbox: String,
}

/// The counts of the event `stats` for one host (4.25, 4.35).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HostStats {
    /// The tasks that changed the host.
    pub changed: u64,
    /// The failed tasks.
    pub failed: u64,
    /// The failures that the play ignored.
    pub ignored: u64,
    /// The tasks that passed with no change.
    pub ok: u64,
    /// The failures that a rescue block took.
    pub rescued: u64,
    /// The skipped tasks.
    pub skipped: u64,
    /// The unreachable results.
    pub unreachable: u64,
}

/// A run record (4.35). The immutable part is set at the creation. The state part changes with
/// the run. `mac` protects both parts (2.22).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunRecord {
    // Immutable part.
    /// The run id.
    pub id: RunId,
    /// The mode.
    pub mode: RunMode,
    /// The id of the volume.
    pub volume: VolumeId,
    /// The inventory name.
    pub inventory: InventoryName,
    /// The path of the playbook.
    pub playbook: RelPath,
    /// The path of the hosts file.
    pub inventory_path: RelPath,
    /// The selected hosts, in the order of the request.
    pub hosts: Vec<HostName>,
    /// The SSH user of each SSH host, by host name (4.13).
    pub users: BTreeMap<String, String>,
    /// The Run variables of the request, in order (4.14).
    pub vars: Vec<RunVarValue>,
    /// The display form of the command (4.16).
    pub command: String,
    /// The Ansible options in effect.
    pub options: Vec<RunOption>,
    /// The key of the run. Absent when no selected host uses SSH.
    pub key: Option<RecordKey>,
    /// The SHA-256 of the channel. Absent when no selected host uses SSH.
    pub channel_hash: Option<String>,
    /// True when the run had a vault password.
    pub vault: bool,
    /// The time of the creation.
    pub created_at: UtcMillis,
    /// The versions that the run used.
    pub versions: Versions,
    // State part.
    /// The status.
    pub status: RunStatus,
    /// The reason. Absent when 4.28 gives none.
    pub reason: Option<RunReason>,
    /// The run hash (4.17): `sha256:` and 64 lower-case hexadecimal characters.
    pub run_hash: Option<String>,
    /// The exit code, when known.
    pub exit_code: Option<i64>,
    /// The counts of the event `stats` for each host.
    pub stats: Option<BTreeMap<String, HostStats>>,
    /// The key exchange method of each SSH host that the broker reached, by host name.
    pub kex: Option<BTreeMap<String, KexMethod>>,
    /// The time when the status became `running`.
    pub started_at: Option<UtcMillis>,
    /// The time of the end of the run.
    pub finished_at: Option<UtcMillis>,
    /// The id of the runner node that started the run.
    pub node: Option<String>,
    /// `true` after the bound of 4.27. Absent else.
    pub output_truncated: Option<bool>,
    /// `true` after the bound of 4.27. Absent else.
    pub events_truncated: Option<bool>,
    // No part.
    /// The MAC text: 128 lower-case hexadecimal characters (2.22). `None` for a record that the
    /// store did not sign. A text of another length is kept, so the caller can refuse the
    /// record as not authentic.
    pub mac: Option<String>,
}

impl HostStats {
    fn to_json(self) -> Json {
        let n = |v: u64| Json::Int(i64::try_from(v).unwrap_or(json::MAX_SAFE_INTEGER).min(json::MAX_SAFE_INTEGER));
        Json::object([
            ("changed", n(self.changed)),
            ("failed", n(self.failed)),
            ("ignored", n(self.ignored)),
            ("ok", n(self.ok)),
            ("rescued", n(self.rescued)),
            ("skipped", n(self.skipped)),
            ("unreachable", n(self.unreachable)),
        ])
    }

    fn read(value: &Json, place: &str, errors: &mut Vec<FieldError>) -> Option<HostStats> {
        let mut o = Obj::open(value, place, errors)?;
        let s = HostStats {
            changed: o.count("changed", true)?,
            failed: o.count("failed", true)?,
            ignored: o.count("ignored", true)?,
            ok: o.count("ok", true)?,
            rescued: o.count("rescued", true)?,
            skipped: o.count("skipped", true)?,
            unreachable: o.count("unreachable", true)?,
        };
        o.finish();
        Some(s)
    }
}

impl RunRecord {
    /// The members of the immutable part, as one JSON object.
    fn immutable_json(&self) -> Json {
        let mut pairs: Vec<(&str, Json)> = vec![
            ("id", Json::str(self.id.to_string())),
            ("mode", Json::str(self.mode.name())),
            ("volume", Json::str(self.volume.as_str())),
            ("inventory", Json::str(self.inventory.as_str())),
            ("playbook", Json::str(self.playbook.as_str())),
            ("inventory_path", Json::str(self.inventory_path.as_str())),
            ("hosts", Json::Arr(self.hosts.iter().map(|h| Json::str(h.as_str())).collect())),
            ("users", Json::object(self.users.iter().map(|(h, u)| (h.as_str(), Json::str(u))))),
            ("vars", Json::Arr(self.vars.iter().map(RunVarValue::to_json).collect())),
            ("command", Json::str(&self.command)),
            (
                "options",
                Json::Arr(
                    self.options
                        .iter()
                        .map(|o| {
                            Json::object([
                                ("section", Json::str(&o.section)),
                                ("key", Json::str(&o.key)),
                                ("value", Json::str(&o.value)),
                                ("source", Json::str(o.source.name())),
                            ])
                        })
                        .collect(),
                ),
            ),
            ("vault", Json::Bool(self.vault)),
            ("created_at", Json::str(self.created_at.to_string())),
            (
                "versions",
                Json::object([
                    ("ansible", Json::str(&self.versions.ansible)),
                    ("pupitre", Json::str(&self.versions.pupitre)),
                    ("callback", Json::str(&self.versions.callback)),
                    ("sandbox", Json::str(&self.versions.sandbox)),
                ]),
            ),
        ];
        if let Some(k) = &self.key {
            pairs.push((
                "key",
                Json::object([
                    ("type", Json::str(k.key_type.name())),
                    ("public_key", Json::str(&k.public_key)),
                    ("fingerprint", Json::str(&k.fingerprint)),
                    ("place", Json::str(k.place.name())),
                ]),
            ));
        }
        if let Some(c) = &self.channel_hash {
            pairs.push(("channel_hash", Json::str(c)));
        }
        Json::object(pairs)
    }

    /// The members of the state part, as one JSON object.
    fn state_json(&self) -> Json {
        let mut pairs: Vec<(&str, Json)> = vec![("status", Json::str(self.status.name()))];
        if let Some(r) = self.reason {
            pairs.push(("reason", Json::str(r.name())));
        }
        if let Some(h) = &self.run_hash {
            pairs.push(("run_hash", Json::str(h)));
        }
        if let Some(c) = self.exit_code {
            pairs.push(("exit_code", Json::Int(c)));
        }
        if let Some(s) = &self.stats {
            pairs.push(("stats", Json::object(s.iter().map(|(h, v)| (h.as_str(), v.to_json())))));
        }
        if let Some(k) = &self.kex {
            pairs.push(("kex", Json::object(k.iter().map(|(h, m)| (h.as_str(), Json::str(m.name()))))));
        }
        if let Some(t) = self.started_at {
            pairs.push(("started_at", Json::str(t.to_string())));
        }
        if let Some(t) = self.finished_at {
            pairs.push(("finished_at", Json::str(t.to_string())));
        }
        if let Some(n) = &self.node {
            pairs.push(("node", Json::str(n)));
        }
        if let Some(b) = self.output_truncated {
            pairs.push(("output_truncated", Json::Bool(b)));
        }
        if let Some(b) = self.events_truncated {
            pairs.push(("events_truncated", Json::Bool(b)));
        }
        Json::object(pairs)
    }

    /// The record as one JSON object (4.35).
    pub fn to_json(&self) -> Json {
        let (Json::Obj(mut map), Json::Obj(state)) = (self.immutable_json(), self.state_json()) else {
            // Both functions build objects, so this arm never runs.
            return Json::Null;
        };
        map.extend(state);
        if let Some(m) = &self.mac {
            map.insert("mac".to_string(), Json::str(m));
        }
        Json::Obj(map)
    }

    /// The canonical bytes of the record (2.9).
    pub fn canonical_bytes(&self) -> Vec<u8> {
        json::to_canonical(&self.to_json())
    }

    /// The input of the immutable MAC (2.22): the bytes `pupitre run mac v1`, U+000A, and the
    /// canonical bytes of the object of the immutable members. The member `mac` is not in it.
    pub fn immutable_mac_input(&self) -> Vec<u8> {
        let mut out = IMMUTABLE_MAC_PREFIX.to_vec();
        out.extend(json::to_canonical(&self.immutable_json()));
        out
    }

    /// The input of the state MAC (2.22): the bytes `pupitre run state mac v1`, U+000A, the
    /// immutable MAC as text, U+000A, and the canonical bytes of the object of the state
    /// members. The member `mac` is not in it.
    pub fn state_mac_input(&self, immutable_mac: &str) -> Vec<u8> {
        let mut out = STATE_MAC_PREFIX.to_vec();
        out.extend(immutable_mac.as_bytes());
        out.push(b'\n');
        out.extend(json::to_canonical(&self.state_json()));
        out
    }

    /// The two MACs of the member `mac`: 64 hexadecimal characters each. `None` when the record
    /// has no `mac`, or a `mac` of another form (2.22).
    pub fn mac_parts(&self) -> Option<(&str, &str)> {
        let mac = self.mac.as_deref()?;
        (is_hex(mac, 128)).then(|| mac.split_at(64))
    }

    /// Read the canonical bytes of a record. The reader is strict (2.10). It refuses a
    /// member that 4.35 does not name, a missing member, a bad type, and bytes that are not
    /// the canonical bytes of their value (2.9).
    pub fn parse(bytes: &[u8]) -> Result<RunRecord, ParseError> {
        let value = json::parse(bytes, ReadLimits::bytes(MAX_RECORD_BYTES)).map_err(ParseError::Json)?;
        if let Some(offset) = json::canonical_difference(bytes, &value) {
            return Err(ParseError::Json(JsonError { offset, reason: "the bytes are not the canonical form" }));
        }
        let mut errors = Vec::new();
        let record = RunRecord::read(&value, &mut errors);
        match (record, errors.is_empty()) {
            (Some(r), true) => Ok(r),
            _ => Err(ParseError::Fields(errors)),
        }
    }

    fn read(value: &Json, errors: &mut Vec<FieldError>) -> Option<RunRecord> {
        let mut o = Obj::open(value, "", errors)?;
        let id = o.id("id", true, RunId::parse, "a run id (2.1)");
        let mode = o.named("mode", true, RunMode::from_name, "check or apply");
        let volume = o.id("volume", true, VolumeId::parse, "a volume id (2.1)");
        let inventory = o.id("inventory", true, InventoryName::parse, "an inventory name (2.1)");
        let playbook = o.id("playbook", true, |s| RelPath::parse(s, RECORD_PATH_DEPTH), "a path (2.1)");
        let inventory_path = o.id("inventory_path", true, |s| RelPath::parse(s, RECORD_PATH_DEPTH), "a path (2.1)");
        let hosts_raw = o.list("hosts", true);
        let users_raw = o.object("users", true);
        let vars_raw = o.list("vars", true);
        let command = o.text("command", true, 0, MAX_RECORD_BYTES);
        let options_raw = o.list("options", true);
        let key_raw = o.object("key", false);
        let channel_hash = o.text("channel_hash", false, 64, 64);
        let vault = o.flag("vault", true);
        let created_at = o.time("created_at", true);
        let versions_raw = o.object("versions", true);
        let status = o.named("status", true, RunStatus::from_name, "a status of 4.36");
        let reason = o.named("reason", false, RunReason::from_name, "a reason of 4.28");
        let run_hash = o.text("run_hash", false, 71, 71);
        let exit_code = o.int("exit_code", false);
        let stats_raw = o.object("stats", false);
        let kex_raw = o.object("kex", false);
        let started_at = o.time("started_at", false);
        let finished_at = o.time("finished_at", false);
        let node = o.text("node", false, 1, 256);
        let output_truncated = o.flag("output_truncated", false);
        let events_truncated = o.flag("events_truncated", false);
        let mac = o.text("mac", false, 0, 1024);
        o.finish();
        // The strict forms of 4.35: a hash is hexadecimal text, a flag is `true` or absent, `kex` is absent
        // while it has no entry.
        let channel_hash = channel_hash.filter(|h| {
            let ok = is_hex(h, 64);
            if !ok {
                errors.push(FieldError::new("channel_hash", "expected 64 lower-case hexadecimal characters"));
            }
            ok
        });
        let run_hash = run_hash.filter(|h| {
            let ok = h.strip_prefix("sha256:").is_some_and(|hex| is_hex(hex, 64));
            if !ok {
                errors.push(FieldError::new("run_hash", "expected sha256: and 64 lower-case hexadecimal characters"));
            }
            ok
        });
        let mut only_true = |name: &str, flag: Option<bool>| {
            if flag == Some(false) {
                errors.push(FieldError::new(name, "expected true, or no member"));
            }
            flag.filter(|f| *f)
        };
        let output_truncated = only_true("output_truncated", output_truncated);
        let events_truncated = only_true("events_truncated", events_truncated);
        if matches!(&kex_raw, Some(Json::Obj(map)) if map.is_empty()) {
            errors.push(FieldError::new("kex", "expected a member for each host, or no member"));
        }

        let mut hosts = Vec::new();
        for (i, item) in hosts_raw.unwrap_or_default().iter().enumerate() {
            match item.as_str().map(HostName::parse) {
                Some(Ok(h)) => hosts.push(h),
                _ => errors.push(FieldError::new(
                    format!("hosts[{i}]"),
                    format!("expected a host name (2.1), found {}", show(item)),
                )),
            }
        }
        let mut users = BTreeMap::new();
        if let Some(Json::Obj(map)) = users_raw {
            for (host, user) in map {
                match user {
                    Json::Str(u) if !u.is_empty() => {
                        users.insert(host, u);
                    }
                    other => errors.push(FieldError::new(
                        format!("users.{host}"),
                        format!("expected a text of 1 byte or more, found {}", show(&other)),
                    )),
                }
            }
        }
        let vars = read_vars(vars_raw.unwrap_or_default(), "vars", errors);
        let mut options = Vec::new();
        for (i, item) in options_raw.unwrap_or_default().iter().enumerate() {
            let place = format!("options[{i}]");
            if let Some(mut o) = Obj::open(item, &place, errors) {
                let section = o.text("section", true, 1, 255);
                let key = o.text("key", true, 1, 255);
                let value = o.text("value", true, 0, 65536);
                let source = o.named("source", true, OptionSource::from_name, "file, pupitre or default");
                o.finish();
                if let (Some(section), Some(key), Some(value), Some(source)) = (section, key, value, source) {
                    options.push(RunOption { section, key, value, source });
                }
            }
        }
        let key = key_raw.and_then(|k| {
            let mut o = Obj::open(&k, "key", errors)?;
            let key_type = o.named("type", true, KeyType::from_name, "ed25519, ecdsa-p256, ecdsa-p384 or rsa");
            let public_key = o.text("public_key", true, 1, 2048);
            let fingerprint = o.text("fingerprint", true, 1, 128);
            let place = o.named("place", true, Place::from_name, "page, this browser or server");
            o.finish();
            Some(RecordKey { key_type: key_type?, public_key: public_key?, fingerprint: fingerprint?, place: place? })
        });
        let versions = versions_raw.and_then(|v| {
            let mut o = Obj::open(&v, "versions", errors)?;
            let ansible = o.text("ansible", true, 1, 64);
            let pupitre = o.text("pupitre", true, 1, 64);
            let callback = o.text("callback", true, 64, 64);
            let sandbox = o.text("sandbox", true, 1, 16);
            o.finish();
            Some(Versions { ansible: ansible?, pupitre: pupitre?, callback: callback?, sandbox: sandbox? })
        });
        let stats = stats_raw.map(|s| {
            let mut out = BTreeMap::new();
            if let Json::Obj(map) = s {
                for (host, v) in map {
                    if let Some(h) = HostStats::read(&v, &format!("stats.{host}"), errors) {
                        out.insert(host, h);
                    }
                }
            }
            out
        });
        let kex = kex_raw.map(|k| {
            let mut out = BTreeMap::new();
            if let Json::Obj(map) = k {
                for (host, v) in map {
                    match v.as_str().and_then(KexMethod::from_name) {
                        Some(m) => {
                            out.insert(host, m);
                        }
                        None => errors.push(FieldError::new(
                            format!("kex.{host}"),
                            format!("expected a method of 4.22, found {}", show(&v)),
                        )),
                    }
                }
            }
            out
        });
        Some(RunRecord {
            id: id?,
            mode: mode?,
            volume: volume?,
            inventory: inventory?,
            playbook: playbook?,
            inventory_path: inventory_path?,
            hosts,
            users,
            vars,
            command: command?,
            options,
            key,
            channel_hash,
            vault: vault?,
            created_at: created_at?,
            versions: versions?,
            status: status?,
            reason,
            run_hash,
            exit_code,
            stats,
            kex,
            started_at,
            finished_at,
            node,
            output_truncated,
            events_truncated,
            mac,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p4_36_each_status_change_follows_the_table() {
        use RunStatus::*;
        let allowed = [
            (Starting, Running),
            (Starting, Failed),
            (Starting, Canceled),
            (Starting, Lost),
            (Running, Passed),
            (Running, Failed),
            (Running, Canceled),
            (Running, Lost),
        ];
        for from in RunStatus::ALL {
            for to in RunStatus::ALL {
                assert_eq!(from.may_become(*to), allowed.contains(&(*from, *to)), "{from} -> {to}");
            }
        }
        assert!(Starting.is_live() && Running.is_live());
        assert!(Passed.is_final() && Failed.is_final() && Canceled.is_final() && Lost.is_final());
    }

    #[test]
    fn p4_28_the_reasons_have_their_names() {
        assert_eq!(RunReason::ALL.len(), 18);
        for r in RunReason::ALL {
            assert_eq!(RunReason::from_name(r.name()), Some(*r));
        }
        assert_eq!(RunReason::from_name("kex"), None, "kex is a reason of the broker, not of a run");
        let broker: Vec<&str> = BrokerReason::ALL.iter().map(|r| r.name()).collect();
        assert_eq!(broker, ["peer", "request", "host_key", "connect", "kex", "auth", "timeout", "limit"]);
    }

    #[test]
    fn p4_22_the_kex_methods_are_the_closed_list() {
        let names: Vec<&str> = KexMethod::ALL.iter().map(|m| m.name()).collect();
        assert_eq!(
            names,
            [
                "mlkem768x25519-sha256",
                "curve25519-sha256",
                "curve25519-sha256@libssh.org",
                "ecdh-sha2-nistp256",
                "ecdh-sha2-nistp384"
            ]
        );
        assert!(KexMethod::Mlkem768X25519Sha256.is_post_quantum());
        assert!(!KexMethod::Curve25519Sha256.is_post_quantum());
        assert_eq!(KexMethod::from_name("sntrup761x25519-sha512"), None);
    }

    fn request_text() -> String {
        r#"{
  "inventory": "production",
  "playbook": "playbooks/site.yml",
  "mode": "apply",
  "hosts": ["web-01", "db-01"],
  "vars": [{"name": "app_port", "value": 8080}, {"name": "app_name", "value": "demo"}],
  "key": {"type": "ed25519", "public_key": "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIA", "place": "page"},
  "channel_hash": "0000000000000000000000000000000000000000000000000000000000000000",
  "sealed": {"key_id": "k1", "epk": "AAAA", "nonce": "BBBB", "ciphertext": "CCCC"}
}"#
        .to_string()
    }

    fn parse(text: &str) -> Result<RunRequest, ParseError> {
        RunRequest::parse(text.as_bytes(), 1 << 20)
    }

    #[test]
    fn p4_3_the_request_reader_reads_a_valid_body() {
        let r = parse(&request_text()).unwrap();
        assert_eq!(r.mode, RunMode::Apply);
        assert_eq!(r.hosts.len(), 2);
        assert_eq!(r.vars[0], RunVarValue { name: "app_port".into(), value: Json::Int(8080) });
        assert_eq!(r.key.as_ref().unwrap().place, Place::Page);
        assert!(r.sealed.is_some());
        let minimal = r#"{"inventory":"a","playbook":"p.yml","mode":"check","hosts":["h1"],"vars":[]}"#;
        let r = parse(minimal).unwrap();
        assert!(r.key.is_none() && r.channel_hash.is_none() && r.sealed.is_none());
    }

    fn fields(r: Result<RunRequest, ParseError>) -> Vec<String> {
        match r {
            Err(ParseError::Fields(f)) => f.iter().map(|e| e.path.clone()).collect(),
            other => panic!("expected a field error, got {other:?}"),
        }
    }

    #[test]
    fn p4_3_the_request_reader_refuses_an_unknown_member() {
        let text = request_text().replace("\"mode\"", "\"extra\": 1, \"mode\"");
        assert_eq!(fields(parse(&text)), ["extra"]);
        let text = request_text().replace("\"epk\"", "\"surplus\": \"A\", \"epk\"");
        assert_eq!(fields(parse(&text)), ["sealed.surplus"]);
        let text = request_text().replace("\"value\": 8080", "\"value\": 8080, \"x\": 1");
        assert_eq!(fields(parse(&text)), ["vars[0].x"]);
    }

    #[test]
    fn p4_3_the_request_reader_refuses_a_duplicate_member() {
        let text = request_text().replace("\"mode\": \"apply\",", "\"mode\": \"apply\", \"mode\": \"check\",");
        assert!(matches!(parse(&text), Err(ParseError::Json(e)) if e.reason == "a member name occurs two times"));
    }

    #[test]
    fn p4_3_the_request_reader_refuses_each_type_error() {
        let cases: &[(&str, &str, &str)] = &[
            ("\"inventory\": \"production\"", "\"inventory\": 3", "inventory"),
            ("\"inventory\": \"production\"", "\"inventory\": \".x\"", "inventory"),
            ("\"playbook\": \"playbooks/site.yml\"", "\"playbook\": \"/a\"", "playbook"),
            ("\"mode\": \"apply\"", "\"mode\": \"Apply\"", "mode"),
            ("\"mode\": \"apply\"", "\"mode\": true", "mode"),
            ("\"hosts\": [\"web-01\", \"db-01\"]", "\"hosts\": \"web-01\"", "hosts"),
            ("\"hosts\": [\"web-01\", \"db-01\"]", "\"hosts\": [\"web-01\", 4]", "hosts[1]"),
            ("\"hosts\": [\"web-01\", \"db-01\"]", "\"hosts\": [\"all\"]", "hosts[0]"),
            (
                "\"vars\": [{\"name\": \"app_port\", \"value\": 8080},",
                "\"vars\": [{\"name\": 1, \"value\": 8080},",
                "vars[0].name",
            ),
            ("\"vars\": [{\"name\": \"app_port\", \"value\": 8080},", "\"vars\": [{\"value\": 8080},", "vars[0].name"),
            ("\"vars\": [{\"name\": \"app_port\", \"value\": 8080},", "\"vars\": [7,", "vars[0]"),
            ("\"type\": \"ed25519\"", "\"type\": \"dsa\"", "key.type"),
            ("\"place\": \"page\"", "\"place\": \"server \"", "key.place"),
            ("ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIA\"", "ssh-ed25519 AAAA comment\"", "key.public_key"),
            ("\"public_key\": \"ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIA\"", "\"public_key\": 5", "key.public_key"),
            (
                "\"channel_hash\": \"0000000000000000000000000000000000000000000000000000000000000000\"",
                "\"channel_hash\": \"ABCD\"",
                "channel_hash",
            ),
            (
                "\"channel_hash\": \"0000000000000000000000000000000000000000000000000000000000000000\"",
                "\"channel_hash\": 0",
                "channel_hash",
            ),
            ("\"key_id\": \"k1\"", "\"key_id\": \"\"", "sealed.key_id"),
            ("\"nonce\": \"BBBB\"", "\"nonce\": \"B B\"", "sealed.nonce"),
            ("\"ciphertext\": \"CCCC\"", "\"ciphertext\": 1", "sealed.ciphertext"),
        ];
        for (from, to, path) in cases {
            let text = request_text().replace(from, to);
            assert_ne!(text, request_text(), "the case {from} did not apply");
            assert_eq!(fields(parse(&text)), [*path], "{to}");
        }
        for member in ["inventory", "playbook", "mode", "hosts", "vars"] {
            let mut value = json::parse(request_text().as_bytes(), ReadLimits::bytes(1 << 20)).unwrap();
            if let Json::Obj(map) = &mut value {
                map.remove(member);
            }
            let text = String::from_utf8(json::to_compact(&value)).unwrap();
            assert_eq!(fields(parse(&text)), [member]);
        }
        assert!(matches!(parse("[]"), Err(ParseError::Fields(_))));
        assert!(matches!(parse("{\"inventory\": null}"), Err(ParseError::Json(_))));
        assert!(matches!(RunRequest::parse(b"{}", 1), Err(ParseError::Json(_))));
    }

    #[test]
    fn p4_3_the_request_reader_reports_all_faults_in_one_pass() {
        let text = request_text()
            .replace("\"mode\": \"apply\"", "\"mode\": 1")
            .replace("\"inventory\": \"production\"", "\"inventory\": 2");
        assert_eq!(fields(parse(&text)), ["inventory", "mode"]);
    }

    fn sample_record() -> RunRecord {
        let mut users = BTreeMap::new();
        users.insert("web-01".to_string(), "deploy".to_string());
        let mut kex = BTreeMap::new();
        kex.insert("web-01".to_string(), KexMethod::Mlkem768X25519Sha256);
        let mut stats = BTreeMap::new();
        stats.insert("web-01".to_string(), HostStats { changed: 1, ok: 4, ..HostStats::default() });
        RunRecord {
            id: RunId::parse("0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1a42").unwrap(),
            mode: RunMode::Check,
            volume: VolumeId::parse("ops").unwrap(),
            inventory: InventoryName::parse("production").unwrap(),
            playbook: RelPath::parse("playbooks/site.yml", 12).unwrap(),
            inventory_path: RelPath::parse("inventories/production/hosts.yml", 12).unwrap(),
            hosts: vec![HostName::parse("web-01").unwrap()],
            users,
            vars: vec![RunVarValue { name: "delta".into(), value: Json::Int(-3) }],
            command: "ansible-playbook --check --diff \\\n  playbooks/site.yml".into(),
            options: vec![RunOption {
                section: "defaults".into(),
                key: "forks".into(),
                value: "5".into(),
                source: OptionSource::Pupitre,
            }],
            key: Some(RecordKey {
                key_type: KeyType::Ed25519,
                public_key: "ssh-ed25519 AAAA".into(),
                fingerprint: "SHA256:abc".into(),
                place: Place::ThisBrowser,
            }),
            channel_hash: Some("a".repeat(64)),
            vault: false,
            created_at: UtcMillis::parse("2026-12-01T10:00:00.000Z").unwrap(),
            versions: Versions {
                ansible: "2.19.4".into(),
                pupitre: "0.1.1".into(),
                callback: "b".repeat(64),
                sandbox: "landlock".into(),
            },
            status: RunStatus::Failed,
            reason: Some(RunReason::HostFailed),
            run_hash: Some(format!("sha256:{}", "c".repeat(64))),
            exit_code: Some(2),
            stats: Some(stats),
            kex: Some(kex),
            started_at: Some(UtcMillis::parse("2026-12-01T10:00:01.000Z").unwrap()),
            finished_at: Some(UtcMillis::parse("2026-12-01T10:00:09.500Z").unwrap()),
            node: Some("node-1".into()),
            output_truncated: Some(true),
            events_truncated: None,
            mac: None,
        }
    }

    #[test]
    fn p2_9_a_record_reads_back_from_its_canonical_bytes() {
        let record = sample_record();
        let bytes = record.canonical_bytes();
        assert_eq!(RunRecord::parse(&bytes).unwrap(), record);
        let mut signed = record;
        signed.mac = Some(format!("{}{}", "1".repeat(64), "2".repeat(64)));
        let bytes = signed.canonical_bytes();
        let back = RunRecord::parse(&bytes).unwrap();
        assert_eq!(back.mac_parts(), Some(("1".repeat(64).as_str(), "2".repeat(64).as_str())));
        let mut short = back;
        short.mac = Some("abc".into());
        assert_eq!(RunRecord::parse(&short.canonical_bytes()).unwrap().mac_parts(), None);
    }

    /// 4.35: the strict reader refuses a hash that is not hexadecimal, a truncation flag that is `false`, and
    /// a `kex` object with no entry. Each of these forms has no meaning in the table.
    #[test]
    fn p4_35_the_record_reader_refuses_the_loose_forms() {
        let refused = |change: &dyn Fn(&mut RunRecord), path: &str| {
            let mut record = sample_record();
            change(&mut record);
            match RunRecord::parse(&record.canonical_bytes()) {
                Err(ParseError::Fields(f)) => assert_eq!(f[0].path, path),
                other => panic!("{path}: {other:?}"),
            }
        };
        refused(&|r| r.channel_hash = Some("z".repeat(64)), "channel_hash");
        refused(&|r| r.run_hash = Some(format!("sha256:{}", "g".repeat(64))), "run_hash");
        refused(&|r| r.run_hash = Some(format!("md5:{}", "c".repeat(64))), "run_hash");
        refused(&|r| r.output_truncated = Some(false), "output_truncated");
        refused(&|r| r.events_truncated = Some(false), "events_truncated");
        refused(&|r| r.kex = Some(BTreeMap::new()), "kex");
        // The strict forms still read: the flag `true`, a hash in the form of 4.17.
        assert!(RunRecord::parse(&sample_record().canonical_bytes()).is_ok());
    }

    #[test]
    fn p4_35_the_record_reader_refuses_a_member_outside_the_table() {
        let bytes = sample_record().canonical_bytes();
        let text = String::from_utf8(bytes).unwrap().replace("  \"mode\"", "  \"author\": \"x\",\n  \"mode\"");
        let value = json::parse(text.as_bytes(), ReadLimits::bytes(1 << 20)).unwrap();
        let canonical = json::to_canonical(&value);
        match RunRecord::parse(&canonical) {
            Err(ParseError::Fields(f)) => assert_eq!(f[0].path, "author"),
            other => panic!("{other:?}"),
        }
        let compact = json::to_compact(&value);
        assert!(
            matches!(RunRecord::parse(&compact), Err(ParseError::Json(e)) if e.reason == "the bytes are not the canonical form")
        );
    }

    #[test]
    fn p2_22_the_mac_inputs_hold_no_mac_and_depend_on_the_right_part() {
        let mut a = sample_record();
        let immutable = a.immutable_mac_input();
        let state = a.state_mac_input("m");
        a.mac = Some("z".repeat(128));
        assert_eq!(a.immutable_mac_input(), immutable);
        assert_eq!(a.state_mac_input("m"), state);
        a.status = RunStatus::Passed;
        assert_eq!(a.immutable_mac_input(), immutable, "the state does not change the immutable input");
        assert_ne!(a.state_mac_input("m"), state);
        assert_ne!(a.state_mac_input("n"), a.state_mac_input("m"));
        let mut b = sample_record();
        b.command.push('x');
        assert_ne!(b.immutable_mac_input(), immutable);
        assert_eq!(b.state_mac_input("m"), state, "the immutable part does not change the state input");
        assert!(immutable.starts_with(IMMUTABLE_MAC_PREFIX));
        assert!(state.starts_with(STATE_MAC_PREFIX));
    }
}
