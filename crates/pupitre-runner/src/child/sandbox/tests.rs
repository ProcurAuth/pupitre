// SPDX-License-Identifier: MIT OR Apache-2.0
//! Unit tests of the rule set of 4.20 and 4.22, and of the file `sandbox.json`.
//! They need no kernel feature: the tests with the kernel are in `crates/pupitre/tests/sandbox_real.rs`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use super::*;
use crate::settings::{PlanLimits, SandboxMode};

fn settings() -> Settings {
    Settings {
        enabled: true,
        execute: true,
        allow_apply_in_open_mode: false,
        max_hosts: 1000,
        max_parallel: 1,
        runs_keep: 10_000,
        work_dir: "/var/lib/pupitre/runner".into(),
        secrets_dir: "/run/pupitre".into(),
        ansible_playbook: "/usr/bin/ansible-playbook".into(),
        ansible_python: "/opt/ansible/bin/python3".into(),
        path: "/usr/local/bin:/usr/bin:/bin".into(),
        known_hosts_file: "/etc/pupitre/ssh/known_hosts".into(),
        run_timeout: Duration::from_secs(7200),
        forks: 5,
        cancel_grace: Duration::from_secs(30),
        lease_ttl: None,
        input_ttl: None,
        max_log_bytes: 16 << 20,
        max_events: 100_000,
        max_event_bytes: 65_536,
        sandbox: SandboxMode::Landlock,
        sandbox_read_paths: vec!["/opt/ansible".into()],
        cgroup: crate::settings::CgroupMode::NoCgroup,
        run_max_pids: 1024,
        run_max_memory: 4_294_967_296,
        ssh_ports: vec![2222, 22],
        ssh_connect_timeout: Duration::from_secs(10),
        ssh_kex_policy: crate::settings::KexPolicy::Prefer,
        ssh_sign_timeout: Duration::from_secs(60),
        signer_lost_grace: Duration::from_secs(600),
        collections_paths: vec!["/srv/ansible/collections".into()],
        key_types: vec![pupitre_core::run::KeyType::Ed25519],
        key_rsa_min_bits: None,
        stored_key_max_age: None,
        key_require_passphrase: true,
        key_min_kdf_rounds: 16,
        server_key_store: false,
        browser_key_store: false,
        plan: PlanLimits::default(),
    }
}

fn rules() -> Rules {
    Rules::for_run(&settings(), &RunFolders::of(&settings(), "r1"))
}

fn phase(rules: &Rules, p: SandboxPhase) -> &PhaseRules {
    rules.phase(p).expect("the phase exists")
}

fn paths(rules: &PhaseRules, access: Access) -> Vec<String> {
    rules.paths_of(access).iter().map(|p| p.to_string_lossy().into_owned()).collect()
}

const RUN: &str = "/var/lib/pupitre/runner/runs/r1";
const PRIVATE: &str = "/run/pupitre/r1";

/// 4.20: the file has the four phases.
#[test]
fn the_file_has_the_four_phases() {
    let r = rules();
    let names: Vec<&str> = r.phases.keys().map(|p| p.name()).collect();
    assert_eq!(names, vec!["main", "plan", "ssh", "signer"]);
    assert_eq!(r.mode, SandboxMode::Landlock);
    for p in SandboxPhase::ALL {
        assert_eq!(SandboxPhase::from_name(p.name()), Some(p));
    }
}

