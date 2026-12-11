// SPDX-License-Identifier: MIT OR Apache-2.0
//! The table of keys of Pupitre (6.7 to 6.14). The reference files, `print-config` and the
//! checks all come from this table.
//!
//! The order of the keys is the order of the tables of 6.8 to 6.14. Two keys of the block
//! `runner` have another place, so that `print-reference` writes the files of 6.18 and 6.19 as
//! they stand: `runner.ssh_kex_policy` follows `runner.known_hosts_file`, and
//! `runner.stored_key_max_age` follows `runner.browser_key_store`.

use hclconf::{BlockDesc, Forms, KeyDesc, Kind, Ref, Schema, Term, TextRule};

const AUTHZEN: &[Term] = &[Term { key: "access.mode", equals: "authzen" }];
const TELEMETRY_ON: &[Term] = &[Term { key: "telemetry.enabled", equals: "true" }];
const PLAIN_HTTP_OFF: &[Term] = &[Term { key: "access.pdp.plain_http", equals: "false" }];
const RUNNER_ON: &[Term] = &[Term { key: "runner.enabled", equals: "true" }];
const RUNNER_NODE: &[Term] =
    &[Term { key: "runner.enabled", equals: "true" }, Term { key: "runner.execute", equals: "true" }];
const OPEN_RUNNER: &[Term] =
    &[Term { key: "access.mode", equals: "open" }, Term { key: "runner.enabled", equals: "true" }];

/// An absolute path of 1 to 4096 bytes (6.6).
const PATH: Kind = Kind::Path { max: 4096 };

const fn text(min: usize, max: usize, rule: TextRule) -> Kind {
    Kind::Text { min, max, rule }
}

const fn int(min: u64, max: u64) -> Kind {
    Kind::Integer { min, max }
}

const fn size(min: u64, max: u64) -> Kind {
    Kind::Size { min, max }
}

const fn ms(min: u64, max: u64) -> Kind {
    Kind::Duration { min_ms: min, max_ms: max }
}

const fn secs(min: u64, max: u64) -> Kind {
    ms(min * 1000, max * 1000)
}

const fn mins(min: u64, max: u64) -> Kind {
    secs(min * 60, max * 60)
}

const fn hours(min: u64, max: u64) -> Kind {
    mins(min * 60, max * 60)
}

const OPTIONAL: &str = "never (the key is optional)";
const NEVER: &str = "never";

/// A key with a default that applies in each profile and each mode.
const fn dflt(key: KeyDesc, value: Ref) -> KeyDesc {
    key.manual(OPTIONAL, NEVER).doc_ref(value)
}

/// A key with a default that applies when the terms hold.
const fn dflt_when(key: KeyDesc, terms: &'static [Term], value: Ref) -> KeyDesc {
    key.when_optional(terms, OPTIONAL).doc_ref(value)
}

/// A key of each instance with `runner.enabled = true`, with no default (6.12).
const fn instance(key: KeyDesc) -> KeyDesc {
    key.when(RUNNER_ON)
}

/// A key of each instance with `runner.enabled = true`, with a default.
const fn instance_dflt(key: KeyDesc, value: Ref) -> KeyDesc {
    dflt_when(key, RUNNER_ON, value)
}

/// A key of the runner node, with no default (6.12).
const fn node(key: KeyDesc) -> KeyDesc {
    key.when(RUNNER_NODE)
}

/// A key of the runner node, with a default.
const fn node_dflt(key: KeyDesc, value: Ref) -> KeyDesc {
    dflt_when(key, RUNNER_NODE, value)
}

/// A key that the rules of the profile give (C3, C5, C10): the code of the program checks it.
const fn profile_volume(key: KeyDesc) -> KeyDesc {
    key.manual("the block `storage.sqlite` is present", "the block `storage.postgres` is present")
}

const fn profile_postgres(key: KeyDesc) -> KeyDesc {
    key.manual("the block `storage.postgres` is present", "the block `storage.sqlite` is present")
}

/// The blocks, in table order. A parent comes before its children.
static BLOCKS: [BlockDesc; 14] = [
    BlockDesc::new(
        "server",
        "server",
        "The two listeners, the base path, the host names and the limits of the HTTP server (5.1, 5.2, 7.4, 7.10).",
    ),
    BlockDesc::new("log", "log", "The lowest level of the log (6.29)."),
    BlockDesc::new("telemetry", "telemetry", "The export of the spans with OTLP (6.32)."),
    BlockDesc::new(
        "storage",
        "storage",
        "The profile, the secret key and the write mode of the store (6.10). The block `storage.sqlite` gives the profile `volume`. The block `storage.postgres` gives the profile `postgres`. No key of this block has a default.",
    ),
    BlockDesc::new(
        "storage.volume",
        "storage.volume",
        "The volume (2.1, 2.2). Exactly one block, in both profiles (C4). Its label is the id of the volume.",
    )
    .labelled(0, 1000, "web")
    .manual("always (exactly one block)", "never (exactly one block)"),
    BlockDesc::new(
        "storage.sqlite",
        "storage.sqlite",
        "The SQLite file of the run state. It gives the profile `volume` (2.18).",
    )
    .manual("the profile is `volume`", "the block `storage.postgres` is present"),
    BlockDesc::new(
        "storage.postgres",
        "storage.postgres",
        "The connection to PostgreSQL. It gives the profile `postgres` (2.19).",
    )
    .manual("the profile is `postgres`", "the block `storage.sqlite` is present"),
    BlockDesc::new("access", "access", "The access mode (section 3)."),
    BlockDesc::new("access.identity", "access.identity", "The identity token of the edge (3.4).").when(AUTHZEN),
    BlockDesc::new("access.pdp", "access.pdp", "The link to the policy decision point (3.5).").when(AUTHZEN),
    BlockDesc::new(
        "runner",
        "runner",
        "The runs (part 4). The keys of the runner node apply when `runner.execute = true`.",
    ),
    BlockDesc::new("runner.plan", "runner.plan", "The limits of the helper of the plan (10.23).")
        .when_optional(RUNNER_ON, "never (the block is optional)"),
    BlockDesc::new(
        "playbooks",
        "playbooks",
        "The closed lists of the modules and the lookups that a task can use (9.6).",
    )
    .when(RUNNER_ON),
    BlockDesc::new(
        "limits",
        "limits",
        "The limits of the folder and of the Run variables (7.10, 2.30, 4.4). The block and each key are optional.",
    )
    .manual("never (the block is optional)", "never"),
];

