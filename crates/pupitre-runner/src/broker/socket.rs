// SPDX-License-Identifier: MIT OR Apache-2.0
//! The name of the socket of a host (4.12 "The `ssh_args` value", 4.22 step 6).
//!
//! `ssh`, `scp` and `sftp` expand `%C` in `ControlPath`. In OpenSSH 8.9 and later, `%C` is the
//! SHA-1 of the text `%l%h%p%r%j` in hexadecimal: the host name of this machine, the name of the
//! remote host, the port, the remote user and the jump host (`ssh.c` and `ssh_connection_hash` in
//! `readconf.c`). The broker has no jump host, so the last part is empty. The broker computes the
//! same name from the address, the port and the user of each host, and listens on it. `ssh` puts
//! the host name in lower case before it hashes it, so the broker hashes the lower-case address
//! (4.12). The name is a file name, not a security value, so SHA-1 is fine here.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use ring::digest;

use super::config::SshFile;

/// The file that holds the name of this machine (`gethostname`, which gives `%l`).
const HOSTNAME_FILE: &str = "/proc/sys/kernel/hostname";

/// The length of the name of a socket: 40 hexadecimal digits.
pub const NAME_LEN: usize = 40;

/// The length that a path of a Unix socket must stay below, with its final NUL byte (`sun_path`).
pub const SUN_PATH_LEN: usize = 108;