/// 4.20, the table of the main phase.
#[test]
fn p4_20_the_main_phase_follows_the_table() {
    let r = rules();
    let main = phase(&r, SandboxPhase::Main);
    assert_eq!(
        paths(main, Access::ReadExecute),
        ["/usr", "/bin", "/sbin", "/lib", "/lib32", "/lib64", "/opt/ansible", "/srv/ansible/collections"]
    );
    let read = paths(main, Access::Read);
    for expected in [
        "/etc/passwd",
        "/etc/group",
        "/etc/nsswitch.conf",
        "/etc/hosts",
        "/etc/resolv.conf",
        "/etc/gai.conf",
        "/etc/localtime",
        "/etc/ld.so.cache",
        "/etc/ssl",
        "/proc",
        "/dev/zero",
        "/dev/random",
        "/dev/urandom",
        &format!("{RUN}/copy"),
        &format!("{RUN}/callback_plugins"),
        &format!("{RUN}/empty"),
        &format!("{PRIVATE}/vars.json"),
        &format!("{PRIVATE}/pupitre.json"),
        &format!("{PRIVATE}/vault-pass"),
    ] {
        assert!(read.iter().any(|p| p == expected), "{expected} is not in {read:?}");
    }
    assert_eq!(read.len(), 19, "{read:?}");
    assert_eq!(
        paths(main, Access::ReadWrite),
        ["/dev/null".to_string(), format!("{RUN}/home"), format!("{RUN}/tmp"), format!("{PRIVATE}/render")]
    );
    assert_eq!(paths(main, Access::Append), [format!("{RUN}/events.jsonl")]);
    // The queues of Ansible: `/dev/shm`, with no right to list it.
    assert_eq!(paths(main, Access::NoList), ["/dev/shm"]);
    assert!(paths(main, Access::ReadWriteSocket).is_empty());
    assert!(main.tcp_connect.is_empty() && main.tcp_bind.is_empty(), "no TCP right");
    assert_eq!(main.sockets, SocketPolicy { unix: true, inet: true, listen: false });
    // The main phase has no right on the whole private folder, on `<run>` or on `<run>/plan`.
    for path in main.paths() {
        let text = path.to_string_lossy();
        assert!(text != PRIVATE && text != RUN, "{text}");
        assert!(!text.starts_with(&format!("{RUN}/plan")) && !text.starts_with(&format!("{PRIVATE}/ssh")), "{text}");
    }
}

/// 4.20: the plan phase reads the whole run copy and its own files, and has no
/// `/dev/shm`. It reads no private file.
#[test]
fn p4_20_the_plan_phase_follows_the_table() {
    let r = rules();
    let plan = phase(&r, SandboxPhase::Plan);
    let read = paths(plan, Access::Read);
    for expected in [
        format!("{RUN}/copy"),
        format!("{RUN}/empty"),
        format!("{RUN}/plan/input.json"),
        format!("{RUN}/plan/pupitre_plan.py"),
        format!("{RUN}/plan/ansible.cfg"),
    ] {
        assert!(read.contains(&expected), "{expected}");
    }
    // The old folders of the run copy are not rules: the copy is one folder.
    for path in plan.paths() {
        let text = path.to_string_lossy();
        assert!(!text.starts_with(PRIVATE), "{text}");
        assert!(!text.starts_with(&format!("{RUN}/copy/")), "the whole copy is one rule: {text}");
        assert!(!text.contains("callback_plugins"), "the helper loads no plugin of the run: {text}");
    }
    assert_eq!(
        paths(plan, Access::ReadWrite),
        ["/dev/null".to_string(), format!("{RUN}/plan/home"), format!("{RUN}/plan/tmp"), format!("{RUN}/plan/out")]
    );
    assert!(paths(plan, Access::Append).is_empty());
    assert!(paths(plan, Access::NoList).is_empty());
    assert!(plan.tcp_connect.is_empty() && plan.tcp_bind.is_empty());
    assert_eq!(plan.sockets, SocketPolicy { unix: false, inet: true, listen: false });
}

/// 4.22: the phase `ssh` has `MAKE_SOCK` on its own folder and the TCP ports of `runner.ssh_ports`.
#[test]
fn p4_22_the_ssh_phase_follows_the_table() {
    let r = rules();
    let ssh = phase(&r, SandboxPhase::Ssh);
    let read = paths(ssh, Access::Read);
    for expected in ["/proc", "/dev/urandom", "/etc/pupitre/ssh/known_hosts"] {
        assert!(read.contains(&expected.to_string()), "{expected}");
    }
    assert!(read.contains(&format!("{RUN}/ssh.json")));
    assert_eq!(paths(ssh, Access::ReadWriteSocket), [format!("{PRIVATE}/ssh")]);
    assert_eq!(ssh.tcp_connect, [22, 2222]);
    assert!(ssh.tcp_bind.is_empty());
    assert_eq!(ssh.sockets, SocketPolicy { unix: true, inet: true, listen: true });
    // Only the broker gets `MAKE_SOCK`.
    for p in SandboxPhase::ALL {
        if p != SandboxPhase::Ssh {
            assert!(phase(&r, p).paths_of(Access::ReadWriteSocket).is_empty(), "{}", p.name());
        }
    }
}

