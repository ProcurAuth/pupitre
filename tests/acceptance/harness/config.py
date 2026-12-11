# SPDX-License-Identifier: MIT OR Apache-2.0
"""The configuration files of the acceptance lab (part 6). Python standard library only.

`build` gives the text of one HCL file for one instance. The text has only literal values and each key that applies
(6.7). The harness checks the file with `check-config` of the real binary (stage `configs`), so a wrong key here is
an error of the harness and never a silent default.
"""

# The paths inside the runner container.
CONFIG_PATH = "/etc/pupitre/pupitre.hcl"
KNOWN_HOSTS_PATH = "/etc/pupitre/known_hosts"
STORE_KEY_PATH = "/run/secrets/pupitre/store-key"
VOLUME_PATH = "/srv/ansible"
STATE_DIR = "/var/lib/pupitre"
SQLITE_PATH = STATE_DIR + "/state.db"
WORK_DIR = STATE_DIR + "/runner"
SECRETS_DIR = "/run/pupitre"
PG_USER_PATH = "/run/secrets/pg/username"
PG_PASSWORD_PATH = "/run/secrets/pg/password"
PG_CA_PATH = "/run/secrets/pg-ca/ca.crt"
PG_SERVER_NAME = "postgres.example.invalid"
VOLUME_ID = "lab"
HISTORY_KEEP = 100
RESCAN_INTERVAL = "5s"
SQLITE_MAX_BYTES = 4294967296

# The modules that the playbooks of the lab use (6.13). A module outside the list makes the analysis refuse the file.
MODULES = (
    "ansible.builtin.command",
    "ansible.builtin.copy",
    "ansible.builtin.debug",
    "ansible.builtin.file",
    "ansible.builtin.meta",
    "ansible.builtin.ping",
    "ansible.builtin.stat",
    "ansible.builtin.systemd_service",
)

KEY_TYPES = ("ed25519", "ecdsa-p256", "ecdsa-p384", "rsa")
RSA_MIN_BITS = 2048
KDF_ROUNDS_MIN = 16

# The defaults of the lab for the runner block. A scenario changes a value with `overrides`.
RUNNER_DEFAULTS = {
    "max_parallel": 4,
    "run_timeout": "30m",
    "signer_lost_grace": "1m",
    "ssh_kex_policy": "prefer",
    "ssh_sign_timeout": "30s",
    "cancel_grace": "5s",
}


# The keys that only the runner node reads. With `runner.execute = false` they are forbidden (6.12).
RUNNER_NODE_KEYS = ("secrets_dir", "ansible_playbook", "known_hosts_file", "ssh_kex_policy", "cancel_grace", "lease_ttl")


def quote(value: str) -> str:
    """An HCL text with the escapes of 6.3."""
    return '"' + value.replace("\\", "\\\\").replace('"', '\\"') + '"'


def hcl_list(items) -> str:
    return "[" + ", ".join(quote(i) if isinstance(i, str) else str(i) for i in items) + "]"


def hcl_value(value) -> str:
    if isinstance(value, bool):
        return "true" if value else "false"
    if isinstance(value, (list, tuple)):
        return hcl_list(value)
    if isinstance(value, int):
        return str(value)
    return quote(value)


def block(name: str, pairs, indent: str = "") -> str:
    """One block with attributes only. `pairs` is a list of (key, value)."""
    width = max(len(k) for k, _ in pairs)
    lines = ["%s%s {" % (indent, name)]
    for key, value in pairs:
        lines.append("%s  %s = %s" % (indent, key.ljust(width), hcl_value(value)))
    lines.append(indent + "}")
    return "\n".join(lines)


