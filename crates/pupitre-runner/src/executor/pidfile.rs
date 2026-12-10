// SPDX-License-Identifier: MIT OR Apache-2.0
//! The files `<run>/pid`, `<run>/broker.pid` and `<run>/signer.pid` (4.21): a canonical object with
//! `boot_id`, `pid`, `phase` and `start_time`. The runner node reads them after a restart to find
//! the processes of a run again (4.31).

use std::path::Path;

use pupitre_core::json::{self, Json, Members, ReadLimits};

use crate::process::ProcessIdentity;

/// The phase that the pid file of the child names.
pub(crate) const PHASE_MAIN: &str = "main";

/// The most bytes of a pid file.
const MAX_BYTES: usize = 4096;

/// The bytes of a pid file for an identity.
pub(crate) fn encode(identity: &ProcessIdentity, phase: &str) -> Vec<u8> {
    let int = |v: u64| Json::Int(i64::try_from(v).unwrap_or(json::MAX_SAFE_INTEGER).min(json::MAX_SAFE_INTEGER));
    json::to_canonical(&Json::object([
        ("boot_id", Json::str(identity.boot_id.clone())),
        ("phase", Json::str(phase)),
        ("pid", int(u64::from(identity.pid))),
        ("start_time", int(identity.start_time)),
    ]))
}

/// Write a pid file with the mode 0600.
pub(crate) fn write(path: &Path, identity: &ProcessIdentity, phase: &str) -> std::io::Result<()> {
    crate::disk::write_file(path, &encode(identity, phase), 0o600)
}

/// Read a pid file. A file that is absent or not valid gives `None`.
pub(crate) fn read(path: &Path) -> Option<ProcessIdentity> {
    let bytes = std::fs::read(path).ok()?;
    let value = json::parse(&bytes, ReadLimits::bytes(MAX_BYTES)).ok()?;
    let mut m = Members::of(&value).ok()?;
    let Json::Str(boot_id) = m.take("boot_id")? else { return None };
    let Json::Str(_phase) = m.take("phase")? else { return None };
    let Json::Int(pid) = m.take("pid")? else { return None };
    let Json::Int(start_time) = m.take("start_time")? else { return None };
    if !m.finish().is_empty() {
        return None;
    }
    Some(ProcessIdentity { pid: u32::try_from(pid).ok()?, start_time: u64::try_from(start_time).ok()?, boot_id })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p4_21_the_pid_file_round_trips_and_refuses_a_wrong_form() {
        let dir = tempfile::tempdir().unwrap();
        let id = ProcessIdentity { pid: 4242, start_time: 98765, boot_id: "b-1".into() };
        let path = dir.path().join("pid");
        write(&path, &id, PHASE_MAIN).unwrap();
        assert_eq!(read(&path), Some(id));
        let text = std::fs::read_to_string(&path).unwrap();
        let compact: String = text.split_whitespace().collect();
        assert_eq!(compact, r#"{"boot_id":"b-1","phase":"main","pid":4242,"start_time":98765}"#);
        std::fs::write(&path, br#"{"boot_id":"b","pid":1,"start_time":1}"#).unwrap();
        assert_eq!(read(&path), None, "a member is missing");
        std::fs::write(&path, br#"{"boot_id":"b","extra":1,"phase":"main","pid":1,"start_time":1}"#).unwrap();
        assert_eq!(read(&path), None, "an unknown member");
        assert_eq!(read(&dir.path().join("none")), None);
    }
}
