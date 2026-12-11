// SPDX-License-Identifier: MIT OR Apache-2.0
//! The types of the two store contracts (2.11 to 2.31): the error of a store call,
//! the rows and the marks. The traits are in `store.rs`.

use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

use pupitre_core::edit::EditError;
use pupitre_core::etag::Etag;
use pupitre_core::folder::model::{HostName, RelPath, StoredKeyName};
use pupitre_core::ids::RunId;
use pupitre_core::json::Json;
use pupitre_core::run::{KeyType, RunStatus};
use pupitre_core::time::UtcMillis;

/// One host that holds a lock key that a new run needs (4.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostBusy {
    /// The host name of the new run that conflicts.
    pub host: String,
    /// The id of the live run that holds the key.
    pub run: RunId,
}

/// The error of a store call. The text of an error never holds a file content, a key or a
/// secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    /// The key, the run, the secret or the version does not exist.
    NotFound,
    /// The precondition failed. `current` is the current etag of a file, when it has one.
    Conflict {
        /// The current etag of the file.
        current: Option<Etag>,
    },
    /// A create of a key with a current document.
    AlreadyExists,
    /// A folder of the store is locked by another process.
    Locked {
        /// The path of the folder.
        path: String,
    },
    /// The store did not answer, or an I/O call failed. The text names the cause, never a
    /// value of a file or a secret.
    Unavailable(String),
    /// The stored bytes break the format of the store. The text names the place.
    Corrupt(String),
    /// A count or a size is above a limit of 2.30 (`limit_exceeded`).
    LimitExceeded {
        /// The key of the limit, for example `limits.max_stored_keys`.
        limit: &'static str,
        /// The value of the limit.
        max: u64,
    },
    /// The folder or the SQLite file is above a limit (`store_over_limit`, 2.17, 2.18, 2.30).
    StoreOverLimit,
    /// A fenced write of a runner that does not hold the lease, or a renew that failed (2.21).
    Lost,
    /// `update_run` with a status change that 4.36 does not permit (2.22).
    BadTransition {
        /// The stored status.
        from: RunStatus,
        /// The refused status.
        to: RunStatus,
    },
    /// A hold conflict at `create_run` (`host_busy`, 4.5). It names each host and the run.
    HostBusy {
        /// The hosts and the runs that hold them.
        hosts: Vec<HostBusy>,
    },
    /// The cap of live runs at `create_run` (`runner_busy`, 4.6).
    RunnerBusy {
        /// The value of `runner.max_parallel`.
        limit: u32,
    },
    /// A value edit that failed (2.13). The error holds the current value and etag for a conflict.
    Edit(EditError),
    /// A write whose text breaks 2.4 or 2.5 (`invalid_file`).
    InvalidFile(String),
    /// A call that the profile does not support, for example `import_volume` on the profile
    /// `volume` (2.29).
    Unsupported(&'static str),
    /// `storage.secret_key` does not match the key check of the store (2.27).
    KeyMismatch,
    /// A write of a file with `storage.read_only = true` (2.32). It comes before any I/O. It is not retryable.
    ReadOnly,
    /// The store has an earlier schema (2.28). The message says to make a new store.
    SchemaOlder {
        /// The version that the store has.
        found: u32,
        /// The version of this binary.
        expected: u32,
    },
    /// The store is newer than this binary (2.28).
    SchemaNewer {
        /// The version that the store has.
        found: u32,
        /// The version of this binary.
        expected: u32,
    },
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::NotFound => f.write_str("not found"),
            StoreError::Conflict { current: Some(e) } => write!(f, "conflict: the current etag is {e}"),
            StoreError::Conflict { current: None } => f.write_str("conflict"),
            StoreError::AlreadyExists => f.write_str("already exists"),
            StoreError::Locked { path } => write!(f, "the folder {path} is locked by another process"),
            StoreError::Unavailable(cause) => write!(f, "the store is not available: {cause}"),
            StoreError::Corrupt(place) => write!(f, "the store has bytes that break its format: {place}"),
            StoreError::LimitExceeded { limit, max } => write!(f, "{limit}: expected at most {max}"),
            StoreError::StoreOverLimit => f.write_str("the store is above a limit"),
            StoreError::Lost => f.write_str("the runner does not hold the lease"),
            StoreError::BadTransition { from, to } => {
                write!(f, "runs.status: the change from {from} to {to} is not a change of 4.36")
            }
            StoreError::HostBusy { hosts } => {
                let names: Vec<&str> = hosts.iter().map(|h| h.host.as_str()).collect();
                write!(f, "host_busy: {}", names.join(", "))
            }
            StoreError::RunnerBusy { limit } => write!(f, "runner_busy: runner.max_parallel is {limit}"),
            StoreError::Edit(e) => write!(f, "{e}"),
            StoreError::InvalidFile(reason) => write!(f, "invalid_file: {reason}"),
            StoreError::Unsupported(what) => write!(f, "not supported: {what}"),
            StoreError::ReadOnly => f.write_str("The store is read-only."),
            StoreError::KeyMismatch => f.write_str("storage.secret_key does not match the key of the store"),
            StoreError::SchemaOlder { found, expected } => {
                write!(f, "the store has the schema {found} and this binary needs {expected}: make a new store")
            }
            StoreError::SchemaNewer { found, expected } => {
                write!(f, "the store is newer than this binary: schema {found}, expected {expected}")
            }
        }
    }
}