/// 4.22: the signer has no path, no network and no socket.
#[test]
fn the_signer_has_no_right() {
    let r = rules();
    let signer = phase(&r, SandboxPhase::Signer);
    assert!(signer.fs.is_empty() && signer.tcp_connect.is_empty() && signer.tcp_bind.is_empty());
    assert_eq!(signer.sockets, SocketPolicy { unix: false, inet: false, listen: false });
}

/// 4.20: no phase has a TCP bind, and only the broker has a TCP connect.
#[test]
fn only_the_broker_connects() {
    let r = rules();
    for p in SandboxPhase::ALL {
        let rules = phase(&r, p);
        assert!(rules.tcp_bind.is_empty(), "{}", p.name());
        let connects = !rules.tcp_connect.is_empty();
        assert_eq!(connects, p == SandboxPhase::Ssh, "{}", p.name());
    }
}

/// 4.20: the closed list of `/etc`. No phase reads another file or the whole folder.
#[test]
fn the_list_of_etc_is_closed() {
    assert_eq!(
        ETC_FILES,
        [
            "/etc/passwd",
            "/etc/group",
            "/etc/nsswitch.conf",
            "/etc/hosts",
            "/etc/resolv.conf",
            "/etc/gai.conf",
            "/etc/localtime",
            "/etc/ld.so.cache"
        ]
    );
    assert_eq!(ETC_FOLDER, "/etc/ssl");
    let r = rules();
    for p in SandboxPhase::ALL {
        for rule in &phase(&r, p).fs {
            let text = rule.path.to_string_lossy();
            if text.starts_with("/etc") {
                // The operator files of the node (`known_hosts`, the CA file) are named by their own keys.
                let listed = ETC_FILES.contains(&text.as_ref()) || text == ETC_FOLDER;
                let own = text.starts_with("/etc/pupitre/");
                assert!(listed || own, "{}: {text}", p.name());
                assert!(text != "/etc" && text != "/etc/", "the folder /etc is never a rule");
            }
        }
    }
}

/// 4.20: no phase gets a right that makes a socket, a pipe with a name, a device or a link, or the
/// right to reparent, except the folder of the broker. The classes hold no such right by their
/// name; this test checks the classes that the file can hold.
#[test]
fn no_rule_for_a_device_a_link_or_a_world_path() {
    let r = rules();
    for p in SandboxPhase::ALL {
        for rule in &phase(&r, p).fs {
            let text = rule.path.to_string_lossy();
            assert!(
                text != "/" && text != "/dev" && text != "/run" && text != "/home" && text != "/tmp" && text != "/var",
                "{}: {text}",
                p.name()
            );
            if rule.access == Access::ReadWrite || rule.access == Access::Append {
                assert!(!text.starts_with("/usr") && !text.starts_with("/etc"), "{}: {text}", p.name());
            }
        }
    }
}

/// 4.20: a path of `sandbox_read_paths` and `collections_paths` is required, and the system
/// folders that a machine can lack are optional.
#[test]
fn the_optional_paths_are_the_ones_that_a_machine_can_lack() {
    let r = rules();
    let main = phase(&r, SandboxPhase::Main);
    let optional = |path: &str| main.fs.iter().find(|r| r.path == Path::new(path)).map(|r| r.optional);
    assert_eq!(optional("/lib32"), Some(true));
    assert_eq!(optional("/etc/gai.conf"), Some(true));
    assert_eq!(optional("/opt/ansible"), Some(false));
    assert_eq!(optional("/srv/ansible/collections"), Some(false));
    assert_eq!(optional(&format!("{RUN}/copy")), Some(false));
    assert_eq!(optional(&format!("{RUN}/events.jsonl")), Some(false));
    // `vars.json` and `vault-pass` can be absent (4.14, 4.15). `pupitre.json` and `render` never are.
    assert_eq!(optional(&format!("{PRIVATE}/vars.json")), Some(true));
    assert_eq!(optional(&format!("{PRIVATE}/vault-pass")), Some(true));
    assert_eq!(optional(&format!("{PRIVATE}/pupitre.json")), Some(false));
    assert_eq!(optional(&format!("{PRIVATE}/render")), Some(false));
    assert_eq!(optional("/dev/shm"), Some(false));
}

