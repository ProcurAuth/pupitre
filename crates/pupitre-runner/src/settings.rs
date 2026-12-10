// SPDX-License-Identifier: MIT OR Apache-2.0
//! The settings of the runner node, from the block `runner` of the configuration (6.12).

use std::path::PathBuf;
use std::time::Duration;

use pupitre_core::run::KeyType;

/// The value of `runner.sandbox` (4.20, 6.12).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SandboxMode {
    /// `landlock`: Landlock of ABI 6, the seccomp filter and the other steps of 4.20.
    Landlock,
    /// `none`: no sandbox, with the warning `runner.sandbox_none` (6.17).
    NoSandbox,
}

impl SandboxMode {
    /// The name of the mode.
    pub fn name(self) -> &'static str {
        match self {
            SandboxMode::Landlock => "landlock",
            SandboxMode::NoSandbox => "none",
        }
    }

    /// The mode of a name, or `None`.
    pub fn from_name(name: &str) -> Option<SandboxMode> {
        [SandboxMode::Landlock, SandboxMode::NoSandbox].into_iter().find(|m| m.name() == name)
    }
}

/// The value of `runner.cgroup` (4.19).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CgroupMode {
    /// `delegated`: one leaf cgroup for each run below the delegated subtree.
    Delegated,
    /// `none`: `PR_SET_CHILD_SUBREAPER` and a kill of each descendant (7.11 item 59).
    NoCgroup,
}

impl CgroupMode {
    /// The name of the mode.
    pub fn name(self) -> &'static str {
        match self {
            CgroupMode::Delegated => "delegated",
            CgroupMode::NoCgroup => "none",
        }
    }

    /// The mode of a name, or `None`.
    pub fn from_name(name: &str) -> Option<CgroupMode> {
        [CgroupMode::Delegated, CgroupMode::NoCgroup].into_iter().find(|m| m.name() == name)
    }
}

/// The block `runner.plan`: the limits of the helper of the plan (10.23).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlanLimits {
    /// `runner.plan.timeout`
    pub timeout: Duration,
    /// `runner.plan.max_memory` (`RLIMIT_AS`)
    pub max_memory: u64,
    /// `runner.plan.max_bytes` (`RLIMIT_FSIZE`, and the bytes of one outline and of one plan)
    pub max_bytes: u64,
    /// `runner.plan.max_files`
    pub max_files: u32,
    /// `runner.plan.max_steps`
    pub max_steps: u32,
    /// `runner.plan.max_uses_per_step`
    pub max_uses_per_step: u32,
}

impl Default for PlanLimits {
    /// The defaults of 10.24.
    fn default() -> PlanLimits {
        PlanLimits {
            timeout: Duration::from_secs(60),
            max_memory: 1_073_741_824,
            max_bytes: 8_388_608,
            max_files: 2000,
            max_steps: 5000,
            max_uses_per_step: 256,
        }
    }
}

/// The value of `runner.ssh_kex_policy` (4.22, 6.12).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KexPolicy {
    /// `prefer`: the broker offers `mlkem768x25519-sha256` first, then the classical methods.
    Prefer,
    /// `require`: the broker offers only `mlkem768x25519-sha256`.
    Require,
}

impl KexPolicy {
    /// The name of the policy.
    pub fn name(self) -> &'static str {
        match self {
            KexPolicy::Prefer => "prefer",
            KexPolicy::Require => "require",
        }
    }

    /// The policy of a name, or `None`.
    pub fn from_name(name: &str) -> Option<KexPolicy> {
        [KexPolicy::Prefer, KexPolicy::Require].into_iter().find(|p| p.name() == name)
    }
}

/// The most SSH hosts of one run: the upper end of the range of `runner.max_hosts` (4.4, 6.12). The broker reads at most
/// this count in `ssh.json`, and the signer reads at most this count in its input. One constant for both (4.23).
pub const MAX_HOSTS: usize = 1_000;