impl std::error::Error for StoreError {}

impl From<EditError> for StoreError {
    fn from(e: EditError) -> StoreError {
        StoreError::Edit(e)
    }
}

/// The signature of a file: the device, the inode, the size and the two times (2.17).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileSig {
    /// The device.
    pub dev: u64,
    /// The inode.
    pub ino: u64,
    /// The size in bytes.
    pub size: u64,
    /// The modification time in nanoseconds.
    pub mtime_ns: i128,
    /// The change time in nanoseconds.
    pub ctime_ns: i128,
}

/// The marks of a state of the files (2.11). `poll` gives the files that changed since them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Marks {
    /// Profile `volume`: the signature of each file at the last rescan (2.17).
    Volume(BTreeMap<RelPath, FileSig>),
    /// Profile `postgres`: the last change number (2.19).
    Postgres {
        /// The highest `change_seq` that the poll saw.
        change_seq: i64,
    },
}

/// One current file with its etag and its version number (2.8, 2.15).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredFile {
    /// The path.
    pub path: RelPath,
    /// The raw bytes.
    pub bytes: Vec<u8>,
    /// The etag: the SHA-256 of the bytes (2.8).
    pub etag: Etag,
    /// The number of the head version. `0` when the path has no version yet (2.15).
    pub version: u64,
}

/// Why the store did not read a file (2.7). The model lists such a file in red.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RejectReason {
    /// A symbolic link, a device or another file that is not a regular file.
    NotRegular,
    /// A regular file with a link count above 1.
    LinkCount,
    /// A file above `limits.max_file_bytes`.
    TooLarge,
    /// A name outside 2.1.
    BadName,
    /// A path with more than `limits.max_file_depth` segments.
    TooDeep,
}

/// A file that the store did not read, with the reason (2.7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rejected {
    /// The path as a text. A name outside 2.1 stays a text.
    pub path: String,
    /// The reason.
    pub reason: RejectReason,
}

/// The result of `load` (2.11): each current file, the files that the store rejected, the marks
/// of this state and the revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loaded {
    /// The current files, in the byte order of their paths.
    pub files: Vec<StoredFile>,
    /// The files that the store did not read.
    pub rejected: Vec<Rejected>,
    /// The marks of this state.
    pub marks: Marks,
    /// The revision of the volume (2.17, 2.19).
    pub revision: u64,
}

