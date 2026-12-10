// SPDX-License-Identifier: MIT OR Apache-2.0
//! The file `<run>/ssh.json` (4.22 step 4): the hosts of the run for the broker. The runner node
//! writes it in the canonical form of 2.9 with the mode 0600. It holds no secret. The schema is
//! closed (4.22 step 5): a member that it does not name stops the broker.
//!
//! ```json
//! {
//!   "connect_timeout_ms": 10000,
//!   "hosts": [{"address": "203.0.113.10", "host": "host-a", "index": 0, "port": 22, "user": "deploy"}],
//!   "kex_policy": "prefer",
//!   "known_hosts_file": "/etc/pupitre/known_hosts",
//!   "max_sessions": 10,
//!   "ports": [22],
//!   "public_key": "<base64 of the SSH wire form>",
//!   "run": "<run id>",
//!   "run_end": "<time of 5.3>",
//!   "sign_timeout_ms": 60000,
//!   "sockets": "<runner.secrets_dir>/<run id>/ssh",
//!   "version": 1
//! }
//! ```
//!
//! Each host is an SSH host of the run. The index is the place of the host in `hosts` of the
//! record (4.35). `max_sessions` is 2 x `runner.forks` (4.22 socket rule 5). `run_end` is the end
//! of `runner.run_timeout`. `kex_policy` is `runner.ssh_kex_policy`: `prefer` or `require`.

use std::path::PathBuf;
use std::time::Duration;

use pupitre_core::json::{self, Json, Members, ReadLimits};
use pupitre_core::time::UtcMillis;

use super::known_hosts::{base64_decode, base64_encode};
use crate::settings::KexPolicy;

/// The version of the form of the file.
pub const FORMAT_VERSION: u64 = 1;

/// The most hosts of the file (4.4). The signer reads the same count.
pub use crate::settings::MAX_HOSTS;

/// The largest file that the broker reads.
pub const MAX_FILE_BYTES: usize = 4 << 20;

/// One host of the run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshHost {
    /// The index is the place of the host in `hosts`. Its socket name is the `%C` of 4.12 (`broker/socket.rs`).
    pub index: u32,
    /// The host name: the exact name of the line of `runner.known_hosts_file` (4.22).
    pub host: String,
    /// The address of the host.
    pub address: String,
    /// The port of the host.
    pub port: u16,
    /// The SSH user of the host (4.13).
    pub user: String,
}

/// The content of `ssh.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshFile {
    /// The run id, for the log line `run.ssh`.
    pub run: String,
    /// The public key of the run, in the SSH wire form.
    pub public_key: Vec<u8>,
    /// The end of `runner.run_timeout`.
    pub run_end: UtcMillis,
    /// `runner.ssh_connect_timeout`
    pub connect_timeout: Duration,
    /// `runner.ssh_sign_timeout`
    pub sign_timeout: Duration,
    /// `runner.ssh_kex_policy`
    pub kex_policy: KexPolicy,
    /// 2 x `runner.forks`
    pub max_sessions: u32,
    /// `runner.ssh_ports`
    pub ports: Vec<u16>,
    /// `runner.known_hosts_file`
    pub known_hosts_file: PathBuf,
    /// The folder `ssh` of the private folder of the run.
    pub sockets: PathBuf,
    /// The hosts of the run.
    pub hosts: Vec<SshHost>,
}

impl SshFile {
    /// The canonical bytes of the file (2.4).
    pub fn to_canonical(&self) -> Vec<u8> {
        let hosts = self.hosts.iter().map(|h| {
            Json::object([
                ("address", Json::str(&h.address)),
                ("host", Json::str(&h.host)),
                ("index", Json::Int(i64::from(h.index))),
                ("port", Json::Int(i64::from(h.port))),
                ("user", Json::str(&h.user)),
            ])
        });
        let value = Json::object([
            ("connect_timeout_ms", millis(self.connect_timeout)),
            ("hosts", Json::Arr(hosts.collect())),
            ("kex_policy", Json::str(self.kex_policy.name())),
            ("known_hosts_file", Json::str(self.known_hosts_file.to_string_lossy())),
            ("max_sessions", Json::Int(i64::from(self.max_sessions))),
            ("ports", Json::Arr(self.ports.iter().map(|p| Json::Int(i64::from(*p))).collect())),
            ("public_key", Json::str(base64_encode(&self.public_key))),
            ("run", Json::str(&self.run)),
            ("run_end", Json::str(self.run_end.to_string())),
            ("sign_timeout_ms", millis(self.sign_timeout)),
            ("sockets", Json::str(self.sockets.to_string_lossy())),
            ("version", Json::Int(i64::try_from(FORMAT_VERSION).unwrap_or(i64::MAX))),
        ]);
        json::to_canonical(&value)
    }