/// 2.4: the canonical form, and the file reads back to the same rules.
#[test]
fn the_file_is_canonical_and_reads_back() {
    let r = rules();
    let bytes = r.to_canonical();
    let text = String::from_utf8(bytes.clone()).unwrap();
    assert!(text.starts_with("{\n  \"mode\": \"landlock\",\n  \"phases\": {\n    \"main\": {"), "{}", &text[..120]);
    assert!(text.ends_with("  \"version\": 1\n}\n"));
    assert_eq!(Rules::parse(&bytes).unwrap(), r);
    // The writer is deterministic.
    assert_eq!(bytes, rules().to_canonical());
    // The reader refuses a form that is not canonical? It reads JSON (2.5); the writer gives the one form.
    let none = {
        let mut s = settings();
        s.sandbox = SandboxMode::NoSandbox;
        Rules::for_run(&s, &RunFolders::of(&s, "r1"))
    };
    assert_eq!(Rules::parse(&none.to_canonical()).unwrap().mode, SandboxMode::NoSandbox);
}

fn replace(bytes: &[u8], from: &str, to: &str) -> Vec<u8> {
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    assert!(text.contains(from), "{from} is not in the text");
    text.replacen(from, to, 1).into_bytes()
}

/// 6.26, closed schema: the reader refuses an unknown member, a missing member, a wrong type, a
/// relative path, a bad port, a duplicate member, an unknown class and an unknown phase.
#[test]
fn the_reader_has_a_closed_schema() {
    let good = rules().to_canonical();
    let cases: Vec<(&str, Vec<u8>, &str)> = vec![
        (
            "unknown member",
            replace(&good, "\"mode\": \"landlock\",", "\"mode\": \"landlock\",\n  \"extra\": 1,"),
            "unknown member \"extra\"",
        ),
        ("version", replace(&good, "\"version\": 1", "\"version\": 2"), "version: expected 1, found 2"),
        ("mode", replace(&good, "\"mode\": \"landlock\"", "\"mode\": \"best\""), "mode: expected"),
        ("mode type", replace(&good, "\"mode\": \"landlock\"", "\"mode\": true"), "mode: expected a string"),
        (
            "class",
            replace(&good, "\"access\": \"read_execute\"", "\"access\": \"execute\""),
            "unknown class \"execute\"",
        ),
        ("relative path", replace(&good, "\"path\": \"/usr\"", "\"path\": \"usr\""), "expected an absolute path"),
        ("optional type", replace(&good, "\"optional\": true", "\"optional\": 1"), "optional: expected a boolean"),
        (
            "port zero",
            replace(&good, "\"tcp_connect\": [\n        22,", "\"tcp_connect\": [\n        0,"),
            "expected a port from 1 to 65535, found 0",
        ),
        (
            "port range",
            replace(&good, "\"tcp_connect\": [\n        22,", "\"tcp_connect\": [\n        65536,"),
            "found 65536",
        ),
        ("phase name", replace(&good, "\"signer\": {", "\"other\": {"), "phases.signer: missing"),
        ("duplicate member", replace(&good, "\"version\": 1", "\"version\": 1,\n  \"version\": 1"), ""),
        ("not JSON", b"mode = landlock".to_vec(), "sandbox.json:"),
        ("an array", b"[]".to_vec(), "expected an object"),
    ];
    for (name, bytes, expected) in cases {
        let error = Rules::parse(&bytes).expect_err(name);
        assert!(error.0.contains(expected), "{name}: {error}");
    }
}