/// The result of `poll` (2.11): the changes since the marks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Changes {
    /// The files that are new or changed.
    pub changed: Vec<StoredFile>,
    /// The paths that were removed.
    pub removed: Vec<RelPath>,
    /// The files that the store did not read.
    pub rejected: Vec<Rejected>,
    /// The marks after the poll.
    pub marks: Marks,
    /// The revision of the volume.
    pub revision: u64,
}

/// The precondition of a write (2.12, 5.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Precondition {
    /// `If-Match`: the current file has this etag.
    Etag(Etag),
    /// `If-None-Match: *`: the path has no file.
    Create,
}

/// The kind of a version (2.15).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VersionKind {
    /// The first version of a new file.
    Create,
    /// A whole-file write.
    Save,
    /// The edit of one value.
    Edit,
    /// The removal of a file (`import-volume` only).
    Delete,
    /// The bytes of a file that Pupitre did not write.
    External,
    /// A file that `import-volume` wrote.
    Import,
}

impl VersionKind {
    /// The name of the kind, as 2.15 writes it.
    pub fn name(self) -> &'static str {
        match self {
            VersionKind::Create => "create",
            VersionKind::Save => "save",
            VersionKind::Edit => "edit",
            VersionKind::Delete => "delete",
            VersionKind::External => "external",
            VersionKind::Import => "import",
        }
    }

    /// The kind of a name, or `None`.
    pub fn from_name(name: &str) -> Option<VersionKind> {
        [
            VersionKind::Create,
            VersionKind::Save,
            VersionKind::Edit,
            VersionKind::Delete,
            VersionKind::External,
            VersionKind::Import,
        ]
        .into_iter()
        .find(|k| k.name() == name)
    }
}

/// The metadata of one version of a file (2.15).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionInfo {
    /// The number of the version, from 1.
    pub version: u64,
    /// The kind.
    pub kind: VersionKind,
    /// The etag of the bytes. `None` for a version of kind `delete`.
    pub etag: Option<Etag>,
    /// The time of the instance, in UTC, to the millisecond.
    pub saved_at: UtcMillis,
}

/// One stored version: its metadata and its bytes. A version of kind `delete` has no bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredVersion {
    /// The metadata.
    pub info: VersionInfo,
    /// The bytes.
    pub bytes: Option<Vec<u8>>,
}

/// The result of a write or a create (2.12, 2.14).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    /// The path.
    pub path: RelPath,
    /// The number of the new version.
    pub version: u64,
    /// The new etag.
    pub etag: Etag,
}

/// The result of `edit` (2.13).
#[derive(Debug, Clone, PartialEq)]
pub enum EditResult {
    /// The target already had the new value. Nothing was written.
    Unchanged {
        /// The etag of the file.
        etag: Etag,
    },
    /// The edit wrote the file.
    Written {
        /// The new version and etag.
        written: Written,
        /// The new value, in the Ansible types.
        value: Json,
    },
}

/// One file to create or to import: a path and its bytes (2.14, 2.29).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewFileBytes {
    /// The path.
    pub path: RelPath,
    /// The bytes.
    pub bytes: Vec<u8>,
}

/// The result of `import_volume` (2.29).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportReport {
    /// The files written as a version of kind `import`.
    pub imported: u64,
    /// The files written as a version of kind `delete`.
    pub deleted: u64,
}

/// What the seed did with one path (2.29).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeedOutcome {
    /// The path was never held. The seed wrote the version 1 of kind `create`.
    Created,
    /// The store holds the path with the same bytes. The seed wrote nothing.
    Unchanged,
    /// The store holds the path with other bytes. The seed wrote nothing.
    Kept,
    /// The head version of the path has the kind `delete`. The seed wrote nothing.
    Deleted,
}

/// The most paths that `SeedReport::kept_paths` holds (2.29).
pub const SEED_KEPT_PATHS_MAX: usize = 50;