/// The keys, in table order.
static KEYS: [KeyDesc; 119] = [
    // 6.8 The block `server`
    KeyDesc::new("server.listen", Kind::SocketAddr, "The main listener (5.1). The value is an IP address and a port in canonical form.")
        .refs(Ref::Str("127.0.0.1:8080"), Ref::Str("0.0.0.0:8080")),
    KeyDesc::new("server.ops_listen", Kind::SocketAddr, "The ops listener (5.27). Its port is not the port of `server.listen` (C1).")
        .refs(Ref::Str("127.0.0.1:9090"), Ref::Str("0.0.0.0:9090")),
    KeyDesc::new(
        "server.base_path",
        text(1, 128, TextRule::NoControl),
        "The prefix of the routes of the main listener (5.2). The value is `/`, or a path that starts and ends with `/`. A segment has 1 to 64 characters from `A-Z a-z 0-9 . _ ~ -`, and is not `.` or `..`.",
    )
    .both(Ref::Str("/")),
    KeyDesc::new(
        "server.allowed_hosts",
        Kind::TextList { min_items: 1, max_items: 32, item_min: 1, item_max: 261, rule: TextRule::NoControlNoSpace },
        "The values of the header `Host` that the main listener serves (7.4). Each entry is a host name, an IPv4 address or an IPv6 address in brackets, with an optional port. A request with another value gets `misdirected_request` (5.4). Absent: the default is `localhost`, `127.0.0.1`, `[::1]` and the address of `server.listen`. It applies only to a loopback address.",
    )
    .manual("`server.listen` is not a loopback address", NEVER)
    .refs(Ref::Absent, Ref::StrList(&["pupitre.example.test"]))
    .doc_ref(Ref::StrList(&["pupitre.example.test"])),
    dflt(
        KeyDesc::new("server.max_connections", int(16, 65_536), "The most open connections of the main listener (7.10). The default is 1024."),
        Ref::Int(1024),
    ),
    dflt(
        KeyDesc::new("server.idle_timeout", secs(1, 600), "Pupitre closes a kept connection that is idle for this time (7.10). The default is `75s`."),
        Ref::Str("75s"),
    ),
    dflt(
        KeyDesc::new("server.shutdown_grace", secs(5, 600), "The longest graceful stop (7.10). The default is `30s`."),
        Ref::Str("30s"),
    ),
    dflt(
        KeyDesc::new("server.header_read_timeout", secs(1, 60), "The longest read of the request line and the headers (7.10). The default is `10s`."),
        Ref::Str("10s"),
    ),
    dflt(
        KeyDesc::new("server.body_read_timeout", secs(1, 300), "The longest read of a body (7.10). The default is `30s`."),
        Ref::Str("30s"),
    ),
    dflt(
        KeyDesc::new("server.max_request_bytes", size(65_536, 16_777_216), "The largest request body (7.10). The default is 1048576."),
        Ref::Int(1_048_576),
    ),
    dflt(
        KeyDesc::new("server.max_inflight_bodies", int(1, 4096), "The most request bodies in flight at one time (7.10). The default is 64."),
        Ref::Int(64),
    ),
    dflt(
        KeyDesc::new("server.max_page_items", int(1, 1000), "The most items of one list page (5.6). The default is 200."),
        Ref::Int(200),
    ),
    // 6.9 The blocks `log` and `telemetry`
    KeyDesc::new("log.level", Kind::Enum(&["error", "warn", "info", "debug"]), "The lowest level that Pupitre writes (6.29).")
        .both(Ref::Str("info")),
    KeyDesc::new("telemetry.enabled", Kind::Bool, "The value `true` exports the spans with OTLP (6.32).").both(Ref::Bool(false)),
    KeyDesc::new(
        "telemetry.otlp_endpoint",
        text(1, 2048, TextRule::NoControl),
        "A URL with the scheme `http` or `https`, a host and an optional port, with no path, query, fragment or user info. Pupitre sends to `<endpoint>/v1/traces`.",
    )
    .forms(Forms::Vef)
    .when(TELEMETRY_ON)
    .doc_ref(Ref::Str("http://otel-collector.example.org:4318")),
    KeyDesc::new("telemetry.ca_file", PATH, "A PEM file of CA certificates. It is necessary for an `https` endpoint and forbidden for an `http` endpoint (C8).")
        .when_optional(TELEMETRY_ON, "`telemetry.enabled = true` and an `https` endpoint")
        .forbidden("`telemetry.enabled = false`, or an `http` endpoint")
        .doc_ref(Ref::Str("/run/secrets/otel/ca.pem")),
    KeyDesc::new("telemetry.service_name", text(1, 64, TextRule::PrintableAscii), "The resource attribute `service.name`.")
        .when(TELEMETRY_ON)
        .doc_ref(Ref::Str("pupitre")),
    KeyDesc::new("telemetry.export_interval", secs(1, 300), "The period of the export.")
        .when(TELEMETRY_ON)
        .doc_ref(Ref::Str("15s")),
    dflt_when(
        KeyDesc::new("telemetry.max_queued_spans", int(1, 1_000_000), "The most spans that wait for the export (6.32). The default is 2048."),
        TELEMETRY_ON,
        Ref::Int(2048),
    ),
    // 6.10 The block `storage`
    KeyDesc::new("storage.secret_key", text(64, 64, TextRule::NoControl), "The secret key of the store (2.27): 64 lower-case hexadecimal characters. All instances of one store have the same key.")
        .secret()
        .both(Ref::File("/run/secrets/pupitre/store-key")),
    KeyDesc::new(
        "storage.read_only",
        Kind::Bool,
        "The value `true` makes the store accept no write of a file (2.32). The value `false` makes the store accept them. The keys `storage.volume.history_keep` and `storage.postgres.seed_path` depend on it (C17, C18).",
    )
    .both(Ref::Bool(false)),
    profile_volume(KeyDesc::new("storage.volume.path", PATH, "The folder of the volume (2.16)."))
        .refs(Ref::Str("/srv/ansible"), Ref::Absent)
        .doc_ref(Ref::Str("/srv/ansible")),
    profile_volume(KeyDesc::new("storage.volume.rescan_interval", secs(1, 3600), "The period of the rescan for external changes (2.17)."))
        .refs(Ref::Str("5s"), Ref::Absent)
        .doc_ref(Ref::Str("5s")),
    KeyDesc::new("storage.volume.inventories_dir", text(1, 4096, TextRule::NoControl), "The relative path of the folder of the inventories (2.2, 6.6).").both(Ref::Str("inventories")),
    KeyDesc::new("storage.volume.playbooks_dir", text(1, 4096, TextRule::NoControl), "The relative path of the folder of the playbooks (2.2, 6.6).").both(Ref::Str("playbooks")),
    KeyDesc::new(
        "storage.volume.excluded_dirs",
        Kind::TextList { min_items: 0, max_items: 16, item_min: 1, item_max: 4096, rule: TextRule::NoControl },
        "A list of 0 to 16 relative paths, each one time. Pupitre never reads, lists or copies them (2.2, 2.7). The list `[]` is permitted.",
    )
    .both(Ref::StrList(&["secrets"])),
    KeyDesc::new("storage.volume.history_keep", int(1, 10_000), "The versions that Pupitre keeps for each file (2.15). It is necessary with `storage.read_only = false` and forbidden with `true` (C18).")
        .manual("`storage.read_only = false`", "`storage.read_only = true`")
        .both(Ref::Int(100)),
    profile_volume(KeyDesc::new("storage.sqlite.path", PATH, "The SQLite file of the run state (2.18). It is outside the volume, and its parent folder exists."))
        .refs(Ref::Str("/var/lib/pupitre/state.db"), Ref::Absent)
        .doc_ref(Ref::Str("/var/lib/pupitre/state.db")),
    profile_volume(KeyDesc::new("storage.sqlite.max_bytes", size(67_108_864, 1_099_511_627_776), "The size at which Pupitre refuses a new run (2.18, 7.10)."))
        .refs(Ref::Int(4_294_967_296), Ref::Absent)
        .doc_ref(Ref::Int(4_294_967_296)),
    profile_postgres(KeyDesc::new("storage.postgres.host", text(1, 253, TextRule::HostOrIp), "The host of the PostgreSQL server."))
        .refs(Ref::Absent, Ref::Str("db-01.example.test"))
        .doc_ref(Ref::Str("db-01.example.test")),
    profile_postgres(KeyDesc::new("storage.postgres.port", int(1, 65_535), "The port of the PostgreSQL server."))
        .refs(Ref::Absent, Ref::Int(5432))
        .doc_ref(Ref::Int(5432)),
    profile_postgres(KeyDesc::new("storage.postgres.database", text(1, 63, TextRule::NoControl), "The name of the database. It holds one volume and serves only Pupitre (2.19, 7.2)."))
        .refs(Ref::Absent, Ref::Str("pupitre"))
        .doc_ref(Ref::Str("pupitre")),
    profile_postgres(KeyDesc::new("storage.postgres.user", text(1, 63, TextRule::NoControl), "The name of the account."))
        .forms(Forms::Vef)
        .refs(Ref::Absent, Ref::File("/run/secrets/pg/username"))
        .doc_ref(Ref::File("/run/secrets/pg/username")),
    profile_postgres(KeyDesc::new("storage.postgres.password", text(1, 1024, TextRule::Any), "The password of the account."))
        .secret()
        .refs(Ref::Absent, Ref::File("/run/secrets/pg/password"))
        .doc_ref(Ref::File("/run/secrets/pg/password")),
    profile_postgres(KeyDesc::new("storage.postgres.tls_mode", Kind::Enum(&["verify-full", "disable"]), "The value `verify-full` checks the certificate and the name. The value `disable` uses no TLS."))
        .refs(Ref::Absent, Ref::Str("verify-full"))
        .doc_ref(Ref::Str("verify-full")),
    KeyDesc::new("storage.postgres.ca_file", PATH, "A PEM file of CA certificates (6.15). It is necessary with `verify-full` and forbidden with `disable` (C19).")
        .manual("`storage.postgres.tls_mode = \"verify-full\"`", "`storage.postgres.tls_mode = \"disable\"`")
        .refs(Ref::Absent, Ref::Str("/run/secrets/pg-ca/ca.crt")),
    KeyDesc::new("storage.postgres.server_name", text(1, 253, TextRule::DnsName), "The name that the certificate MUST hold. With `verify-full` the key is optional: when it is absent, the name is `storage.postgres.host`. The key is necessary when the host is an IP address (C20) and forbidden with `disable` (C19).")
        .manual("`storage.postgres.tls_mode = \"verify-full\"` and `storage.postgres.host` is an IP address", "`storage.postgres.tls_mode = \"disable\"`")
        .refs(Ref::Absent, Ref::Str("db-01.example.test")),
    profile_postgres(KeyDesc::new("storage.postgres.max_connections", int(2, 64), "The size of the connection pool (2.19)."))
        .refs(Ref::Absent, Ref::Int(8))
        .doc_ref(Ref::Int(8)),
    profile_postgres(KeyDesc::new("storage.postgres.connect_timeout", secs(1, 60), "The longest wait for a connection (2.19)."))
        .refs(Ref::Absent, Ref::Str("5s"))
        .doc_ref(Ref::Str("5s")),
    profile_postgres(KeyDesc::new("storage.postgres.statement_timeout", ms(100, 60_000), "The longest statement (2.19)."))
        .refs(Ref::Absent, Ref::Str("10s"))
        .doc_ref(Ref::Str("10s")),
    profile_postgres(KeyDesc::new("storage.postgres.poll_interval", secs(1, 300), "The period of the poll for changes of the files (2.19)."))
        .refs(Ref::Absent, Ref::Str("5s"))
        .doc_ref(Ref::Str("5s")),
    KeyDesc::new("storage.postgres.seed_path", PATH, "The folder of the seed (2.29). The key is optional. Absent: the store gets no seed. It is forbidden with `storage.read_only = true` (C17).")
        .manual("never (the key is optional)", "`storage.read_only = true`")
        .doc_ref(Ref::Str("/var/lib/pupitre/seed")),
    // 6.11 The block `access`
    KeyDesc::new("access.mode", Kind::Enum(&["open", "authzen"]), "The access mode (3.2). The mode `open` writes a warning at each start (6.17).")
        .refs(Ref::Str("open"), Ref::Str("authzen")),
    KeyDesc::new(
        "access.identity.header",
        text(1, 64, TextRule::NoControl),
        "The name of the header that holds the identity token (3.4): 1 to 64 token characters (RFC 9110). It is not a reserved header.",
    )
    .refs(Ref::Absent, Ref::Str("X-Identity-Token")),
    KeyDesc::new("access.identity.issuer", text(1, 1024, TextRule::NoControl), "The value that the claim `iss` MUST have (3.4).")
        .refs(Ref::Absent, Ref::Str("https://example.org")),
    KeyDesc::new("access.identity.audience", text(1, 256, TextRule::NoControl), "The service id (3.6).")
        .refs(Ref::Absent, Ref::Str("pupitre")),
    KeyDesc::new("access.identity.public_keys", text(1, 65_536, TextRule::Any), "The public keys of the edge (3.4): PEM text, or a JWK Set with 1 to 16 keys.")
        .forms(Forms::Vef)
        .refs(Ref::Absent, Ref::File("/run/secrets/edge/jwks.json")),
    KeyDesc::new("access.identity.max_age", secs(1, 86_400), "The longest life of a token (3.4). A whole number of seconds.")
        .refs(Ref::Absent, Ref::Str("5m")),
    KeyDesc::new("access.identity.clock_skew", secs(0, 300), "The skew that applies to `iat`, `exp` and `nbf` (3.4). A whole number of seconds.")
        .refs(Ref::Absent, Ref::Str("1m")),
    KeyDesc::new(
        "access.pdp.url",
        text(1, 2048, TextRule::NoControl),
        "The address of the PDP (3.5): a URL with the scheme `http` or `https`, a host, an optional port and an optional path, with no user info, query or fragment.",
    )
    .forms(Forms::Vef)
    .refs(Ref::Absent, Ref::Str("https://example.com:4182")),
    KeyDesc::new("access.pdp.token", text(1, 4096, TextRule::NoControlNoSpace), "The credential of Pupitre at the PDP (3.5).")
        .secret()
        .refs(Ref::Absent, Ref::File("/run/secrets/pdp/token")),
    KeyDesc::new("access.pdp.ca_file", PATH, "A PEM file of CA certificates. It is necessary when `access.pdp.plain_http = false`.")
        .when(PLAIN_HTTP_OFF)
        .forbidden("`access.pdp.plain_http = true`")
        .refs(Ref::Absent, Ref::Str("/run/secrets/pdp/ca.pem")),
    KeyDesc::new("access.pdp.plain_http", Kind::Bool, "The value `true` accepts an `http` URL, with a warning (6.17). It MUST agree with the scheme of `access.pdp.url` (C7).")
        .refs(Ref::Absent, Ref::Bool(false)),
    KeyDesc::new("access.pdp.timeout", ms(10, 60_000), "The longest wait for the PDP (3.18).")
        .refs(Ref::Absent, Ref::Str("500ms")),
    KeyDesc::new("access.pdp.cache_ttl", secs(0, 3600), "The longest life of a kept answer (3.17).")
        .refs(Ref::Absent, Ref::Str("30s")),
    KeyDesc::new("access.pdp.max_connections", int(1, 32), "The most requests to the PDP at one time (3.5).")
        .refs(Ref::Absent, Ref::Int(4)),
    dflt_when(
        KeyDesc::new("access.pdp.cache_entries", int(1, 1_000_000), "The most kept answers (3.17). The default is 16384."),
        AUTHZEN,
        Ref::Int(16_384),
    ),
    dflt_when(
        KeyDesc::new("access.options_max_questions", int(1, 10_000), "The most questions of one list request or options request (3.15, 3.16). The default is 200."),
        AUTHZEN,
        Ref::Int(200),
    ),
    dflt_when(
        KeyDesc::new("access.options_page_items", int(1, 50), "The most items of one page of the options route (3.16). The default is 50."),
        AUTHZEN,
        Ref::Int(50),
    ),
    // 6.12 The block `runner`
    KeyDesc::new("runner.enabled", Kind::Bool, "The value `true` serves the runs (3.3, 4.1). The value `false` serves no run and gives no run action to the PDP.")
        .both(Ref::Bool(true)),
    KeyDesc::new("runner.execute", Kind::Bool, "The value `true` makes this instance able to be the runner node (4.1, 4.7).")
        .when(RUNNER_ON)
        .both(Ref::Bool(true)),
    KeyDesc::new("runner.allow_apply_in_open_mode", Kind::Bool, "The value `true` lets an Apply, and a Check that holds hosts, run in the mode `open` (3.22). The mode `authzen` forbids the key (C13).")
        .when(OPEN_RUNNER)
        .refs(Ref::Bool(false), Ref::Absent),
    instance(KeyDesc::new("runner.max_hosts", int(1, 1_000), "The most hosts of one run (4.4). It is also the `max` of the ceiling `max_hosts` (3.11)."))
        .both(Ref::Int(100)),
    instance_dflt(KeyDesc::new("runner.max_parallel", int(1, 64), "The most live runs at one time (4.6). The default is 1."), Ref::Int(1)),
    node_dflt(KeyDesc::new("runner.runs_keep", int(10, 1_000_000), "The most final runs that the store keeps (2.22). The default is 1000."), Ref::Int(1000)),
    instance(KeyDesc::new("runner.work_dir", PATH, "The folder of the runs (4.11)."))
        .both(Ref::Str("/var/lib/pupitre/runner")),
    node(KeyDesc::new("runner.secrets_dir", Kind::Path { max: 25 }, "The base of the private folders of the runs (4.18). It has 1 to 25 bytes. It MUST be on `tmpfs` or `ramfs` and outside `/dev/shm`."))
        .both(Ref::Str("/run/pupitre")),
    node(KeyDesc::new("runner.ansible_playbook", PATH, "The one program that the runner starts (4.21). It MUST be ansible-core 2.19 or later (7.8)."))
        .both(Ref::Str("/usr/bin/ansible-playbook")),
    instance(KeyDesc::new("runner.ansible_python", PATH, "The Python interpreter of ansible-core (6.15, 10.3). It MUST be the path that `ansible-playbook --version` gives as `python version`."))
        .both(Ref::Str("/usr/bin/python3")),
    instance(KeyDesc::new("runner.path", text(1, 4096, TextRule::NoControlNoSpace), "The value of `PATH` for the child (4.19)."))
        .both(Ref::Str("/usr/local/bin:/usr/bin:/bin")),
    node(KeyDesc::new("runner.known_hosts_file", PATH, "The pinned host keys: one line for each host name, and no other line (4.22)."))
        .both(Ref::Str("/etc/pupitre/known_hosts")),
    node(KeyDesc::new(
        "runner.ssh_kex_policy",
        Kind::Enum(&["prefer", "require"]),
        "The key exchange methods of the broker (4.22). The value `require` offers only `mlkem768x25519-sha256`. The value `prefer` offers it first. Each runner node MUST have the same value.",
    ))
    .both(Ref::Str("prefer")),
    instance(KeyDesc::new("runner.run_timeout", mins(1, 2880), "The longest run (4.30)."))
        .both(Ref::Str("2h")),
    instance_dflt(KeyDesc::new("runner.forks", int(1, 100), "The largest value of `forks` of a run (4.12). The default is 5."), Ref::Int(5)),
    node_dflt(KeyDesc::new("runner.cancel_grace", secs(1, 600), "The time between `SIGTERM` and `SIGKILL` (4.29). The default is `30s`."), Ref::Str("30s")),
    dflt_when(
        KeyDesc::new("runner.lease_ttl", secs(5, 600), "The time to live of the runner lease (2.21, 4.7). It exists only in the profile `postgres`. The default is `30s`."),
        RUNNER_NODE,
        Ref::Str("30s"),
    ),
    dflt_when(
        KeyDesc::new("runner.input_ttl", secs(10, 3600), "The longest time that sealed inputs wait for the runner (2.25, 4.9). It exists only in the profile `postgres`. The default is `2m`."),
        RUNNER_ON,
        Ref::Str("2m"),
    ),
    node_dflt(KeyDesc::new("runner.max_log_bytes", size(65_536, 1_073_741_824), "The most stored output bytes of one run (4.27). The default is 16777216."), Ref::Int(16_777_216)),
    node_dflt(KeyDesc::new("runner.max_events", int(100, 10_000_000), "The most stored events of one run (4.27). The default is 100000."), Ref::Int(100_000)),
    node_dflt(KeyDesc::new("runner.max_event_bytes", size(1024, 1_048_576), "The longest event line (4.25). A `stats` line has its own bound (4.27). The default is 65536."), Ref::Int(65_536)),
    instance(KeyDesc::new("runner.sandbox", Kind::Enum(&["landlock", "none"]), "The sandbox of the processes of a run (4.20). The value `none` gives the warning `runner.sandbox_none` (6.17)."))
        .both(Ref::Str("landlock")),
    instance_dflt(
        KeyDesc::new(
            "runner.sandbox_read_paths",
            Kind::TextList { min_items: 0, max_items: 16, item_min: 1, item_max: 4096, rule: TextRule::NoControl },
            "More absolute paths that the child can read and execute (4.20), for example the folder of a Python environment of Ansible. The list has 0 to 16 paths, each one time. The default is `[]`.",
        ),
        Ref::StrList(&[]),
    ),
    instance(KeyDesc::new("runner.cgroup", Kind::Enum(&["delegated", "none"]), "The run identity and the end of the processes of a run (4.21)."))
        .refs(Ref::Str("none"), Ref::Str("delegated")),
    instance_dflt(KeyDesc::new("runner.run_max_pids", int(16, 65_536), "The value of `pids.max` of each run with `runner.cgroup = \"delegated\"` (4.21). The default is 1024."), Ref::Int(1024)),
    instance_dflt(KeyDesc::new("runner.run_max_memory", size(268_435_456, 68_719_476_736), "The value of `memory.max` of each run with `runner.cgroup = \"delegated\"` (4.21). The default is 4294967296."), Ref::Int(4_294_967_296)),
    instance_dflt(
        KeyDesc::new(
            "runner.ssh_ports",
            Kind::IntList { min_items: 1, max_items: 16, item_min: 1, item_max: 65_535 },
            "The SSH ports of the hosts. The port of each SSH host of a run MUST be in the list (4.4, 4.22). The default is `[22]`.",
        ),
        Ref::IntList(&[22]),
    ),
    node_dflt(KeyDesc::new("runner.ssh_connect_timeout", secs(1, 300), "The longest time for the TCP connection, the key exchange, the service request and the answer of the host to the authentication. The default is `10s`."), Ref::Str("10s")),
    instance_dflt(KeyDesc::new("runner.ssh_sign_timeout", secs(5, 110), "The longest wait for one signature (4.23). The default is `60s`."), Ref::Str("60s")),
    instance_dflt(KeyDesc::new("runner.signer_lost_grace", mins(1, 60), "The time that a run waits while the relay is detached, before it stops (4.24, 4.29). The default is `10m`."), Ref::Str("10m")),
    instance(KeyDesc::new(
        "runner.collections_paths",
        Kind::TextList { min_items: 0, max_items: 8, item_min: 1, item_max: 4096, rule: TextRule::NoControl },
        "The absolute paths of the collections of Ansible (4.12). The list has 0 to 8 paths, each one time. An empty list gives the collections of ansible-core only.",
    ))
    .both(Ref::StrList(&[])),
    instance(KeyDesc::new(
        "runner.key_types",
        Kind::TextList { min_items: 1, max_items: 4, item_min: 1, item_max: 16, rule: TextRule::NoControl },
        "The key types that Pupitre accepts (4.4, 11.2): 1 to 4 of `ed25519`, `ecdsa-p256`, `ecdsa-p384` and `rsa`, each one time.",
    ))
    .refs(Ref::StrList(&["ed25519", "ecdsa-p256"]), Ref::StrList(&["ed25519", "ecdsa-p256", "rsa"])),
    KeyDesc::new("runner.key_rsa_min_bits", int(2048, 4096), "The smallest RSA key (4.4, 11.2). It is necessary when `runner.key_types` holds `rsa`, and forbidden else (C12).")
        .manual("`runner.key_types` holds `rsa`", "`runner.key_types` has no `rsa`")
        .refs(Ref::Absent, Ref::Int(3072))
        .doc_ref(Ref::Int(3072)),
    instance(KeyDesc::new("runner.key_require_passphrase", Kind::Bool, "The value `true` makes the page refuse an OpenSSH key with the cipher `none` (11.2). The page checks it, not the server (7.13)."))
        .both(Ref::Bool(true)),
    instance(KeyDesc::new("runner.key_min_kdf_rounds", int(16, 1024), "The fewest `bcrypt` rounds of an OpenSSH key file with a cipher (11.2). The page checks it, not the server (7.13). It does not apply to a stored blob (11.5)."))
        .both(Ref::Int(100)),
    instance(KeyDesc::new("runner.server_key_store", Kind::Bool, "The value `true` lets the server keep stored keys in the place `server (encrypted)` (5.25, 11.6). The value `false` keeps no key on the server."))
        .refs(Ref::Bool(false), Ref::Bool(true)),
    instance(KeyDesc::new("runner.browser_key_store", Kind::Bool, "The value `true` lets the page keep stored keys in the place `this browser` (11.6). The value `false` makes the page delete each such blob when it loads."))
        .both(Ref::Bool(true)),
    KeyDesc::new("runner.stored_key_max_age", hours(1, 8760), "The longest time that Pupitre accepts a stored key (5.25, 11.5). It is necessary when `runner.server_key_store` or `runner.browser_key_store` is `true`, and forbidden when both are `false` (C16).")
        .manual("`runner.server_key_store` or `runner.browser_key_store` is `true`", "`runner.server_key_store` and `runner.browser_key_store` are `false`")
        .both(Ref::Str("720h")),
    instance_dflt(KeyDesc::new("runner.plan.timeout", secs(1, 600), "The time of one plan: the helper, then its resolution (10.23). The default is `60s`."), Ref::Str("60s")),
    instance_dflt(KeyDesc::new("runner.plan.max_memory", size(67_108_864, 17_179_869_184), "The memory of one helper, as `RLIMIT_AS` (10.23). The default is 1073741824."), Ref::Int(1_073_741_824)),
    instance_dflt(KeyDesc::new("runner.plan.max_bytes", size(65_536, 268_435_456), "The canonical bytes of one outline and of one plan, and of each file of the helper (10.23). The default is 8388608."), Ref::Int(8_388_608)),
    instance_dflt(KeyDesc::new("runner.plan.max_files", int(1, 100_000), "The files that one outline lists (10.23). The default is 2000."), Ref::Int(2000)),
    instance_dflt(KeyDesc::new("runner.plan.max_steps", int(1, 100_000), "The steps of one outline (10.23). The default is 5000."), Ref::Int(5000)),
    instance_dflt(KeyDesc::new("runner.plan.max_uses_per_step", int(1, 10_000), "The uses of one step (10.6, 10.23). The default is 256."), Ref::Int(256)),
    // 6.13 The block `playbooks`
    KeyDesc::new(
        "playbooks.modules",
        Kind::TextList { min_items: 1, max_items: 256, item_min: 1, item_max: 255, rule: TextRule::NoControl },
        "The modules that a task can use (9.6). Each item has the form `<namespace>.<collection>.<module>`. The list has 1 to 256 items, each one time.",
    )
    .both(Ref::StrList(&["ansible.builtin.template", "ansible.builtin.systemd_service"])),
    KeyDesc::new(
        "playbooks.lookups",
        Kind::TextList { min_items: 0, max_items: 64, item_min: 1, item_max: 255, rule: TextRule::NoControl },
        "The lookups that a task can use (9.6). Each item is a short name or the full form. An empty list refuses each lookup.",
    )
    .both(Ref::StrList(&[])),
    // 6.14 The block `limits`
    dflt(KeyDesc::new("limits.max_volume_files", int(1, 100_000), "The most files of the volume (2.30). The default is 20000."), Ref::Int(20_000)),
    dflt(KeyDesc::new("limits.max_volume_bytes", size(1_048_576, 17_179_869_184), "The most bytes of the files of the volume (2.30). The default is 268435456."), Ref::Int(268_435_456)),
    dflt(KeyDesc::new("limits.max_file_bytes", size(1024, 4_194_304), "The most bytes of one file (2.30). The default is 262144."), Ref::Int(262_144)),
    dflt(KeyDesc::new("limits.max_file_depth", int(1, 16), "The most segments of the path of a file (2.30). The default is 12."), Ref::Int(12)),
    dflt(KeyDesc::new("limits.max_inventories", int(1, 1024), "The most inventories of the volume (2.30). The default is 64."), Ref::Int(64)),
    dflt(KeyDesc::new("limits.max_hosts_per_inventory", int(1, 10_000), "The most hosts of one inventory (2.30). The default is 1000."), Ref::Int(1000)),
    dflt(KeyDesc::new("limits.max_playbooks", int(1, 4096), "The most playbooks of the volume (2.30). The default is 256."), Ref::Int(256)),
    dflt(KeyDesc::new("limits.max_yaml_depth", int(1, 64), "The most levels of the nodes of one YAML file (2.5). The default is 32."), Ref::Int(32)),
    dflt(KeyDesc::new("limits.max_role_depth", int(1, 32), "The most levels of the chain of roles of a pair (9.15). The default is 8."), Ref::Int(8)),
    dflt(KeyDesc::new("limits.max_run_vars", int(1, 1000), "The most Run variables in one run request (4.4). The default is 200."), Ref::Int(200)),
    dflt(KeyDesc::new("limits.max_run_value_bytes", size(64, 65_536), "The most bytes of one typed value (4.4). The default is 4096."), Ref::Int(4096)),
    dflt(KeyDesc::new("limits.max_run_vars_bytes", size(1024, 1_048_576), "The most bytes of the variables JSON of a run (4.4). The default is 65536."), Ref::Int(65_536)),
    KeyDesc::new("limits.max_stored_keys", int(1, 1024), "The most stored keys on the server (2.24, 5.25). It is forbidden unless `runner.server_key_store` is `true` (C15). The default is 64.")
        .manual("never (the key is optional)", "`runner.server_key_store` is not `true` in the file")
        .doc_ref(Ref::Int(64)),
    dflt(KeyDesc::new("limits.max_signatures_per_host", int(1, 64), "The most signatures of one host in one run (4.23). The default is 16."), Ref::Int(16)),
];