def build(
    profile: str,
    allowed_hosts,
    execute: bool = True,
    ansible_python: str = "/opt/ansible/bin/python3",
    ansible_playbook: str = "/opt/ansible/bin/ansible-playbook",
    sandbox: str = "landlock",
    pg_host: str = "postgres.example.invalid",
    runner_overrides: dict = None,
    limits: dict = None,
    server_overrides: dict = None,
    storage_overrides: dict = None,
    playbooks_overrides: dict = None,
    read_only: bool = False,
) -> str:
    """The text of the configuration file of one instance.

    `profile` is `volume` or `postgres`. `execute` says if the instance is able to be the runner node (4.1).
    `read_only` is the value of `storage.read_only`: with `True` the file has no `history_keep` (C18).
    The overrides replace one key of their block, or add an optional key.
    """
    if profile not in ("volume", "postgres"):
        raise ValueError("the profile is volume or postgres")
    server = [("listen", "0.0.0.0:8080"), ("ops_listen", "0.0.0.0:9090"), ("base_path", "/"), ("allowed_hosts", list(allowed_hosts))]
    server = _apply(server, server_overrides)
    parts = [
        block("server", server),
        block("log", [("level", "info")]),
        block("telemetry", [("enabled", False)]),
    ]
    volume = [("inventories_dir", "inventories"), ("playbooks_dir", "playbooks"), ("excluded_dirs", [])]
    if not read_only:
        volume.append(("history_keep", HISTORY_KEEP))
    if profile == "volume":
        volume.insert(0, ("rescan_interval", RESCAN_INTERVAL))
        volume.insert(0, ("path", VOLUME_PATH))
    storage = [
        "storage {",
        "  secret_key_file = %s" % quote(STORE_KEY_PATH),
        "  read_only       = %s" % hcl_value(read_only),
        "",
        block('volume "%s"' % VOLUME_ID, volume, "  "),
        "",
    ]
    if profile == "volume":
        sqlite = _apply([("path", SQLITE_PATH), ("max_bytes", SQLITE_MAX_BYTES)], storage_overrides)
        storage.append(block("sqlite", sqlite, "  "))
    else:
        pg = [
            ("host", pg_host), ("port", 5432), ("database", "pupitre"), ("user_file", PG_USER_PATH),
            ("password_file", PG_PASSWORD_PATH), ("tls_mode", "verify-full"),
            ("ca_file", PG_CA_PATH), ("server_name", PG_SERVER_NAME),
            ("max_connections", 8), ("connect_timeout", "5s"), ("statement_timeout", "10s"), ("poll_interval", "5s"),
        ]
        pg = _apply(pg, storage_overrides)
        if dict(pg)["tls_mode"] == "disable":
            # `ca_file` and `server_name` are forbidden with `disable` (C19).
            pg = [(k, v) for k, v in pg if k not in ("ca_file", "server_name")]
        storage.append("  postgres {")
        width = max(len(k) for k, _ in pg)
        for key, value in pg:
            storage.append("    %s = %s" % (key.ljust(width), hcl_value(value)))
        storage.append("  }")
    storage.append("}")
    parts.append("\n".join(storage))
    parts.append(block("access", [("mode", "open")]))
    runner_pairs = [
        ("enabled", True),
        ("execute", execute),
        ("allow_apply_in_open_mode", True),
        ("max_hosts", 100),
        ("max_parallel", RUNNER_DEFAULTS["max_parallel"]),
        ("work_dir", WORK_DIR),
        ("secrets_dir", SECRETS_DIR),
        ("ansible_playbook", ansible_playbook),
        ("ansible_python", ansible_python),
        ("path", "/usr/local/bin:/usr/bin:/bin"),
        ("known_hosts_file", KNOWN_HOSTS_PATH),
        ("ssh_kex_policy", RUNNER_DEFAULTS["ssh_kex_policy"]),
        ("ssh_sign_timeout", RUNNER_DEFAULTS["ssh_sign_timeout"]),
        ("signer_lost_grace", RUNNER_DEFAULTS["signer_lost_grace"]),
        ("run_timeout", RUNNER_DEFAULTS["run_timeout"]),
        ("cancel_grace", RUNNER_DEFAULTS["cancel_grace"]),
        ("sandbox", sandbox),
        ("sandbox_read_paths", ["/opt/ansible"]),
        ("cgroup", "none"),
        ("collections_paths", []),
        ("key_types", list(KEY_TYPES)),
        ("key_rsa_min_bits", RSA_MIN_BITS),
        ("key_require_passphrase", True),
        ("key_min_kdf_rounds", KDF_ROUNDS_MIN),
        ("server_key_store", True),
        ("browser_key_store", True),
        ("stored_key_max_age", "720h"),
    ]
    if profile == "postgres":
        runner_pairs += [("lease_ttl", "10s"), ("input_ttl", "2m")]
    runner_pairs = _apply(runner_pairs, runner_overrides)
    if not execute:
        # An instance that is never the runner node has no key of the runner node (6.12).
        runner_pairs = [(k, v) for k, v in runner_pairs if k not in RUNNER_NODE_KEYS]
    parts.append(block("runner", runner_pairs))
    parts.append(block("playbooks", _apply([("modules", list(MODULES)), ("lookups", [])], playbooks_overrides)))
    if limits:
        parts.append(block("limits", sorted(limits.items())))
    return "\n\n".join(parts) + "\n"


def _apply(pairs, overrides):
    """Replace the value of each key that `overrides` names, and add the keys that the list lacks."""
    if not overrides:
        return pairs
    result = []
    seen = set()
    for key, value in pairs:
        result.append((key, overrides.get(key, value)))
        seen.add(key)
    for key, value in overrides.items():
        if key not in seen:
            result.append((key, value))
    return result