/// The result of `seed_files` (2.29). The counts are the counts of this call.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SeedReport {
    /// The files that the call read: the sum of the four counts that follow.
    pub files: u64,
    /// The files that the call wrote.
    pub created: u64,
    /// The held files with the same bytes.
    pub unchanged: u64,
    /// The held files with other bytes.
    pub kept: u64,
    /// The paths whose head version has the kind `delete`.
    pub deleted: u64,
    /// The first `SEED_KEPT_PATHS_MAX` paths of the `kept` files, in the byte order of the paths.
    pub kept_paths: Vec<RelPath>,
}

// ---------------------------------------------------------------------------------------------
// The run state.

/// The lease identity that a fenced write names (2.21).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fence {
    /// The holder of the lease.
    pub holder: String,
    /// The `generation` of the lease.
    pub generation: u64,
}

/// The lock keys of one host of a run (4.5, 2.18).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostLocks {
    /// The host name.
    pub host_name: String,
    /// The key `name:<host name>` of an SSH host. `None` for a local host.
    pub name_key: Option<String>,
    /// The key `addr:<address>:<port>` of an SSH host. `None` for a local host.
    pub addr_key: Option<String>,
}

/// What `create_run` checks and writes besides the record (2.22, 4.5, 4.6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Holds {
    /// True when the run holds its hosts: an Apply, or a Check with `check_mode: false` (4.5).
    pub hold: bool,
    /// The hosts of the run with their lock keys, in the order of the record.
    pub hosts: Vec<HostLocks>,
    /// The cap of live runs: `runner.max_parallel` (4.6).
    pub max_parallel: u32,
}

/// The sealed inputs of a run (2.25, 4.9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SealedInput {
    /// The id of the seal key that the page used.
    pub key_id: String,
    /// The sealed blob.
    pub sealed: Vec<u8>,
}

/// The filter of `list_runs` (2.22). The list is in the order of the run id, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RunFilter {
    /// The scope `<volume>/<inventory>`.
    pub scope: Option<String>,
    /// The playbook path.
    pub playbook: Option<RelPath>,
    /// A host of the run.
    pub host: Option<HostName>,
    /// The status.
    pub status: Option<RunStatus>,
    /// `Some(true)`: only the runs that hold their hosts (4.5). `Some(false)`: only the runs that do not. `None`:
    /// both.
    pub holds: Option<bool>,
    /// The runs with an id below this id.
    pub before: Option<RunId>,
    /// The most runs of the answer.
    pub limit: u32,
}

/// The answer of `read_output` (2.23).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputChunk {
    /// The bytes from the offset, at most the bound that the caller gave.
    pub bytes: Vec<u8>,
    /// The current length of the output.
    pub length: u64,
}

/// One stored event line (2.23).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventLine {
    /// The number of the event, from 1.
    pub seq: u64,
    /// The line, without the line end.
    pub line: Vec<u8>,
}

/// The public part of the seal key that a lease row holds (2.21, 4.7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SealKey {
    /// The id of the key.
    pub key_id: String,
    /// The X25519 public key.
    pub public_key: [u8; 32],
}

/// The answer of `acquire_lease` (2.21).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeaseOutcome {
    /// The caller holds the lease.
    Acquired {
        /// The `generation` of the new term.
        generation: u64,
    },
    /// Another holder has the lease.
    Held {
        /// The holder.
        holder: String,
        /// The time left, by the clock of the database.
        remaining: Duration,
    },
}

/// The caps of the stored keys that a call applies (2.24).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyPolicy {
    /// `limits.max_stored_keys`.
    pub max_stored: u32,
    /// `runner.stored_key_max_age`. A key that is older is deleted.
    pub max_age: Duration,
}

/// The clear fields of a stored key (2.24).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredKeyInfo {
    /// The name.
    pub name: StoredKeyName,
    /// The type of the key.
    pub key_type: KeyType,
    /// The fingerprint of the public key.
    pub fingerprint: String,
    /// The public key, in the form of OpenSSH.
    pub public_key: String,
    /// The time of the creation.
    pub created_at: UtcMillis,
    /// The size of the encrypted blob in bytes. A list gives it, so the caller reads no blob.
    pub blob_bytes: u64,
}