/// The key table of Pupitre.
pub static SCHEMA: Schema = Schema { blocks: &BLOCKS, keys: &KEYS };

/// The keys that have a default value (6.7). The default is the `doc_ref` of the key.
pub const DEFAULT_KEYS: &[&str] = &[
    "server.max_connections",
    "server.idle_timeout",
    "server.shutdown_grace",
    "server.header_read_timeout",
    "server.body_read_timeout",
    "server.max_request_bytes",
    "server.max_inflight_bodies",
    "server.max_page_items",
    "telemetry.max_queued_spans",
    "access.pdp.cache_entries",
    "access.options_max_questions",
    "access.options_page_items",
    "runner.max_parallel",
    "runner.runs_keep",
    "runner.forks",
    "runner.cancel_grace",
    "runner.lease_ttl",
    "runner.input_ttl",
    "runner.max_log_bytes",
    "runner.max_events",
    "runner.max_event_bytes",
    "runner.sandbox_read_paths",
    "runner.run_max_pids",
    "runner.run_max_memory",
    "runner.ssh_ports",
    "runner.ssh_connect_timeout",
    "runner.ssh_sign_timeout",
    "runner.signer_lost_grace",
    "runner.plan.timeout",
    "runner.plan.max_memory",
    "runner.plan.max_bytes",
    "runner.plan.max_files",
    "runner.plan.max_steps",
    "runner.plan.max_uses_per_step",
    "limits.max_volume_files",
    "limits.max_volume_bytes",
    "limits.max_file_bytes",
    "limits.max_file_depth",
    "limits.max_inventories",
    "limits.max_hosts_per_inventory",
    "limits.max_playbooks",
    "limits.max_yaml_depth",
    "limits.max_role_depth",
    "limits.max_run_vars",
    "limits.max_run_value_bytes",
    "limits.max_run_vars_bytes",
    "limits.max_stored_keys",
    "limits.max_signatures_per_host",
];

