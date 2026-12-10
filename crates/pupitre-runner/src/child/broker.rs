// SPDX-License-Identifier: MIT OR Apache-2.0
//! The command lines of the SSH broker and of the signer, the paths of their files, the index of
//! each host, and the SSH arguments of `ansible.cfg` with no key and no agent (4.12, 4.22).
//!
//! These functions are pure: they build texts and lists, and they start
//! nothing.

use std::path::{Path, PathBuf};

use crate::child::RunFolders;

/// The value of `ssh_args` of `ansible.cfg` (4.12 "The `ssh_args` value"), with the text `<private>`
/// where the private folder of the run goes. `-F /dev/null` comes first, so `ssh`, `scp` and `sftp`
/// read no configuration file. `ControlMaster=no` makes `ssh` use the socket of the broker and
/// never a master of its own. `%C` is the name of the socket of the host (`broker::socket`).
///
/// After a refusal of the broker, or with no socket, `ssh` tries a direct connection. That
/// connection gets a program that always fails (`ProxyCommand=false`), so it opens no TCP
/// connection, also with `runner.sandbox = "none"`. It also gets no agent, no default key of the
/// passwd home, no default file of known hosts, no forward and no password.
pub const SSH_ARGS: &str = "-F /dev/null -o ControlMaster=no -o BatchMode=yes -o IdentityAgent=none -o IdentitiesOnly=yes -o IdentityFile=/dev/null -o UserKnownHostsFile=/dev/null -o GlobalKnownHostsFile=/dev/null -o StrictHostKeyChecking=yes -o PasswordAuthentication=no -o ForwardAgent=no -o ForwardX11=no -o ClearAllForwardings=yes -o ProxyCommand=false -o ControlPath=<private>/ssh/%C";

/// The value of `ssh_args` for the private folder of a run.
pub fn ssh_args(private: &Path) -> String {
    SSH_ARGS.replace("<private>", &private.to_string_lossy())
}

/// `<run>/ssh.json` (4.11).
pub fn ssh_file(folders: &RunFolders) -> PathBuf {
    folders.run.join("ssh.json")
}

/// `<private folder>/ssh`: the folder of the sockets of the broker (4.11, 4.18).
pub fn ssh_dir(folders: &RunFolders) -> PathBuf {
    folders.ssh_dir()
}

/// `<run>/broker.pid` (4.22 step 7).
pub fn broker_pid_file(folders: &RunFolders) -> PathBuf {
    folders.run.join("broker.pid")
}

/// `<run>/signer.pid` (4.22 step 7).
pub fn signer_pid_file(folders: &RunFolders) -> PathBuf {
    folders.run.join("signer.pid")
}

/// The command line of the signer: `pupitre ssh-signer --rules <run>/sandbox.json` (6.26).
pub fn signer_command(exe: &Path, folders: &RunFolders) -> (PathBuf, Vec<String>) {
    let rules = folders.run.join("sandbox.json").to_string_lossy().into_owned();
    (exe.to_path_buf(), vec!["ssh-signer".to_string(), "--rules".to_string(), rules])
}

/// The command line of the broker: `pupitre ssh-broker --rules <run>/sandbox.json --run <run>`
/// (6.26).
pub fn broker_command(exe: &Path, folders: &RunFolders) -> (PathBuf, Vec<String>) {
    let p = |path: &Path| path.to_string_lossy().into_owned();
    (
        exe.to_path_buf(),
        vec![
            "ssh-broker".to_string(),
            "--rules".to_string(),
            p(&folders.run.join("sandbox.json")),
            "--run".to_string(),
            p(&folders.run),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folders() -> RunFolders {
        RunFolders { run: "/var/lib/pupitre/runs/r1".into(), secrets: "/run/pupitre/r1".into() }
    }

    #[test]
    fn the_command_lines_of_6_24() {
        let (exe, args) = signer_command(Path::new("/proc/self/exe"), &folders());
        assert_eq!(exe, Path::new("/proc/self/exe"));
        assert_eq!(args, ["ssh-signer", "--rules", "/var/lib/pupitre/runs/r1/sandbox.json"]);
        let (_, args) = broker_command(Path::new("/proc/self/exe"), &folders());
        assert_eq!(
            args,
            ["ssh-broker", "--rules", "/var/lib/pupitre/runs/r1/sandbox.json", "--run", "/var/lib/pupitre/runs/r1"]
        );
        assert_eq!(ssh_dir(&folders()), Path::new("/run/pupitre/r1/ssh"));
        assert_eq!(ssh_file(&folders()), Path::new("/var/lib/pupitre/runs/r1/ssh.json"));
    }

    /// The value of each `-o <name>=<value>` of the SSH arguments with that name.
    fn values_of(name: &str) -> Vec<&'static str> {
        SSH_ARGS.split(' ').filter_map(|a| a.strip_prefix(name)?.strip_prefix('=')).collect()
    }

    /// 4.15: no key, no agent and no file of pinned keys in the SSH arguments.
    #[test]
    fn the_ssh_arguments_hold_no_key_and_no_agent() {
        assert!(SSH_ARGS.starts_with("-F /dev/null -o ControlMaster=no "));
        // The one socket is the name `%C` in the private folder, and no master of its own.
        assert!(SSH_ARGS.ends_with(" -o ControlPath=<private>/ssh/%C"));
        assert_eq!(SSH_ARGS.matches("ControlPath").count(), 1);
        assert!(!SSH_ARGS.contains("ControlPersist"));
        assert!(ssh_args(Path::new("/run/pupitre/r1")).ends_with(" -o ControlPath=/run/pupitre/r1/ssh/%C"));
        assert_eq!(ssh_args(Path::new("/run/pupitre/r1")), SSH_ARGS.replace("<private>", "/run/pupitre/r1"));
        // The files of keys and of known hosts are the empty file only.
        for name in ["IdentityFile", "UserKnownHostsFile", "GlobalKnownHostsFile"] {
            assert_eq!(values_of(name), ["/dev/null"], "{name}");
        }
        for needed in
            ["IdentityAgent=none", "ForwardAgent=no", "ProxyCommand=false", "ClearAllForwardings=yes", "BatchMode=yes"]
        {
            assert!(SSH_ARGS.contains(needed), "{needed}");
        }
    }

    /// 4.22, 7.2 rule 9: after a refusal of the broker, or with no socket, `ssh` tries a direct
    /// connection. With `runner.sandbox = "none"` the sandbox does not refuse it. So the SSH
    /// arguments give it a program that always fails, no default key of the passwd home and no
    /// default file of known hosts. The Real test of the broker runs such a connection.
    #[test]
    fn a_direct_connection_gets_a_failing_program_and_no_default_file() {
        assert_eq!(values_of("ProxyCommand"), ["false"]);
        assert_eq!(values_of("IdentityFile"), ["/dev/null"]);
        assert_eq!(values_of("UserKnownHostsFile"), ["/dev/null"]);
        assert_eq!(values_of("GlobalKnownHostsFile"), ["/dev/null"]);
        assert_eq!(values_of("StrictHostKeyChecking"), ["yes"]);
        assert_eq!(values_of("IdentitiesOnly"), ["yes"]);
    }
}