/// A stored key with its encrypted blob (2.24). The server never decrypts the blob.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredKey {
    /// The clear fields.
    pub info: StoredKeyInfo,
    /// The blob that the page made (11.5), 8192 bytes at most.
    pub blob: Vec<u8>,
}

/// A key to store: the store sets the creation time (2.24).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewStoredKey {
    /// The name.
    pub name: StoredKeyName,
    /// The type of the key.
    pub key_type: KeyType,
    /// The fingerprint of the public key.
    pub fingerprint: String,
    /// The public key, in the form of OpenSSH.
    pub public_key: String,
    /// The blob that the page made.
    pub blob: Vec<u8>,
}

/// One sign request of the relay (2.25, 4.24).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignRequestRow {
    /// The counter of the run.
    pub n: u64,
    /// The index of the host in `hosts`.
    pub host_index: u32,
    /// The data to sign.
    pub data: Vec<u8>,
}

/// The refusal codes of a sign request (2.20, 11.9).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignRefusal {
    /// The data is not a user authentication request.
    NotUserauth,
    /// The user is not the user of the host.
    WrongUser,
    /// The key is not the key of the run.
    WrongKey,
    /// The run is not known to the page.
    UnknownRun,
    /// The host is not one that the user approved.
    HostNotApproved,
    /// The page signed this request before.
    Replay,
    /// The page reached its cap of signatures.
    CapReached,
}

impl SignRefusal {
    /// The name of the code, as the column `refused` of `sign_requests` holds it.
    pub fn name(self) -> &'static str {
        match self {
            SignRefusal::NotUserauth => "not_userauth",
            SignRefusal::WrongUser => "wrong_user",
            SignRefusal::WrongKey => "wrong_key",
            SignRefusal::UnknownRun => "unknown_run",
            SignRefusal::HostNotApproved => "host_not_approved",
            SignRefusal::Replay => "replay",
            SignRefusal::CapReached => "cap_reached",
        }
    }

    /// The code of a name, or `None`.
    pub fn from_name(name: &str) -> Option<SignRefusal> {
        [
            SignRefusal::NotUserauth,
            SignRefusal::WrongUser,
            SignRefusal::WrongKey,
            SignRefusal::UnknownRun,
            SignRefusal::HostNotApproved,
            SignRefusal::Replay,
            SignRefusal::CapReached,
        ]
        .into_iter()
        .find(|r| r.name() == name)
    }
}

/// The reply of the page to a sign request (2.25).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignReply {
    /// The signature, 4096 bytes at most.
    Signature(Vec<u8>),
    /// The page refuses.
    Refused(SignRefusal),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p2_15_the_version_kinds_have_their_names() {
        for name in ["create", "save", "edit", "delete", "external", "import"] {
            assert_eq!(VersionKind::from_name(name).map(VersionKind::name), Some(name));
        }
        assert_eq!(VersionKind::from_name("restore"), None);
    }

    #[test]
    fn p2_32_the_read_only_error_has_the_text_of_the_spec() {
        assert_eq!(StoreError::ReadOnly.to_string(), "The store is read-only.");
    }

    #[test]
    fn p2_20_the_refusal_codes_are_the_codes_of_the_column() {
        for name in
            ["not_userauth", "wrong_user", "wrong_key", "unknown_run", "host_not_approved", "replay", "cap_reached"]
        {
            assert_eq!(SignRefusal::from_name(name).map(SignRefusal::name), Some(name));
        }
        assert_eq!(SignRefusal::from_name("other"), None);
    }

    #[test]
    fn p2_21_a_store_error_names_its_cause_and_holds_no_content() {
        let text = StoreError::BadTransition { from: RunStatus::Passed, to: RunStatus::Running }.to_string();
        assert!(text.contains("passed") && text.contains("running") && text.contains("4.36"), "{text}");
        assert_eq!(StoreError::Lost.to_string(), "the runner does not hold the lease");
    }
}