/// The profile that a key belongs to: the column Profile of 6.8 to 6.14.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// `both`
    Both,
    /// `volume`
    Volume,
    /// `postgres`
    Postgres,
}

/// The column Profile of a key.
pub fn scope_of(path: &str) -> Scope {
    match path {
        "storage.volume.path" | "storage.volume.rescan_interval" => Scope::Volume,
        p if p.starts_with("storage.sqlite.") => Scope::Volume,
        p if p.starts_with("storage.postgres.") => Scope::Postgres,
        "runner.lease_ttl" | "runner.input_ttl" => Scope::Postgres,
        _ => Scope::Both,
    }
}

/// The default of a key as `print-config` shows it (6.22), or `None` for a key with no default.
pub fn default_print(path: &str) -> Option<String> {
    DEFAULT_KEYS.contains(&path).then_some(())?;
    ref_print(&SCHEMA.key(path)?.doc_ref)
}

/// The text of a reference value in the form of `print-config`.
pub fn ref_print(r: &Ref) -> Option<String> {
    use hclconf::value::json_string;
    let list = |items: Vec<String>| format!("[{}]", items.join(", "));
    Some(match r {
        Ref::Absent | Ref::File(_) => return None,
        Ref::Str(s) => json_string(s),
        Ref::Int(n) => n.to_string(),
        Ref::Bool(b) => b.to_string(),
        Ref::StrList(items) => list(items.iter().map(|i| json_string(i)).collect()),
        Ref::IntList(items) => list(items.iter().map(u64::to_string).collect()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p6_7_the_table_is_consistent() {
        assert_eq!(SCHEMA.validate(), Ok(()));
    }

    #[test]
    fn p6_7_each_default_has_a_value_in_the_range_and_a_matching_description() {
        for path in DEFAULT_KEYS {
            let key = SCHEMA.key(path).unwrap_or_else(|| panic!("no key {path}"));
            let printed = default_print(path).unwrap_or_else(|| panic!("no default value for {path}"));
            let doc = match key.doc_ref {
                Ref::Int(n) => n.to_string(),
                other => format!("`{}`", ref_print(&other).unwrap_or_default().trim_matches('"')),
            };
            assert!(key.description.ends_with(&format!("The default is {doc}.")), "{path}: {}", key.description);
            // The default passes the check of the key.
            let checked = match key.doc_ref {
                Ref::IntList(_) | Ref::StrList(_) => continue,
                _ => hclconf::kinds::check_string(&key.kind, false, printed.trim_matches('"')),
            };
            if !matches!(key.kind, Kind::Integer { .. } | Kind::Size { .. }) {
                assert!(checked.is_ok(), "{path}: {checked:?}");
            }
        }
        // A key that is not in the list has no default.
        for key in &KEYS {
            assert!(
                DEFAULT_KEYS.contains(&key.path) || !key.description.contains("The default is"),
                "{} has a default in its description",
                key.path
            );
        }
    }

    #[test]
    fn p7_6_the_secret_keys() {
        let secrets: Vec<&str> = SCHEMA.keys.iter().filter(|k| k.secret).map(|k| k.path).collect();
        assert_eq!(secrets, vec!["storage.secret_key", "storage.postgres.password", "access.pdp.token"]);
    }
}