/// The typed keys of the block `runner` (6.12), one field for each key. The configuration module
/// of the binary builds this structure one time at start. A key with a default in 6.12 has that
/// value in the structure. The structure has no `Default`: a key with no default in 6.12 has no
/// value that the code could invent. A key that exists in one profile only, or only under a
/// condition of 6.12, is an `Option`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// `runner.enabled`
    pub enabled: bool,
    /// `runner.execute`
    pub execute: bool,
    /// `runner.allow_apply_in_open_mode`
    pub allow_apply_in_open_mode: bool,
    /// `runner.max_hosts` (4.4)
    pub max_hosts: u32,
    /// `runner.max_parallel` (4.6)
    pub max_parallel: u32,
    /// `runner.runs_keep` (2.22)
    pub runs_keep: u32,
    /// `runner.work_dir`: the folders of the runs (4.11)
    pub work_dir: PathBuf,
    /// `runner.secrets_dir`: the base of the private folders on `tmpfs` (4.18)
    pub secrets_dir: PathBuf,
    /// `runner.ansible_playbook`: the one program that the runner starts (4.21)
    pub ansible_playbook: PathBuf,
    /// `runner.ansible_python`: the interpreter of ansible-core and of the helper (10.3)
    pub ansible_python: PathBuf,
    /// `runner.path`: the `PATH` of the child (4.19)
    pub path: String,
    /// `runner.known_hosts_file` (4.22)
    pub known_hosts_file: PathBuf,
    /// `runner.run_timeout` (4.30)
    pub run_timeout: Duration,
    /// `runner.forks` (4.12)
    pub forks: u32,
    /// `runner.cancel_grace` (4.29)
    pub cancel_grace: Duration,
    /// `runner.lease_ttl` (2.21, 4.7). `None` in the profile `volume`.
    pub lease_ttl: Option<Duration>,
    /// `runner.input_ttl` (2.25, 4.9). `None` in the profile `volume`.
    pub input_ttl: Option<Duration>,
    /// `runner.max_log_bytes` (4.27)
    pub max_log_bytes: u64,
    /// `runner.max_events` (4.27)
    pub max_events: u64,
    /// `runner.max_event_bytes` (4.25)
    pub max_event_bytes: u64,
    /// `runner.sandbox` (4.20)
    pub sandbox: SandboxMode,
    /// `runner.sandbox_read_paths` (4.20)
    pub sandbox_read_paths: Vec<PathBuf>,
    /// `runner.cgroup` (4.21)
    pub cgroup: CgroupMode,
    /// `runner.run_max_pids` (4.21)
    pub run_max_pids: u32,
    /// `runner.run_max_memory` (4.21)
    pub run_max_memory: u64,
    /// `runner.ssh_ports` (4.4, 4.22)
    pub ssh_ports: Vec<u16>,
    /// `runner.ssh_connect_timeout` (4.22)
    pub ssh_connect_timeout: Duration,
    /// `runner.ssh_kex_policy` (4.22)
    pub ssh_kex_policy: KexPolicy,
    /// `runner.ssh_sign_timeout` (4.23)
    pub ssh_sign_timeout: Duration,
    /// `runner.signer_lost_grace` (4.24, 4.29)
    pub signer_lost_grace: Duration,
    /// `runner.collections_paths` (4.12). An empty list gives the collections of ansible-core only.
    pub collections_paths: Vec<PathBuf>,
    /// `runner.key_types` (4.4, 11.2)
    pub key_types: Vec<KeyType>,
    /// `runner.key_rsa_min_bits` (4.4, 11.2). `None` when `key_types` has no `rsa`.
    pub key_rsa_min_bits: Option<u32>,
    /// `runner.stored_key_max_age` (5.25, 11.5). `None` when both key stores are off.
    pub stored_key_max_age: Option<Duration>,
    /// `runner.key_require_passphrase` (11.2)
    pub key_require_passphrase: bool,
    /// `runner.key_min_kdf_rounds` (11.2)
    pub key_min_kdf_rounds: u32,
    /// `runner.server_key_store` (5.25, 11.6)
    pub server_key_store: bool,
    /// `runner.browser_key_store` (11.6)
    pub browser_key_store: bool,
    /// The block `runner.plan` (10.23)
    pub plan: PlanLimits,
}

/// The keys that the helper of the plan needs (10.3, 6.12). Each instance with `runner.enabled = true` runs the
/// helper, also with `runner.execute = false`. So these keys are keys of each instance. The helper runs with the
/// bounds of a run: the cgroup leaf of a plan has `runner.run_max_pids` and `runner.run_max_memory`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelperSettings {
    /// `runner.work_dir`: the folder `plans` is below it (10.3)
    pub work_dir: PathBuf,
    /// `runner.ansible_python`: the interpreter that runs the helper (10.3)
    pub ansible_python: PathBuf,
    /// `runner.path`: the `PATH` of the helper (4.19)
    pub path: String,
    /// `runner.sandbox` (4.20)
    pub sandbox: SandboxMode,
    /// `runner.sandbox_read_paths` (4.20)
    pub sandbox_read_paths: Vec<PathBuf>,
    /// `runner.collections_paths` (4.12)
    pub collections_paths: Vec<PathBuf>,
    /// `runner.cgroup` (4.21)
    pub cgroup: CgroupMode,
    /// `runner.run_max_pids` (4.21)
    pub run_max_pids: u32,
    /// `runner.run_max_memory` (4.21)
    pub run_max_memory: u64,
    /// The block `runner.plan` (10.23)
    pub plan: PlanLimits,
}

impl Settings {
    /// The keys that the helper of the plan needs.
    pub fn helper(&self) -> HelperSettings {
        HelperSettings {
            work_dir: self.work_dir.clone(),
            ansible_python: self.ansible_python.clone(),
            path: self.path.clone(),
            sandbox: self.sandbox,
            sandbox_read_paths: self.sandbox_read_paths.clone(),
            collections_paths: self.collections_paths.clone(),
            cgroup: self.cgroup,
            run_max_pids: self.run_max_pids,
            run_max_memory: self.run_max_memory,
            plan: self.plan,
        }
    }
}