    /// Read the file. The schema is closed: an unknown, missing or wrong member is an error.
    pub fn parse(bytes: &[u8]) -> Result<SshFile, String> {
        let value = json::parse(bytes, ReadLimits::bytes(MAX_FILE_BYTES)).map_err(|e| format!("ssh.json: {e}"))?;
        let mut m = Members::of(&value).map_err(|e| format!("ssh.json: {e}"))?;
        let version = int(&mut m, "version")?;
        if version != FORMAT_VERSION {
            return Err(format!("ssh.json: version: expected {FORMAT_VERSION}, found {version}"));
        }
        let run = text(&mut m, "run")?;
        let public_key = base64_decode(text(&mut m, "public_key")?.as_bytes())
            .ok_or_else(|| "ssh.json: public_key: expected base64".to_string())?;
        let run_end_text = text(&mut m, "run_end")?;
        let run_end =
            UtcMillis::parse(&run_end_text).ok_or_else(|| "ssh.json: run_end: expected a time".to_string())?;
        let connect_timeout = Duration::from_millis(int(&mut m, "connect_timeout_ms")?);
        let sign_timeout = Duration::from_millis(int(&mut m, "sign_timeout_ms")?);
        let kex_policy_text = text(&mut m, "kex_policy")?;
        let kex_policy = KexPolicy::from_name(&kex_policy_text).ok_or_else(|| {
            format!("ssh.json: kex_policy: expected \"prefer\" or \"require\", found {kex_policy_text:?}")
        })?;
        let max_sessions =
            u32::try_from(int(&mut m, "max_sessions")?).map_err(|_| "ssh.json: max_sessions".to_string())?;
        if max_sessions == 0 {
            return Err("ssh.json: max_sessions: expected 1 or more".to_string());
        }
        let ports = array(&mut m, "ports")?
            .iter()
            .map(|p| p.as_u64().and_then(|n| u16::try_from(n).ok()).filter(|n| *n != 0))
            .collect::<Option<Vec<u16>>>()
            .ok_or_else(|| "ssh.json: ports: expected ports from 1 to 65535".to_string())?;
        let known_hosts_file = PathBuf::from(text(&mut m, "known_hosts_file")?);
        let sockets = PathBuf::from(text(&mut m, "sockets")?);
        let mut hosts = Vec::new();
        let items = array(&mut m, "hosts")?;
        if items.len() > MAX_HOSTS {
            return Err(format!("ssh.json: hosts: expected at most {MAX_HOSTS} hosts, found {}", items.len()));
        }
        for item in items {
            let mut h = Members::of(&item).map_err(|e| format!("ssh.json: hosts: {e}"))?;
            let host = SshHost {
                index: u32::try_from(int(&mut h, "index")?).map_err(|_| "ssh.json: hosts.index".to_string())?,
                host: text(&mut h, "host")?,
                address: text(&mut h, "address")?,
                port: u16::try_from(int(&mut h, "port")?).ok().filter(|p| *p != 0).ok_or("ssh.json: hosts.port")?,
                user: text(&mut h, "user")?,
            };
            rest(h, "ssh.json: hosts")?;
            if hosts.iter().any(|o: &SshHost| o.index == host.index || o.host == host.host) {
                return Err(format!("ssh.json: hosts: the host {} is two times in the file", host.host));
            }
            hosts.push(host);
        }
        rest(m, "ssh.json")?;
        for path in [&known_hosts_file, &sockets] {
            if !path.is_absolute() {
                return Err(format!("ssh.json: expected an absolute path, found {}", path.display()));
            }
        }
        Ok(SshFile {
            run,
            public_key,
            run_end,
            connect_timeout,
            sign_timeout,
            kex_policy,
            max_sessions,
            ports,
            known_hosts_file,
            sockets,
            hosts,
        })
    }
}

fn millis(d: Duration) -> Json {
    Json::Int(i64::try_from(d.as_millis()).unwrap_or(i64::MAX).min(json::MAX_SAFE_INTEGER))
}

fn take(m: &mut Members, name: &str) -> Result<Json, String> {
    m.take(name).ok_or_else(|| format!("ssh.json: {name}: missing"))
}

fn text(m: &mut Members, name: &str) -> Result<String, String> {
    match take(m, name)? {
        Json::Str(s) => Ok(s),
        other => Err(format!("ssh.json: {name}: expected a text, found {}", other.type_name())),
    }
}

fn int(m: &mut Members, name: &str) -> Result<u64, String> {
    match take(m, name)? {
        Json::Int(n) if n >= 0 => Ok(n.unsigned_abs()),
        other => Err(format!("ssh.json: {name}: expected an integer, found {}", other.type_name())),
    }
}

fn array(m: &mut Members, name: &str) -> Result<Vec<Json>, String> {
    match take(m, name)? {
        Json::Arr(a) => Ok(a),
        other => Err(format!("ssh.json: {name}: expected an array, found {}", other.type_name())),
    }
}