/// The name that `ssh` gives to `%C`, from the four parts of its hash. The address is in lower case.
pub fn socket_name(local_host: &str, address: &str, port: u16, user: &str) -> String {
    let mut input = String::new();
    input.push_str(local_host);
    input.push_str(&address.to_ascii_lowercase());
    input.push_str(&port.to_string());
    input.push_str(user);
    let hash = digest::digest(&digest::SHA1_FOR_LEGACY_USE_ONLY, input.as_bytes());
    hash.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// The name of this machine, as `gethostname` gives it. `None` when the file cannot be read.
pub fn local_host_name() -> Option<String> {
    let text = std::fs::read_to_string(HOSTNAME_FILE).ok()?;
    let name = text.strip_suffix('\n').unwrap_or(&text);
    (!name.is_empty()).then(|| name.to_string())
}

/// The path of the socket of each host of the file, in the order of `hosts`. A path that does not
/// fit in `sun_path`, or a name that two hosts share, is an error. Two hosts share a name when
/// they have the same address, port and user: `ssh` cannot tell them apart, and the pinned keys
/// belong to a host name, so the broker never serves one socket for two names.
pub fn socket_paths(file: &SshFile, local_host: &str) -> Result<Vec<PathBuf>, String> {
    let mut seen = BTreeSet::new();
    let mut paths = Vec::new();
    for host in &file.hosts {
        let name = socket_name(local_host, &host.address, host.port, &host.user);
        if !seen.insert(name.clone()) {
            return Err(format!(
                "the host {} has the address, the port and the user of another host: its socket name {name} is not unique",
                host.host
            ));
        }
        let path = file.sockets.join(name);
        check_length(&path)?;
        paths.push(path);
    }
    Ok(paths)
}

/// A path of a socket MUST be shorter than `sun_path` (4.11, 4.22).
pub fn check_length(path: &Path) -> Result<(), String> {
    let len = path.as_os_str().len();
    if len >= SUN_PATH_LEN {
        return Err(format!(
            "the path of the socket {} has {len} bytes: expected fewer than {SUN_PATH_LEN} (runner.secrets_dir is too long)",
            path.display()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::broker::config::SshHost;

    /// 4.22 step 6: the name is the `%C` of OpenSSH. The expected values come from
    /// `ssh -G -o ControlPath=/x/%C -o Port=2222 -o User=deploy <host>` of OpenSSH 10.6 on a
    /// machine with the name `runner-lab` (the Real test of `tests/ci/broker-real.sh` compares
    /// them with the client of the lab for each run).
    #[test]
    fn p4_22_the_name_is_the_c_of_openssh() {
        assert_eq!(socket_name("runner-lab", "192.0.2.10", 2222, "deploy"), "5bda1cb8023d2d5b42b5370febf6b8807cba4ebf");
        assert_eq!(
            socket_name("runner-lab", "198.51.100.1", 2222, "deploy"),
            "3b230007be97362ea86da511cae055901eff4ef2"
        );
        assert_eq!(socket_name("runner-lab", "web-01", 2222, "deploy"), "87dbcd2e7ea7df30f004fcde66a45cda1466040c");
        assert_eq!(socket_name("a", "b", 22, "c").len(), NAME_LEN);
    }

    /// 4.12: `ssh` puts the host in lower case before `%C`, so an upper-case address gives the name of
    /// its lower-case form.
    #[test]
    fn p4_12_the_name_hashes_the_lower_case_address() {
        assert_eq!(
            socket_name("runner-lab", "WEB-01", 2222, "deploy"),
            socket_name("runner-lab", "web-01", 2222, "deploy")
        );
        assert_eq!(socket_name("runner-lab", "Web-01", 2222, "deploy"), "87dbcd2e7ea7df30f004fcde66a45cda1466040c");
        // The machine name and the user keep their case.
        assert_ne!(
            socket_name("Runner-Lab", "web-01", 2222, "deploy"),
            socket_name("runner-lab", "web-01", 2222, "deploy")
        );
        assert_ne!(
            socket_name("runner-lab", "web-01", 2222, "Deploy"),
            socket_name("runner-lab", "web-01", 2222, "deploy")
        );
    }

    fn file(hosts: &[(&str, &str, u16, &str)], sockets: &str) -> SshFile {
        let hosts = hosts
            .iter()
            .enumerate()
            .map(|(i, (host, address, port, user))| SshHost {
                index: u32::try_from(i).unwrap(),
                host: (*host).to_string(),
                address: (*address).to_string(),
                port: *port,
                user: (*user).to_string(),
            })
            .collect();
        SshFile {
            run: "r".to_string(),
            public_key: Vec::new(),
            run_end: pupitre_core::time::UtcMillis(0),
            connect_timeout: std::time::Duration::from_secs(1),
            sign_timeout: std::time::Duration::from_secs(1),
            kex_policy: crate::settings::KexPolicy::Prefer,
            max_sessions: 2,
            ports: vec![22],
            known_hosts_file: "/k".into(),
            sockets: sockets.into(),
            hosts,
        }
    }

    /// 4.22 step 6: each host has its own path, with the same name for the same address, port and
    /// user. A user, a port or an address that differs gives another socket (4.22 "A host with
    /// another user than the user of the run has no socket").
    #[test]
    fn p4_22_each_host_has_its_own_socket() {
        let f = file(&[("web-01", "192.0.2.1", 22, "deploy"), ("web-02", "192.0.2.2", 22, "deploy")], "/s/r/ssh");
        let paths = socket_paths(&f, "m").unwrap();
        assert_eq!(paths.len(), 2);
        assert_ne!(paths[0], paths[1]);
        assert_eq!(paths[0], Path::new("/s/r/ssh").join(socket_name("m", "192.0.2.1", 22, "deploy")));
        assert_ne!(socket_name("m", "192.0.2.1", 22, "deploy"), socket_name("m", "192.0.2.1", 22, "other"));
        assert_ne!(socket_name("m", "192.0.2.1", 22, "deploy"), socket_name("m", "192.0.2.1", 2222, "deploy"));
        assert_ne!(socket_name("m", "192.0.2.1", 22, "deploy"), socket_name("n", "192.0.2.1", 22, "deploy"));
    }

    /// Two hosts with the same address, port and user have one name: the broker refuses the file.
    #[test]
    fn p4_22_two_hosts_with_one_socket_name_are_refused() {
        let f = file(&[("web-01", "192.0.2.1", 22, "deploy"), ("web-02", "192.0.2.1", 22, "deploy")], "/s/r/ssh");
        let error = socket_paths(&f, "m").unwrap_err();
        assert!(error.contains("web-02") && error.contains("not unique"), "{error}");
    }

    /// 4.11, 4.22 step 6 and 6.12: the path of a socket is the private base, the run id, `ssh` and
    /// the 40 digits. It must stay below the 108 bytes of `sun_path`.
    #[test]
    fn p4_11_the_path_of_a_socket_fits_in_sun_path() {
        let run_id = "018bcfe5-6801-7101-8101-010101010101";
        assert_eq!(run_id.len(), 36);
        // The most that fits: the base of 25 bytes, then `/`, the run id, `/ssh/` and the name.
        let base = format!("/{}", "s".repeat(24));
        let fits = format!("{base}/{run_id}/ssh");
        let f = file(&[("web-01", "192.0.2.1", 22, "deploy")], &fits);
        let path = socket_paths(&f, "m").unwrap().remove(0);
        assert_eq!(path.as_os_str().len(), 25 + 1 + 36 + 5 + NAME_LEN);
        assert_eq!(path.as_os_str().len(), SUN_PATH_LEN - 1);
        // One byte more does not fit.
        let longer = format!("/{}", "s".repeat(25));
        let f = file(&[("web-01", "192.0.2.1", 22, "deploy")], &format!("{longer}/{run_id}/ssh"));
        let error = socket_paths(&f, "m").unwrap_err();
        assert!(error.contains("fewer than 108"), "{error}");
    }
}