/// 4.20: a rule with a member that the schema does not have stops the sandbox at the read.
#[test]
fn a_rule_with_an_unknown_member_is_refused() {
    let good = rules().to_canonical();
    let bytes = replace(
        &good,
        "\"access\": \"read_execute\",",
        "\"access\": \"read_execute\",\n          \"rights\": \"all\",",
    );
    let error = Rules::parse(&bytes).unwrap_err();
    assert!(error.0.contains("unknown member \"rights\""), "{error}");
    let bytes = replace(&good, "\"inet\": true,", "\"inet\": true,\n        \"packet\": true,");
    assert!(Rules::parse(&bytes).unwrap_err().0.contains("unknown member \"packet\""));
}

/// 4.19, 4.20: the phase comes from the environment that the runner gives. The child has the
/// variable of the events and the helper of the plan has none. A variable `PUPITRE_EVENTS_PHASE` is
/// an error, whatever its value.
#[test]
fn p4_20_the_phase_comes_from_the_environment_of_4_19() {
    assert_eq!(phase_of_environment(None, true), Ok(SandboxPhase::Main));
    assert_eq!(phase_of_environment(None, false), Ok(SandboxPhase::Plan));
    for value in ["main", "plan", "render", "", "signer"] {
        for events in [true, false] {
            assert!(phase_of_environment(Some(value), events).is_err(), "{value:?} {events}");
        }
    }
}

/// 4.21: the command line of the runner.
#[test]
fn the_command_line_of_the_prefix() {
    let (program, args) = sandbox_exec_command(
        Path::new("/usr/local/bin/pupitre"),
        Path::new("/var/lib/pupitre/runner/runs/r1/sandbox.json"),
        Path::new("/opt/ansible/bin/ansible-playbook"),
        &["--inventory".to_string(), "/x/hosts.yml".to_string()],
    );
    assert_eq!(program, PathBuf::from("/usr/local/bin/pupitre"));
    assert_eq!(
        args,
        [
            "sandbox-exec",
            "--rules",
            "/var/lib/pupitre/runner/runs/r1/sandbox.json",
            "--",
            "/opt/ansible/bin/ansible-playbook",
            "--inventory",
            "/x/hosts.yml"
        ]
    );
}

/// The exit codes of `sandbox-exec`.
#[test]
fn the_exit_codes() {
    use std::io::{Error, ErrorKind};
    assert_eq!(EXIT_STEP_FAILED, 125);
    assert_eq!(exit_code_of_start_error(&Error::from(ErrorKind::NotFound)), 127);
    assert_eq!(exit_code_of_start_error(&Error::from(ErrorKind::PermissionDenied)), 126);
}

/// 4.10: the file is written with the mode 0600 in the folder of the run.
#[test]
fn the_file_is_written_in_the_folder_of_the_run() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let mut s = settings();
    s.work_dir = dir.path().to_path_buf();
    let folders = RunFolders::of(&s, "r1");
    std::fs::create_dir_all(&folders.run).unwrap();
    write_rules(&s, &folders).unwrap();
    let path = folders.run.join("sandbox.json");
    assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(read_rules(&path).unwrap(), Rules::for_run(&s, &folders));
    let bad = dir.path().join("bad.json");
    std::fs::write(&bad, b"{}").unwrap();
    assert!(read_rules(&bad).unwrap_err().contains("bad.json"));
}

/// 6.30: `landlock_abi` gives the highest ABI from 1 to 6 that the kernel accepts, 0 when Landlock
/// is off. The start test (6.13) reports the same number.
#[test]
fn p6_30_the_landlock_abi_agrees_with_the_start_test() {
    let abi = landlock_abi();
    assert!(abi <= LANDLOCK_ABI, "the function never gives more than ABI 6: {abi}");
    match probe() {
        Ok(()) => assert_eq!(abi, LANDLOCK_ABI, "the start test passes only with ABI 6"),
        Err(e) => {
            // The start test reports the number of the function when the ABI is too low.
            if abi < LANDLOCK_ABI {
                assert_eq!(e.found_abi, i32::try_from(abi).unwrap());
            }
        }
    }
}