fn rest(m: Members, place: &str) -> Result<(), String> {
    match m.finish().first() {
        Some(name) => Err(format!("{place}: unknown member {name:?}")),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn sample() -> SshFile {
        SshFile {
            run: "r1".into(),
            public_key: vec![0, 0, 0, 11, b's', b's', b'h'],
            run_end: UtcMillis(1_700_000_000_000),
            connect_timeout: Duration::from_secs(10),
            sign_timeout: Duration::from_secs(60),
            kex_policy: KexPolicy::Prefer,
            max_sessions: 10,
            ports: vec![22, 2222],
            known_hosts_file: "/etc/pupitre/known_hosts".into(),
            sockets: "/run/pupitre/r1/ssh".into(),
            hosts: vec![
                SshHost {
                    index: 0,
                    host: "host-a".into(),
                    address: "203.0.113.10".into(),
                    port: 22,
                    user: "deploy".into(),
                },
                SshHost {
                    index: 2,
                    host: "host-c".into(),
                    address: "host-c.example.invalid".into(),
                    port: 2222,
                    user: "root".into(),
                },
            ],
        }
    }

    #[test]
    fn p4_22_the_file_reads_back_and_is_canonical() {
        let file = sample();
        let bytes = file.to_canonical();
        assert_eq!(SshFile::parse(&bytes).unwrap(), file);
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.starts_with("{\n  \"connect_timeout_ms\": 10000,"), "{text}");
    }

    #[test]
    fn p4_22_the_schema_is_closed() {
        let text = String::from_utf8(sample().to_canonical()).unwrap();
        let extra = text.replacen("\"known_hosts_file\"", "\"key\": \"x\",\n  \"known_hosts_file\"", 1);
        assert!(SshFile::parse(extra.as_bytes()).unwrap_err().contains("unknown member"));
        let old_user = text.replacen("\"version\"", "\"user\": \"deploy\",\n  \"version\"", 1);
        assert!(SshFile::parse(old_user.as_bytes()).unwrap_err().contains("unknown member"));
        let host_extra = text.replacen("\"user\": \"root\"", "\"user\": \"root\",\n      \"key\": 1", 1);
        assert!(SshFile::parse(host_extra.as_bytes()).is_err());
        let missing = text.replacen("\"kex_policy\": \"prefer\",\n  ", "", 1);
        assert!(SshFile::parse(missing.as_bytes()).unwrap_err().contains("kex_policy: missing"));
        let no_user = text.replacen(", \"user\": \"deploy\"", "", 1).replacen("\"user\": \"deploy\"", "\"x\": 1", 1);
        assert!(SshFile::parse(no_user.as_bytes()).is_err());
        let relative = text.replacen("/run/pupitre/r1/ssh", "run/ssh", 1);
        assert!(SshFile::parse(relative.as_bytes()).unwrap_err().contains("absolute"));
        let twice = text.replacen("\"index\": 2", "\"index\": 0", 1);
        assert!(SshFile::parse(twice.as_bytes()).unwrap_err().contains("two times"));
        let port0 = text.replacen("\"port\": 22,", "\"port\": 0,", 1);
        assert!(SshFile::parse(port0.as_bytes()).is_err());
        let negative = text.replacen("\"max_sessions\": 10", "\"max_sessions\": -1", 1);
        assert!(SshFile::parse(negative.as_bytes()).is_err());
    }

    #[test]
    fn p4_22_the_kex_policy_is_prefer_or_require() {
        for policy in [KexPolicy::Prefer, KexPolicy::Require] {
            let mut file = sample();
            file.kex_policy = policy;
            let bytes = file.to_canonical();
            let text = String::from_utf8(bytes.clone()).unwrap();
            assert!(text.contains(&format!("\"kex_policy\": \"{}\"", policy.name())), "{text}");
            assert_eq!(SshFile::parse(&bytes).unwrap().kex_policy, policy);
        }
        let text = String::from_utf8(sample().to_canonical()).unwrap();
        for bad in ["\"required\"", "\"\"", "\"Prefer\"", "null", "1", "true"] {
            let changed = text.replacen("\"prefer\"", bad, 1);
            assert!(SshFile::parse(changed.as_bytes()).is_err(), "kex_policy {bad}");
        }
    }

    #[test]
    fn p4_22_the_timeouts_and_the_known_hosts_file_are_in_the_file() {
        let mut file = sample();
        file.connect_timeout = Duration::from_millis(1500);
        file.sign_timeout = Duration::from_secs(110);
        let back = SshFile::parse(&file.to_canonical()).unwrap();
        assert_eq!(back.connect_timeout, Duration::from_millis(1500));
        assert_eq!(back.sign_timeout, Duration::from_secs(110));
        assert_eq!(back.known_hosts_file, PathBuf::from("/etc/pupitre/known_hosts"));
        assert_eq!(back.ports, vec![22, 2222]);
        let text = String::from_utf8(file.to_canonical()).unwrap();
        assert!(!text.contains("private") && !text.contains("secret"), "the file holds no secret");
    }
}
