# Pupitre specification, part 6: configuration

This part uses ASD-STE100 Simplified Technical English. Part 1 gives the rules of the document.

## 6. Configuration

### 6.1 One file, one source

Pupitre reads its configuration from one HCL file. Each command that needs a configuration takes `--config <path>` (short form `-c`). The path is absolute. There is no default path. `version`, `help` and `print-reference` read no configuration.

The file is the only source of the configuration. Pupitre reads an environment variable only when an attribute of the file names it with `_env` (6.5). It reads a file other than the configuration file only when a key names it. It reads the file one time, at start, into one typed structure. A change of the file has an effect only after a restart.

The engine is the crate `hclconf` of the workspace, with its `PROVENANCE` file. It has three built-in behaviours:

1. A duration has exactly one whole number and one time suffix (6.4).
2. A block can depend on a mode key, as an attribute can.
3. A boolean key can be a mode key.

### 6.2 The nine rules

| Rule | What Pupitre does |
|---|---|
| 1. Closed schema | An unknown block, an unknown attribute, a duplicate attribute, a duplicate block and a duplicate label stop the start. |
| 2. Fail-fast | Each configuration error stops the program before it opens a port. The message names the key, the expected type or range, and the value (6.16). |
| 3. No coercion | Pupitre never changes a value. The text `"5"` is not the integer `5`. A value out of range stops the start. |
| 4. Typed once | Only the module `crates/pupitre/src/config/` uses `hclconf`. It builds one typed `Config`. The rest of the code reads only this structure. |
| 5. Single source | `main` captures and clears the environment first (6.25). Only `crates/hclconf/src/env.rs` reads the environment. No dependency reads `OTEL_*`, a proxy variable or a CA store variable. The child of a run gets an explicit environment (4.19). |
| 6. `_env` and `_file` | Exactly one form for each key. A secret accepts only `_env` and `_file` (6.5). |
| 7. Documented defaults | A key with a default can be absent. A key that the table marks optional can be absent too. Each other key that applies is necessary. The reference document comes from the table of keys (6.7, 6.23). |
| 8. Effective configuration | `print-config` prints the value and the source of each key, with the secrets hidden. `serve` writes the same lines in its start log (6.22, 6.24). |
| 9. Contradictions | Two keys that contradict each other stop the start (6.16). |

A key that sets exposure, identity, storage, access or the power of the runner has no default. Examples: `server.listen`, `storage.read_only`, `storage.volume.path`, `access.mode`, `runner.enabled` and `runner.max_hosts`. No key of the block `storage` has a default. A key that only bounds a resource, outside the block `storage`, can have a default.

### 6.3 Syntax of the file

The file is a subset of HCL:

- Blocks, one labelled block and attributes (`name = value`). The labelled block is `volume "web" { }` in the block `storage`. It holds attributes only.
- Values are literals only: a text in double quotes, a whole number, `true`, `false`, or a list in brackets.
- A text has the escapes `\"`, `\\`, `\n`, `\r`, `\t`, `\uXXXX` and `\UXXXXXXXX`. A text ends on its line.
- Comments start with `#` or `//`, or sit between `/*` and `*/`.
- The engine refuses expressions, operators, functions, variables, templates, heredocs, objects and `null`.

A syntax error and a duplicate attribute stop the check at once. Each other error is in the list, in the order of the file (6.28).

### 6.4 Values

| Kind | Syntax | Examples | Refused |
|---|---|---|---|
| Duration | A text with one whole number and one time suffix: `ms`, `s`, `m` or `h`. No sign, no fraction, no space, no zero at the start except `0`. | `"500ms"`, `"30s"`, `"5m"`, `"2h"` | `"1m30s"`, `"1.5s"`, `"30"`, `30`, `"1d"` |
| Size | A whole number of bytes, with no suffix | `1048576` | `"1MiB"`, `"1048576"` |
| Integer | A whole number in decimal, with no sign, no zero at the start, no fraction and no exponent | `16`, `0` | `16.0`, `"16"`, `+16`, `016` |
| Boolean | `true` or `false` | `true` | `"true"`, `1`, `yes` |
| Text | A text in double quotes | `"deploy"` | `deploy` |
| List | Texts or whole numbers in brackets with commas | `["soft", "hard"]`, `[22, 2222]` | |

`access.identity.max_age` and `access.identity.clock_skew` are whole numbers of seconds: `"1500ms"` stops the start.

### 6.5 `_env` and `_file`

An attribute `<name>` that accepts the indirection has three forms:

- `<name> = "..."`: the value is in the file (form V).
- `<name>_env = "VAR"`: the value is in the environment variable `VAR` (form E).
- `<name>_file = "/path"`: the value is the content of the file, without one last line end (form F).

The rules:

- Give exactly one form. Two forms stop the start, and Pupitre then reads neither the variable nor the file. No form of a necessary key stops the start.
- A secret accepts only E and F. A secret in clear text stops the start, also together with another form. The error never shows the value.
- A variable that is not set, or that is empty, stops the start. A value that starts or ends with a space or a line end stops the start. A value that is not UTF-8 stops the start.
- A file that Pupitre cannot read stops the start. An empty file, a content that is not UTF-8, a content of more than 65,536 bytes, or a byte order mark also stops the start.
- A variable name has `A-Z`, `a-z`, `0-9` and `_`, and does not start with a digit. The names `SSL_CERT_FILE` and `SSL_CERT_DIR` stop the start (6.25).
- The error gives the attribute and the variable or the path, never the value.

The column Forms of 6.8 to 6.14 gives the forms of each key. A key that has only the form V accepts no `_env` and no `_file`.

### 6.6 Paths

- A path has 1 to 4,096 bytes and no NUL byte.
- Each path of a key is absolute and canonical: no `.` or `..` segment, no repeated `/` and no `/` at the end. Stage 2 checks it (6.15).
- A relative path of a key (`storage.volume.inventories_dir`, `storage.volume.playbooks_dir` and each item of `storage.volume.excluded_dirs`) has no `/` at the start. It has no `.` segment, no `..` segment, no empty segment and no `/` at the end. It names a place below the root of the volume.
- A CA file and a `_file` value are regular files. Pupitre opens their last part with `O_NOFOLLOW`.

### 6.7 The table of keys

The table of keys is `crates/pupitre/src/config/keys.rs`. Each key has a path, a type with its range, its forms, the rule of the modes, a reference value and a description. The engine checks the file against it (stage 1), and `print-reference` writes the reference files from it (6.23).

- A key that applies is necessary, except a key that has a default and a key that the table marks optional with no default. An optional key with no default and no value has no effect, and `print-config` prints no line for it. A key that does not apply is forbidden. So a key of a mode is necessary in that mode, and the file MUST NOT give it in another mode.
- The default of a key applies only when the key applies. `print-config` shows it with the source `default`.
- The document `docs/configuration-reference.md` lists each block and each key. It comes from the table of keys, and a test of the crate `pupitre` compares it with the output of `print-reference --format markdown`.
- A test of the crate `pupitre` compares each row of 6.8 to 6.14 with the table of keys.
- Sections 6.8 to 6.14 give the keys by block. Each table has the header `| Key | Type and range | Default | Forms | Profile | Meaning |`. The reference document gives the same keys, ranges, defaults and forms.

The columns of the tables have these rules:

- **Default.** The value that applies when the key is absent. The value `none` means that the key has no default.
- **Forms.** V, E and F of 6.5. A secret key has the forms E and F only.
- **Profile.** `both` is the profile `volume` and the profile `postgres`. The other values name one profile (6.10, 6.18, 6.19).
- **Last column.** One short line, with the section that uses the key. It also names the condition that makes a key necessary or forbidden.

A range of a size is in bytes. A range of a duration uses the suffixes of 6.4.

### 6.8 The block `server`

The block holds the two listeners (5.1), the host names (7.4) and the limits of the HTTP server (7.10). It has no key for a path prefix: the proxy removes the prefix (5.2).

`server.allowed_hosts` is a closed list of the values of `Host` that the main listener serves (7.4). It is optional when `server.listen` is a loopback address, and necessary for any other address. The default list is `localhost`, `127.0.0.1`, `[::1]` and the address of `server.listen`. It applies only to a loopback address.

| Key | Type and range | Default | Forms | Profile | Meaning |
|---|---|---|---|---|---|
| `server.listen` | IP address and port, canonical form | none | V | both | The main listener (5.1). |
| `server.ops_listen` | IP address and port, canonical form; the port is not the port of `server.listen` | none | V | both | The ops listener (5.27). |
| `server.allowed_hosts` | list of 1 to 32 texts of 1 to 261 bytes, no space, no control character | loopback list | V | both | The `Host` values that the main listener serves; a request with another `Host` gets the code `misdirected_request` (5.4, 7.4). Necessary when `server.listen` is not a loopback address. |
| `server.max_connections` | integer 16 to 65536 | `1024` | V | both | The most open connections of the main listener (7.10). |
| `server.idle_timeout` | duration `1s` to `10m` | `75s` | V | both | Pupitre closes a kept connection that is idle for this time (7.10). |
| `server.shutdown_grace` | duration `5s` to `10m` | `30s` | V | both | The longest graceful stop (7.10). |
| `server.header_read_timeout` | duration `1s` to `1m` | `10s` | V | both | The longest read of the request line and the headers (7.10). |
| `server.body_read_timeout` | duration `1s` to `5m` | `30s` | V | both | The longest read of a body (7.10). |
| `server.max_request_bytes` | size 65536 to 16777216 | `1048576` | V | both | The largest request body (7.10). |
| `server.max_inflight_bodies` | integer 1 to 4096 | `64` | V | both | The most request bodies in flight at one time (7.10). |
| `server.max_page_items` | integer 1 to 1000 | `200` | V | both | The most items of one list page (5.6). |

### 6.9 The blocks `log` and `telemetry`

`log.level` sets the lowest level of the log (6.29). `telemetry.enabled` turns the export of the spans on (6.32). With `telemetry.enabled = true`, the keys of the endpoint are necessary. Pupitre sets each value of the OpenTelemetry export from the file, never from an `OTEL_*` variable. With `telemetry.enabled = false`, the other keys of the block are forbidden.

| Key | Type and range | Default | Forms | Profile | Meaning |
|---|---|---|---|---|---|
| `log.level` | `error`, `warn`, `info` or `debug` | none | V | both | The lowest level that Pupitre writes (6.29). |
| `telemetry.enabled` | boolean | none | V | both | The value `true` exports the spans with OTLP (6.32). |
| `telemetry.otlp_endpoint` | URL of 1 to 2048 bytes, scheme `http` or `https`, host, optional port, no path | none | V, E, F | both | Pupitre sends to `<endpoint>/v1/traces`. Necessary when `telemetry.enabled = true`. |
| `telemetry.ca_file` | absolute path | none | V | both | A PEM file of CA certificates. Necessary for an `https` endpoint, forbidden for an `http` endpoint. |
| `telemetry.service_name` | text of 1 to 64 printable ASCII characters | none | V | both | The resource attribute `service.name`. Necessary when `telemetry.enabled = true`. |
| `telemetry.export_interval` | duration `1s` to `5m` | none | V | both | The period of the export. Necessary when `telemetry.enabled = true`. |
| `telemetry.max_queued_spans` | integer 1 to 1000000 | `2048` | V | both | The most spans that wait for the export (6.32). |

### 6.10 The block `storage`

The profile follows from the block that is present. The block `storage.sqlite` gives the profile `volume`. The block `storage.postgres` gives the profile `postgres`. Both blocks, or none, stop the start (6.16). `print-config` prints the line `storage.profile = volume (derived)` or `storage.profile = postgres (derived)` (6.22).

Exactly one block `storage.volume "<id>"` exists, in both profiles. Its label is the id of the volume (2.1). The keys `path` and `rescan_interval` exist only in the profile `volume`. The keys `inventories_dir`, `playbooks_dir` and `excluded_dirs` exist in both profiles. The key `history_keep` exists in both profiles when `storage.read_only` is `false`.

In the profile `postgres`, one database holds one volume (2.19). A second volume needs a second database.

No key of the block `storage` has a default. Each file gives the value of each key that applies.

`storage.read_only` is necessary in both profiles. With `true`, the store accepts no write of a file (2.32). The keys `storage.volume.history_keep` and `storage.postgres.seed_path` are then forbidden. With `false`, `storage.volume.history_keep` is necessary.

`storage.postgres.seed_path` is optional and has no default. With the key, `serve` fills a new store from a folder at each start (2.29). Without the key, the store gets no seed.

`storage.secret_key` is necessary in both profiles (2.27). With `storage.postgres.tls_mode = "verify-full"`, the key `storage.postgres.ca_file` is necessary. The key `storage.postgres.server_name` is optional: when it is absent, the name is `storage.postgres.host`. It is necessary when the host is an IP address. With `disable`, both keys are forbidden.

| Key | Type and range | Default | Forms | Profile | Meaning |
|---|---|---|---|---|---|
| `storage.secret_key` | text of 64 lower-case hexadecimal characters; secret | none | E, F | both | The secret key of the store (2.27). All instances of one store have the same key. |
| `storage.read_only` | boolean | none | V | both | `true`: the store accepts no write of a file (2.32). `false`: the store accepts them. |
| `storage.volume.path` | absolute path | none | V | `volume` | The folder of the volume (2.16). |
| `storage.volume.rescan_interval` | duration `1s` to `1h` | none | V | `volume` | The period of the rescan for external changes (2.17). |
| `storage.volume.inventories_dir` | relative path | none | V | both | The folder of the inventories (2.2). |
| `storage.volume.playbooks_dir` | relative path | none | V | both | The folder of the playbooks (2.2). |
| `storage.volume.excluded_dirs` | list of 0 to 16 relative paths, each one time; `[]` is permitted | none | V | both | The folders that Pupitre never reads, lists or copies (2.2, 2.7). |
| `storage.volume.history_keep` | integer 1 to 10000 | none | V | both | The versions kept for each file (2.15). Necessary with `storage.read_only = false`, forbidden with `true` (C18). |
| `storage.sqlite.path` | absolute path outside the volume; the parent folder exists | none | V | `volume` | The SQLite file of the run state (2.18). |
| `storage.sqlite.max_bytes` | size 67108864 to 1099511627776 (64 MiB to 1 TiB) | none | V | `volume` | The size at which Pupitre refuses a new run (2.18, 7.10). |
| `storage.postgres.host` | host name or IP address, 1 to 253 bytes | none | V | `postgres` | The host of the PostgreSQL server. |
| `storage.postgres.port` | integer 1 to 65535 | none | V | `postgres` | The port of the PostgreSQL server. |
| `storage.postgres.database` | text of 1 to 63 bytes | none | V | `postgres` | The name of the database. It holds one volume and serves only Pupitre (2.19, 7.2). |
| `storage.postgres.user` | text of 1 to 63 bytes | none | V, E, F | `postgres` | The name of the account. |
| `storage.postgres.password` | text of 1 to 1024 bytes; secret | none | E, F | `postgres` | The password of the account. |
| `storage.postgres.tls_mode` | `verify-full` or `disable` | none | V | `postgres` | The value `verify-full` checks the certificate and the name. The value `disable` uses no TLS. |
| `storage.postgres.ca_file` | absolute path | none | V | `postgres` | A PEM file of CA certificates. Necessary with `verify-full`, forbidden with `disable` (C19). |
| `storage.postgres.server_name` | DNS name of 1 to 253 bytes | none | V | `postgres` | The name that the certificate MUST hold. Optional with `verify-full`: absent, the name is the host. Necessary when the host is an IP address (C20). Forbidden with `disable` (C19). |
| `storage.postgres.max_connections` | integer 2 to 64 | none | V | `postgres` | The size of the connection pool (2.19). |
| `storage.postgres.connect_timeout` | duration `1s` to `1m` | none | V | `postgres` | The longest wait for a connection (2.19). |
| `storage.postgres.statement_timeout` | duration `100ms` to `1m` | none | V | `postgres` | The longest statement (2.19). |
| `storage.postgres.poll_interval` | duration `1s` to `5m` | none | V | `postgres` | The period of the poll for changes of the files (2.19). |
| `storage.postgres.seed_path` | absolute path | none | V | `postgres` | Optional. The folder of the seed (2.29). Absent: no seed. Forbidden with `storage.read_only = true` (C17). |

### 6.11 The block `access`

`access.mode` is `open` or `authzen` (3.2). It has no default. With `authzen`, the blocks `access.identity` and `access.pdp` are necessary, and the keys `access.options_max_questions` and `access.options_page_items` apply. With `open`, they are forbidden.

| Key | Type and range | Default | Forms | Profile | Meaning |
|---|---|---|---|---|---|
| `access.mode` | `open` or `authzen` | none | V | both | The access mode (3.2). The mode `open` writes a warning at each start (6.17). |
| `access.identity.header` | token characters of RFC 9110, 1 to 64 bytes; not a reserved header | none | V | both | The name of the header that holds the identity token (3.4). |
| `access.identity.issuer` | text of 1 to 1024 bytes | none | V | both | The value that the claim `iss` MUST have (3.4). |
| `access.identity.audience` | text of 1 to 256 bytes | none | V | both | The service id (3.6). |
| `access.identity.public_keys` | PEM text or a JWK Set with 1 to 16 keys, up to 65536 bytes | none | V, E, F | both | The public keys of the edge (3.4). |
| `access.identity.max_age` | duration `1s` to `24h`, whole seconds | none | V | both | The longest life of a token (3.4). |
| `access.identity.clock_skew` | duration `0s` to `5m`, whole seconds | none | V | both | The skew that applies to `iat`, `exp` and `nbf` (3.4). |
| `access.pdp.url` | URL of 1 to 2048 bytes, scheme `http` or `https`, host, optional port and path | none | V, E, F | both | The address of the PDP (3.5). |
| `access.pdp.token` | text of 1 to 4096 bytes, no space; secret | none | E, F | both | The credential of Pupitre at the PDP (3.5). |
| `access.pdp.ca_file` | absolute path | none | V | both | A PEM file of CA certificates. Necessary when `access.pdp.plain_http = false`. Forbidden when `access.pdp.plain_http = true`. |
| `access.pdp.plain_http` | boolean | none | V | both | The value `true` accepts an `http` URL, with a warning (6.17). It MUST agree with the scheme of `access.pdp.url` (C7). |
| `access.pdp.timeout` | duration `10ms` to `1m` | none | V | both | The longest wait for the PDP (3.18). |
| `access.pdp.cache_ttl` | duration `0s` to `1h` | none | V | both | The longest life of a kept answer (3.17). |
| `access.pdp.max_connections` | integer 1 to 32 | none | V | both | The most requests to the PDP at one time (3.5). |
| `access.pdp.cache_entries` | integer 1 to 1000000 | `16384` | V | both | The most kept answers (3.17). |
| `access.options_max_questions` | integer 1 to 10000 | `200` | V | both | The most questions of one list request or options request (3.15, 3.16). |
| `access.options_page_items` | integer 1 to 50 | `50` | V | both | The most items of one page of the options route (3.16). |

### 6.12 The block `runner`

`runner.enabled` turns the runs on (3.3, 4.1). With `true`, these keys apply to each instance: `runner.execute`, `runner.max_hosts`, `runner.max_parallel`, `runner.forks`, `runner.run_timeout`, `runner.ssh_ports`, `runner.ssh_sign_timeout`, `runner.signer_lost_grace`, `runner.key_types`, `runner.key_rsa_min_bits`, `runner.stored_key_max_age`, `runner.key_require_passphrase`, `runner.key_min_kdf_rounds`, `runner.server_key_store` and `runner.browser_key_store`. In the profile `postgres`, `runner.input_ttl` also applies to each instance. Each instance MUST have the same values for these keys. Pupitre does not compare the values of two instances.

The key `runner.allow_apply_in_open_mode` is necessary in the mode `open` with `runner.enabled = true`. It is forbidden in the mode `authzen` (C13) and with `runner.enabled = false` (3.22).

Each instance runs the helper (10.3). So with `runner.enabled = true`, these keys are keys of each instance: `runner.work_dir`, `runner.ansible_python`, `runner.path`, `runner.sandbox`, `runner.sandbox_read_paths`, `runner.collections_paths`, `runner.cgroup`, `runner.run_max_pids`, `runner.run_max_memory` and the block `runner.plan`. The block `runner.plan` is optional, and each of its keys is optional.

The other keys are the keys of the runner node. With `runner.execute = true`, they are necessary or optional as the table says. With `runner.execute = false`, they are forbidden.

The keys `runner.lease_ttl` and `runner.input_ttl` exist only in the profile `postgres`. With the profile `volume`, the one instance is the runner node: `runner.execute` MUST be `true` when `runner.enabled = true` (C2).

| Key | Type and range | Default | Forms | Profile | Meaning |
|---|---|---|---|---|---|
| `runner.enabled` | boolean | none | V | both | The value `true` serves the runs (3.3, 4.1). The value `false` serves no run and gives no run action to the PDP. |
| `runner.execute` | boolean | none | V | both | The value `true` makes this instance able to be the runner node (4.1, 4.7). Necessary when `runner.enabled = true`. |
| `runner.allow_apply_in_open_mode` | boolean | none | V | both | The value `true` lets an Apply, and a Check that holds hosts, run in the mode `open` (3.22). |
| `runner.max_hosts` | integer 1 to 1000 | none | V | both | The most hosts of one run (4.4). It is also the `max` of the ceiling `max_hosts` (3.11). |
| `runner.max_parallel` | integer 1 to 64 | `1` | V | both | The most live runs at one time (4.6). |
| `runner.runs_keep` | integer 10 to 1000000 | `1000` | V | both | The most final runs that the store keeps (2.22). |
| `runner.work_dir` | absolute path | none | V | both | The folder of the runs (4.11). |
| `runner.secrets_dir` | absolute path of 1 to 25 bytes | none | V | both | The base of the private folders of the runs (4.18). It MUST be on `tmpfs` or `ramfs` and outside `/dev/shm`. The length lets the path of a socket of the broker fit in 108 bytes (4.11, 4.22). |
| `runner.ansible_playbook` | absolute path | none | V | both | The one program that the runner starts (4.21). It MUST be ansible-core 2.19 or later (7.8). |
| `runner.ansible_python` | absolute path | none | V | both | The Python interpreter of ansible-core. It MUST be the path that `ansible-playbook --version` gives as `python version` (6.15). The helper uses it (10.3). |
| `runner.path` | text of 1 to 4096 bytes, no space | none | V | both | The value of `PATH` for the child (4.19). |
| `runner.known_hosts_file` | absolute path | none | V | both | The pinned host keys: one line for each host name, and no other line (4.22). |
| `runner.run_timeout` | duration `1m` to `48h` | none | V | both | The longest run (4.30). |
| `runner.forks` | integer 1 to 100 | `5` | V | both | The largest value of `forks` of a run (4.12). |
| `runner.cancel_grace` | duration `1s` to `10m` | `30s` | V | both | The time between `SIGTERM` and `SIGKILL` (4.29). |
| `runner.lease_ttl` | duration `5s` to `10m` | `30s` | V | `postgres` | The time to live of the runner lease (2.21, 4.7). |
| `runner.input_ttl` | duration `10s` to `1h` | `2m` | V | `postgres` | The longest time that sealed inputs wait for the runner (2.25, 4.9). |
| `runner.max_log_bytes` | size 65536 to 1073741824 | `16777216` | V | both | The most stored output bytes of one run (4.27). |
| `runner.max_events` | integer 100 to 10000000 | `100000` | V | both | The most stored events of one run (4.27). |
| `runner.max_event_bytes` | size 1024 to 1048576 | `65536` | V | both | The longest event line (4.25). A `stats` line has its own bound (4.27). |
| `runner.sandbox` | `landlock` or `none` | none | V | both | The sandbox of the processes of a run (4.20). The value `none` gives the warning `runner.sandbox_none` (6.17). |
| `runner.sandbox_read_paths` | list of 0 to 16 absolute paths, each one time | `[]` | V | both | More paths that the child can read and execute, for example the folder of a Python environment of Ansible (4.20). |
| `runner.cgroup` | `delegated` or `none` | none | V | both | The run identity and the end of the processes of a run (4.21). |
| `runner.run_max_pids` | integer 16 to 65536 | `1024` | V | both | The value of `pids.max` of each run with `runner.cgroup = "delegated"` (4.21). |
| `runner.run_max_memory` | size 268435456 to 68719476736 | `4294967296` | V | both | The value of `memory.max` of each run with `runner.cgroup = "delegated"` (4.21). |
| `runner.ssh_ports` | list of 1 to 16 integers from 1 to 65535, each one time | `[22]` | V | both | The SSH ports of the hosts. The port of each SSH host of a run MUST be in the list, else Pupitre refuses the run (4.4). The broker connects to these ports only (4.22). |
| `runner.ssh_connect_timeout` | duration `1s` to `5m` | `10s` | V | both | The longest TCP connection and key exchange of the broker to one host (4.22). |
| `runner.ssh_kex_policy` | `prefer` or `require` | none | V | both | The key exchange methods of the broker (4.22). `require` offers only `mlkem768x25519-sha256`, so a host without it fails with the reason `kex`. `prefer` offers it first, then the classical methods. The record keeps the method of each host (4.35). Each runner node MUST have the same value. |
| `runner.ssh_sign_timeout` | duration `5s` to `110s` | `60s` | V | both | The longest wait for one signature (4.23). |
| `runner.signer_lost_grace` | duration `1m` to `1h` | `10m` | V | both | The time that a run waits while the relay is detached, before it stops (4.24, 4.29). |
| `runner.collections_paths` | list of 0 to 8 absolute paths, each one time | none | V | both | The collections of Ansible (4.12). An empty list gives the collections of ansible-core only. |
| `runner.key_types` | list of 1 to 4 of `ed25519`, `ecdsa-p256`, `ecdsa-p384`, `rsa`, each one time | none | V | both | The key types that Pupitre accepts (4.4, 11.2). Necessary when `runner.enabled = true`. |
| `runner.key_rsa_min_bits` | integer 2048 to 4096 | none | V | both | The smallest RSA key (4.4, 11.2). Necessary when `runner.key_types` holds `rsa`, forbidden else (C12). |
| `runner.stored_key_max_age` | duration `1h` to `8760h` (365 d) | none | V | both | The longest time that Pupitre accepts a stored key (5.25, 11.5). Necessary when `runner.server_key_store` or `runner.browser_key_store` is `true`, forbidden when both are `false` (C16). |
| `runner.key_require_passphrase` | boolean | none | V | both | The value `true` makes the page refuse an OpenSSH key with the cipher `none`, pasted or from a file (11.2). The page checks it, not the server (7.13). Necessary when `runner.enabled = true`. |
| `runner.key_min_kdf_rounds` | integer 16 to 1024 | none | V | both | The fewest `bcrypt` rounds of an OpenSSH key file with a cipher (11.2). The page checks it, not the server (7.13). It does not apply to a stored blob (11.5). Necessary when `runner.enabled = true`. |
| `runner.server_key_store` | boolean | none | V | both | The value `true` lets the server keep stored keys in the place `server (encrypted)` (5.25, 11.6). The value `false` keeps no key on the server: the routes of 5.25 give `404 not_found`, and the actions `key.read` and `key.write` are not published (3.3). Necessary when `runner.enabled = true`. |
| `runner.browser_key_store` | boolean | none | V | both | The value `true` lets the page keep stored keys in the place `this browser` (11.6). The value `false` keeps no key blob in the browser: the page deletes each such blob when it loads (11.6). Necessary when `runner.enabled = true`. |
| `runner.plan.timeout` | duration `1s` to `10m` | `60s` | V | both | The time of one plan: the helper, then its resolution (10.23). |
| `runner.plan.max_memory` | size 67108864 to 17179869184 | `1073741824` | V | both | The memory of one helper, as `RLIMIT_AS` (10.23). |
| `runner.plan.max_bytes` | size 65536 to 268435456 | `8388608` | V | both | The canonical bytes of one outline and of one plan, and of each file of the helper (10.23). |
| `runner.plan.max_files` | integer 1 to 100000 | `2000` | V | both | The files that one outline lists (10.23). |
| `runner.plan.max_steps` | integer 1 to 100000 | `5000` | V | both | The steps of one outline (10.23). |
| `runner.plan.max_uses_per_step` | integer 1 to 10000 | `256` | V | both | The uses of one step (10.6, 10.23). |

### 6.13 The block `playbooks`

The block `playbooks` is necessary when `runner.enabled = true`, and forbidden else. It holds the two closed lists of the analysis. The analysis refuses a task that uses a module or a lookup outside the lists (9.6). The runner refuses it again at run time (4.25).

Each item of `playbooks.modules` has the form `<namespace>.<collection>.<module>`. Each item of `playbooks.lookups` is a short name or that full form. The argument check that ansible-core adds before a role needs no entry.

| Key | Type and range | Default | Forms | Profile | Meaning |
|---|---|---|---|---|---|
| `playbooks.modules` | list of 1 to 256 texts of 1 to 255 bytes, each one time | none | V | both | The modules that a task can use (9.6). |
| `playbooks.lookups` | list of 0 to 64 texts of 1 to 255 bytes, each one time | none | V | both | The lookups that a task can use (9.6). An empty list refuses each lookup. |

### 6.14 The block `limits`

The block `limits` and each of its keys are optional. 7.10 gives the effect of each limit. The keys of the folder are checked at the scan of the volume (2.30). The keys of the Run variables are checked at the creation of a run (4.4).

| Key | Type and range | Default | Forms | Profile | Meaning |
|---|---|---|---|---|---|
| `limits.max_volume_files` | integer 1 to 100000 | `20000` | V | both | The most files of the volume (2.30). |
| `limits.max_volume_bytes` | size 1048576 to 17179869184 | `268435456` | V | both | The most bytes of the files of the volume (2.30). |
| `limits.max_file_bytes` | size 1024 to 4194304 | `262144` | V | both | The most bytes of one file (2.30). |
| `limits.max_file_depth` | integer 1 to 16 | `12` | V | both | The most segments of the path of a file (2.30). |
| `limits.max_inventories` | integer 1 to 1024 | `64` | V | both | The most inventories of the volume (2.30). |
| `limits.max_hosts_per_inventory` | integer 1 to 10000 | `1000` | V | both | The most hosts of one inventory (2.30). |
| `limits.max_playbooks` | integer 1 to 4096 | `256` | V | both | The most playbooks of the volume (2.30). |
| `limits.max_yaml_depth` | integer 1 to 64 | `32` | V | both | The most levels of the nodes of one YAML file (2.5). |
| `limits.max_role_depth` | integer 1 to 32 | `8` | V | both | The most levels of the chain of roles of a pair (9.15). |
| `limits.max_run_vars` | integer 1 to 1000 | `200` | V | both | The most Run variables in one run request (4.4). |
| `limits.max_run_value_bytes` | size 64 to 65536 | `4096` | V | both | The most bytes of one typed value (4.4). |
| `limits.max_run_vars_bytes` | size 1024 to 1048576 | `65536` | V | both | The most bytes of the variables file of a run (4.4, 4.14). |
| `limits.max_stored_keys` | integer 1 to 1024 | `64` | V | both | The most stored keys on the server (2.24, 5.25). Forbidden when `runner.server_key_store` is not `true` (C15). |
| `limits.max_signatures_per_host` | integer 1 to 64 | `16` | V | both | The most signatures of one host in one run (4.23). |

### 6.15 Stage 2: the checks of the values

Stage 2 runs after the table of keys. It checks what the table cannot express:

1. Each path is canonical (6.6).
2. This number is not used. The key `server.base_path` does not exist, so a file that has it stops at stage 1 with `server.base_path: unknown attribute`.
3. `storage.secret_key` has exactly 64 lower-case hexadecimal characters. The error never shows the value.
4. `telemetry.otlp_endpoint` is a URL with the scheme `http` or `https`, a host and an optional port, with no path, query, fragment or user info. `access.pdp.url` has the same form, and it can have a path.
5. `access.identity.header` has 1 to 64 token characters of RFC 9110, and it does not name a reserved header.
6. `access.identity.public_keys` is PEM text or a JWK Set with 1 to 16 keys of `Ed25519` or `ES256`.
7. `access.identity.max_age` and `access.identity.clock_skew` are whole numbers of seconds.
8. Each CA file is a regular file of 1 MiB at most, with 1 to 64 PEM blocks `CERTIFICATE` and no other text. Each block is an X.509 certificate.
9. Each entry of `server.allowed_hosts` is a host name, an IPv4 address or an IPv6 address in brackets, with an optional port from 1 to 65535. An entry occurs one time. The key is necessary when `server.listen` is not a loopback address (7.4).
10. The label of the block `storage.volume` follows the rule of the volume id (2.1).
11. `storage.volume.inventories_dir` and `storage.volume.playbooks_dir` follow the rule of the relative path (6.6). They are different, and neither one is inside the other.
12. Each item of `storage.volume.excluded_dirs` follows the rule of the relative path (6.6), and occurs one time.
13. Each item of `playbooks.modules` matches `^[a-z0-9_]+\.[a-z0-9_]+\.[a-z0-9_]+$`. Each item of `playbooks.lookups` matches `^[a-z0-9_]+$` or that full form. An item occurs one time in its list.
14. Each item of `runner.key_types`, `runner.ssh_ports`, `runner.collections_paths` and `runner.sandbox_read_paths` occurs one time. Each path of the two lists of paths is canonical.

`check-config` runs the three stages. It reads no file of the volume and no file of the seed folder. The command `check-files` reads them (6.33). `serve` also runs the start checks of this section, before it opens a port. A failed start check stops the start, and the error names the key and the cause.

The start check of each profile:

- `access.pdp.url`, `telemetry.otlp_endpoint` or `storage.postgres.host` names a host by a name, and a line `hosts` of `/etc/nsswitch.conf` holds a word other than `files` and `dns`. The error names the key and the word (4.20).

Pupitre reads the file as glibc does. A line that starts with `#` is a comment. The name ends at a white space or `:`. An action in `[` and `]` is no word, and a `#` in a line is a word. Each line with the name `hosts` counts. The commands `import-volume` and `export-volume` of the profile `postgres` run this check too.

The start checks of the profile `volume`:

- `storage.volume.path` exists and is a folder (2.16).
- `inventories_dir` and `playbooks_dir` exist as folders inside the volume.
- The volume is a folder mount. A single-file bind mount stops the start, because `rename` cannot replace it (2.16).
- The parent folder of `storage.sqlite.path` exists and is a folder.
- With `storage.read_only = false`, the write probe of 2.16 works. A volume that Pupitre cannot write stops the start. The error names the key `storage.volume.path` and the cause.
- With `storage.read_only = true`, Pupitre makes no probe and removes no temporary file (2.32).
- After `realpath`, a path of C6 is equal to or inside the data folder: `storage.postgres.seed_path` or `storage.volume.path`. These paths are the configuration file, each `_file` path, `runner.known_hosts_file`, `runner.ansible_playbook`, `runner.ansible_python` and each `ca_file`. This check runs before `serve` reads the seed folder, also with `runner.enabled = false`. The error names the key of the file, the path and the data folder. The key of the configuration file is `config file`.
- After `realpath`, `storage.sqlite.path` does not overlap `storage.volume.path`. This check runs also with `runner.enabled = false`. The error names the key `storage.sqlite.path`, the path and the data folder.
- The checks of C6 compare paths after `realpath`. They cannot see a bind mount of one folder in a second place. A file that a key names, in a second mount of the data folder, passes the check. Do not mount a data folder in a second place.
- A read-only store that holds no file stops the start (2.32).

The start checks of the profile `postgres`:

- The table `volumes` has no row with an id other than the label of `storage.volume`. The error names the key `storage.volume` and the id of the row (2.19).
- An account other than the owner of the schema `pupitre` has the right `CREATE` on it or is a member of the owner. An object in the schema has another owner. Such an account has a right on a table of the schema. The schema holds a trigger, a policy or a rule that the base schema does not make. A superuser of PostgreSQL and an account with `CREATEROLE` are not such accounts (7.13). The error names the key `storage.postgres` and the account or the object (2.28).
- With the key `storage.postgres.seed_path`, `serve` reads and checks the seed folder before it opens a store (2.29). A folder that breaks a rule of 2.29 stops the start. This includes an absent folder and a folder with no file. `serve` then opens no connection to the database. The error names the key `storage.postgres.seed_path`, the cause and the path.
- With the key `storage.postgres.seed_path`, the seed writes after the checks above and before the first load of the model. A fault of the database during the seed stops the start, as a fault of each other check of this list does. The error names the key `storage.postgres` and the cause.
- After `realpath`, a path of C6 is equal to or inside the data folder: `storage.postgres.seed_path` or `storage.volume.path`. These paths are the configuration file, each `_file` path, `runner.known_hosts_file`, `runner.ansible_playbook`, `runner.ansible_python` and each `ca_file`. This check runs before `serve` reads the seed folder, also with `runner.enabled = false`. The error names the key of the file, the path and the data folder. The key of the configuration file is `config file`.
- The checks of C6 compare paths after `realpath`. They cannot see a bind mount of one folder in a second place. A file that a key names, in a second mount of the data folder, passes the check. Do not mount a data folder in a second place.
- A read-only store that holds no file stops the start (2.32).

Each instance with `runner.enabled = true` runs start checks of the work folder and the sandbox, because it runs the helper (10.3). With `runner.sandbox = "landlock"`, they make a test rule set of Landlock. Then they start a test child: `sandbox-exec` with the rules of the phase `plan` on an empty plan folder, and `runner.ansible_python` with `-c` and an empty script. A child that does not end with the code 0 stops the start with the key `runner.sandbox` (4.20). A kernel with no Landlock of ABI 6 stops the start.

The runner node runs more start checks, before it starts the runner loop (4.7, 7.8). They check the known hosts file and the program `ansible-playbook`.

These checks also stop the start of an instance with `runner.enabled = true`:

- After `realpath`, two paths of C6 overlap. For a path that does not exist, `realpath` resolves the longest part of the path that exists. The error names the key, the path and the other path. It tells the place: `inside` or `which holds`.
- On the runner node, `runner.secrets_dir` is not on `tmpfs` or `ramfs`, is below `/dev/shm`, or does not have the mode 0700. The error names the key, the expected file system and the path.
- `runner.work_dir` and `runner.secrets_dir` name a folder of the user of the process. Pupitre makes an absent folder with the mode 0700. A folder of another user, for example the mount point of a volume that root owns, stops the start. The error starts with `<key>: expected a folder of the user of the process, found the user <uid>` and ends with ` (path <path>)`. Name a sub-folder of the mount point. The parent folder must exist and be writable for the user of Pupitre.
- `/run/user/<uid>/bus` or `/run/user/<uid>/systemd/private` exists for the user of Pupitre. The error names `runner.sandbox` and the path (7.2).
- With `runner.sandbox = "landlock"`, the user of Pupitre is root, or the process has a capability in its effective, permitted or ambient set. The error names `runner.sandbox` and the user or the set.
- With `runner.sandbox = "landlock"`, the process of Pupitre has a supplementary group. The error names `runner.sandbox` and the group.
- With `runner.sandbox = "landlock"`, the real, effective and saved groups of the process are not all the group of its user in `/etc/passwd`. A file `/etc/passwd` with no line for the user also stops the start.
- With `runner.cgroup = "delegated"`, the instance cannot prepare the base or make a leaf cgroup with the controllers `pids` and `memory` (4.21). The error is `runner.cgroup: expected a delegated cgroup subtree with the controllers pids and memory: <cause> (path <path>)`.

The runner node runs the program with `--version`, and the line `ansible-playbook [core X.Y.Z]` MUST show `core 2.19` or later. An older version stops the start. An output that the runner cannot read also stops the start. The error names the key `runner.ansible_playbook`, the expected range and the version found.

The line `python version = ... (<path>)` of the same output names the interpreter of ansible-core. `runner.ansible_python` MUST be this path. Another path stops the start, and the error names the key, its value and the path that Ansible gives. The helper runs with this interpreter (10.3).

On an instance with `runner.execute = false`, Pupitre starts `runner.ansible_python` with `-c` and the import of `ansible.release`. A version below 2.19 stops the start. The error names the key `runner.ansible_python`, the expected range and the version found.

Each line of `runner.known_hosts_file` names a host by its inventory host name, not by its address (4.22). The runner does not check the names in the file at start. The operator removes the line of a host that is deleted (7.13).

### 6.16 Errors and contradictions

An error has the form `<key>: <message> (line <n>)`. The key is in the form of `print-config`, for example `storage.volume "web".path`. The message gives the expected type or range, and the value, never a secret value.

Stage 3 checks the contradictions. A rule that names a key with a default applies to the default when the key is absent. Each contradiction stops the start:

| Id | Keys | Rule |
|---|---|---|
| C1 | `server.listen`, `server.ops_listen` | The two keys have the same port. |
| C2 | `storage.sqlite`, `runner.enabled`, `runner.execute` | The profile `volume` with `runner.enabled = true` and `runner.execute = false`. The profile `volume` has one instance, so it is the runner node. |
| C3 | `storage.sqlite`, `storage.postgres` | Both blocks are present, or none is present. |
| C4 | `storage.volume` | The block is absent, or more than one block is present. |
| C5 | `storage.volume.path`, `storage.volume.rescan_interval`, `storage.postgres` | One of the two keys is present with `storage.postgres`. `storage.volume.path` is absent with `storage.sqlite`. |
| C6 | `storage.volume.path`, `storage.postgres.seed_path`, `storage.sqlite.path`, `runner.work_dir`, `runner.secrets_dir`, `runner.sandbox_read_paths`, `runner.collections_paths`, the configuration file, each `_file` path, `runner.known_hosts_file`, `runner.ansible_playbook`, `runner.ansible_python`, each `ca_file`, the fixed paths of the sandbox (4.20, 4.22) | In the profile `postgres`, `storage.postgres.seed_path` takes the place of `storage.volume.path` among the first four paths. Two of the first four paths overlap: they are equal, or one is inside the other. One of the first four paths overlaps a path of the two lists. A path of `runner.sandbox_read_paths` is `/`, `/home`, `/etc`, `/run`, `/dev`, `/tmp` or `/var`. The configuration file or a `_file` path is equal to or inside a path of the two lists, or holds one. The data folder is `storage.postgres.seed_path` in the profile `postgres`, and `storage.volume.path` in the profile `volume`. The configuration file, a `_file` path, `runner.known_hosts_file`, `runner.ansible_playbook`, `runner.ansible_python` or a `ca_file` path is equal to or inside the data folder. The entries of `runner.path` are not compared with the data folder. With `runner.sandbox = "none"`, an entry of `runner.path` must not be inside the data folder. The error about the configuration file has the key `config file`. One of the first four paths, the configuration file or the `_file` path of a secret overlaps a fixed path of the sandbox. The fixed paths are `/usr`, `/bin`, `/sbin`, `/lib`, `/lib32`, `/lib64`, the files of `/etc` of 4.20, `/etc/ssl`, `/proc`, `/dev/null`, `/dev/zero`, `/dev/random`, `/dev/urandom` or `/dev/shm`. The fixed paths apply only with `runner.enabled = true`. |
| C7 | `access.pdp.plain_http`, `access.pdp.url` | The value of `plain_http` does not agree with the scheme of the URL. |
| C8 | `telemetry.ca_file`, `telemetry.otlp_endpoint` | The CA file is absent with an `https` endpoint, or present with an `http` endpoint. |
| C9 | `access.mode`, `access.options_max_questions`, `limits.max_inventories`, `runner.enabled`, `runner.server_key_store`, `storage.read_only` | The mode is `authzen`, and `access.options_max_questions` is below the larger of the two numbers of 3.15. |
| C10 | `runner.lease_ttl`, `runner.input_ttl`, `storage.sqlite` | One of the two keys is present with `storage.sqlite`. The profile `volume` has one instance and no lease. |
| C11 | `runner.run_timeout`, `runner.plan.timeout`, `runner.ssh_connect_timeout`, `runner.ssh_sign_timeout`, `runner.signer_lost_grace` | One of the four other keys is equal to, or above, `runner.run_timeout`. Each one MUST end before the run (10.23, 4.22, 4.23, 4.24). |
| C12 | `runner.key_types`, `runner.key_rsa_min_bits` | `runner.key_rsa_min_bits` is present and the list has no `rsa`, or it is absent and the list has `rsa`. |
| C13 | `access.mode`, `runner.allow_apply_in_open_mode` | The mode is `authzen` and the key is present (3.22). |
| C14 | `storage.volume.excluded_dirs`, `storage.volume.inventories_dir`, `storage.volume.playbooks_dir` | An excluded folder is equal to, or holds, the folder of the inventories or the folder of the playbooks. |
| C15 | `limits.max_stored_keys`, `runner.server_key_store` | `limits.max_stored_keys` is in the file, and `runner.server_key_store` is not `true`. This rule reads the file, not the default. |
| C16 | `runner.stored_key_max_age`, `runner.server_key_store`, `runner.browser_key_store` | `runner.stored_key_max_age` is present and both store keys are `false`, or it is absent and one of them is `true`. |
| C17 | `storage.read_only`, `storage.postgres.seed_path` | `storage.read_only` is `true` and `storage.postgres.seed_path` is present. A read-only store takes no seed. |
| C18 | `storage.read_only`, `storage.volume.history_keep` | `storage.read_only` is `false` and `storage.volume.history_keep` is absent, or `storage.read_only` is `true` and the key is present. A read-only store keeps no version. |
| C19 | `storage.postgres.tls_mode`, `storage.postgres.ca_file`, `storage.postgres.server_name` | `tls_mode` is `verify-full` and `ca_file` is absent, or `tls_mode` is `disable` and `ca_file` or `server_name` is present. |
| C20 | `storage.postgres.tls_mode`, `storage.postgres.host`, `storage.postgres.server_name` | `tls_mode` is `verify-full`, `host` is an IP address and `server_name` is absent. A certificate holds a DNS name, so the host cannot give it. |

C17 to C20 are rules of stage 3. The table of keys marks `history_keep`, `seed_path`, `ca_file` and `server_name` with manual conditions, so stage 1 does not refuse them first.

The messages of the storage contradictions and of the key stores give the key, the expected value and the value found:

```text
storage: expected the block "sqlite" or the block "postgres", found both. The two profiles never mix.
storage: expected the block "sqlite" or the block "postgres", found none
storage.volume: expected exactly one block, found 2 (labels "web", "db")
storage.volume.path: not permitted with storage.postgres (the files are in PostgreSQL)
storage.volume.path: necessary with storage.sqlite
storage.volume.rescan_interval: not permitted with storage.postgres (the files are in PostgreSQL)
runner.lease_ttl: not permitted with storage.sqlite (one instance, no lease)
runner.input_ttl: not permitted with storage.sqlite (one instance, no lease)
limits.max_stored_keys: not permitted unless runner.server_key_store = true (the server keeps no key)
runner.stored_key_max_age: not permitted when runner.server_key_store and runner.browser_key_store are false (no key is stored)
runner.stored_key_max_age: necessary when runner.server_key_store or runner.browser_key_store is true
storage.read_only: missing attribute; expected a boolean
storage.postgres.seed_path: not permitted with storage.read_only = true (a read-only store takes no seed)
storage.volume.history_keep: not permitted with storage.read_only = true (a read-only store keeps no version)
storage.volume.history_keep: missing attribute; expected an integer from 1 to 10000, necessary with storage.read_only = false
storage.postgres.ca_file: missing attribute; expected an absolute path of 1 to 4096 bytes, necessary with storage.postgres.tls_mode = "verify-full"
storage.postgres.ca_file: not permitted with storage.postgres.tls_mode = "disable"
storage.postgres.server_name: not permitted with storage.postgres.tls_mode = "disable"
storage.postgres.server_name: missing attribute; expected a DNS name that the certificate holds, because the host of storage.postgres ("192.0.2.10") is an IP address
storage.postgres.seed_path: expected a canonical absolute path with no `.` or `..` segment, no repeated `/` and no `/` at the end, found "/opt/seed/"
```

### 6.17 Warnings

A warning never stops the start. `serve` writes each one in the log at the level `warn`, at each start. `check-config` writes each one on the standard error.

| Event | Cause |
|---|---|
| `access.mode_open` | `access.mode = "open"` |
| `access.pdp_plain_http` | `access.pdp.plain_http = true` |
| `runner.apply_in_open_mode` | `runner.allow_apply_in_open_mode = true` |
| `telemetry.plain_http` | An `http` endpoint for OTLP |
| `runner.sandbox_none` | `runner.sandbox = "none"` with `runner.enabled = true` |

### 6.18 The profile `volume`

The profile `volume` serves one Ansible folder on disk. One instance runs. It needs the blocks `storage.volume` and `storage.sqlite`. It forbids the block `storage.postgres`, and the keys `runner.lease_ttl` and `runner.input_ttl`.

`print-reference --format hcl --profile volume` writes a complete file of this form (6.23). The file has no telemetry, the mode `open` and the runner node with the sandbox `landlock`.

```hcl
server {
  listen     = "127.0.0.1:8080"
  ops_listen = "127.0.0.1:9090"
}

log {
  level = "info"
}

telemetry {
  enabled = false
}

storage {
  secret_key_file = "/run/secrets/pupitre/store-key"
  read_only       = false

  volume "web" {
    path            = "/srv/ansible"
    rescan_interval = "5s"
    inventories_dir = "inventories"
    playbooks_dir   = "playbooks"
    excluded_dirs   = ["secrets"]
    history_keep    = 100
  }

  sqlite {
    path      = "/var/lib/pupitre/state.db"
    max_bytes = 4294967296
  }
}

access {
  mode = "open"
}

runner {
  enabled                  = true
  execute                  = true
  allow_apply_in_open_mode = false
  max_hosts                = 100
  work_dir                 = "/var/lib/pupitre/runner"
  secrets_dir              = "/run/pupitre"
  ansible_playbook         = "/usr/bin/ansible-playbook"
  ansible_python           = "/usr/bin/python3"
  path                     = "/usr/local/bin:/usr/bin:/bin"
  known_hosts_file         = "/etc/pupitre/known_hosts"
  ssh_kex_policy           = "prefer"
  run_timeout              = "2h"
  sandbox                  = "landlock"
  cgroup                   = "none"
  collections_paths        = []
  key_types                = ["ed25519", "ecdsa-p256"]
  key_require_passphrase   = true
  key_min_kdf_rounds       = 100
  server_key_store         = false
  browser_key_store        = true
  stored_key_max_age       = "720h"
}

playbooks {
  modules = ["ansible.builtin.template", "ansible.builtin.systemd_service"]
  lookups = []
}
```

This file sets no `limits.max_stored_keys`, because `runner.server_key_store = false` (C15).

### 6.19 The profile `postgres`

The profile `postgres` keeps the files and the run state in PostgreSQL. Several instances can serve at one time. They share one database, and the database holds one volume (2.19). It needs the blocks `storage.volume` and `storage.postgres`. It forbids the block `storage.sqlite`, and the keys `storage.volume.path` and `storage.volume.rescan_interval`.

An instance that is not a candidate for the runner node has `runner.execute = false` and no key of the runner node. It keeps `runner.enabled` and the keys that 6.12 gives for each instance.

`print-reference --format hcl --profile postgres` writes a complete file of this form (6.23). The file has no telemetry, TLS to PostgreSQL, the mode `authzen` and the runner node with the sandbox `landlock`.

```hcl
server {
  listen        = "0.0.0.0:8080"
  ops_listen    = "0.0.0.0:9090"
  allowed_hosts = ["pupitre.example.test"]
}

log {
  level = "info"
}

telemetry {
  enabled = false
}

storage {
  secret_key_file = "/run/secrets/pupitre/store-key"
  read_only       = false

  volume "web" {
    inventories_dir = "inventories"
    playbooks_dir   = "playbooks"
    excluded_dirs   = ["secrets"]
    history_keep    = 100
  }

  postgres {
    host              = "db-01.example.test"
    port              = 5432
    database          = "pupitre"
    user_file         = "/run/secrets/pg/username"
    password_file     = "/run/secrets/pg/password"
    tls_mode          = "verify-full"
    ca_file           = "/run/secrets/pg-ca/ca.crt"
    server_name       = "db-01.example.test"
    max_connections   = 8
    connect_timeout   = "5s"
    statement_timeout = "10s"
    poll_interval     = "5s"
  }
}

access {
  mode = "authzen"

  identity {
    header           = "X-Identity-Token"
    issuer           = "https://example.org"
    audience         = "pupitre"
    public_keys_file = "/run/secrets/edge/jwks.json"
    max_age          = "5m"
    clock_skew       = "1m"
  }

  pdp {
    url             = "https://example.com:4182"
    token_file      = "/run/secrets/pdp/token"
    ca_file         = "/run/secrets/pdp/ca.pem"
    plain_http      = false
    timeout         = "500ms"
    cache_ttl       = "30s"
    max_connections = 4
  }
}

runner {
  enabled                = true
  execute                = true
  max_hosts              = 100
  work_dir               = "/var/lib/pupitre/runner"
  secrets_dir            = "/run/pupitre"
  ansible_playbook       = "/usr/bin/ansible-playbook"
  ansible_python         = "/usr/bin/python3"
  path                   = "/usr/local/bin:/usr/bin:/bin"
  known_hosts_file       = "/etc/pupitre/known_hosts"
  ssh_kex_policy         = "prefer"
  run_timeout            = "2h"
  sandbox                = "landlock"
  cgroup                 = "delegated"
  collections_paths      = []
  key_types              = ["ed25519", "ecdsa-p256", "rsa"]
  key_rsa_min_bits       = 3072
  key_require_passphrase = true
  key_min_kdf_rounds     = 100
  server_key_store       = true
  browser_key_store      = true
  stored_key_max_age     = "720h"
}

playbooks {
  modules = ["ansible.builtin.template", "ansible.builtin.systemd_service"]
  lookups = []
}
```

This file sets no `limits.max_stored_keys`. The default applies, because `runner.server_key_store = true` (6.14).

This file has no key `storage.postgres.seed_path`, because the key is optional. To fill a new store from a folder, add the line `seed_path = "/var/lib/pupitre/seed"` to the block `storage.postgres` (2.29). The seed needs `read_only = false`.

### 6.20 Read modes

| Mode | Commands | What it reads |
|---|---|---|
| All | `serve`, `check-config`, `print-config` | Each `_env` and `_file` value |
| Storage | `import-volume`, `export-volume` | The `_env` and `_file` values of the block `storage` only |
| None | `check-files` | No `_env` value and no `_file` value |

A value that a mode does not read shows as `<not read>`. Its form and its source are still checked. `serve` starts only from the mode All. Each mode reads the complete file, with all its blocks, and runs the three stages (6.21). The mode Storage only skips the reads of `_env` and `_file` outside the block `storage`. The mode None skips the reads of `_env` and `_file` in each block.

### 6.21 The three stages

1. Stage 1: the table of keys, the forms and the reads of `_env` and `_file` (6.3 to 6.7).
2. Stage 2: the checks of the values (6.15).
3. Stage 3: the contradictions (6.16).

A stage runs only when the stage before it has no error. The error list is the list of the first stage that fails.

### 6.22 `print-config`

`print-config` prints one line for each key that has a value, in the order of the table of keys:

```text
server.listen = "127.0.0.1:8080"  # file
server.max_connections = 1024  # default
storage.profile = volume (derived)
storage.secret_key = <hidden>  # file:/run/secrets/pupitre/store-key
storage.read_only = false  # file
storage.volume "web".path = "/srv/ansible"  # file
```

- The value has the form of the file. A text is in double quotes with the escapes of JSON. An integer is in decimal. A duration is in its canonical form in quotes. A list is in brackets.
- A secret shows as `<hidden>`.
- A path in a message of C6, the seed, `check-files` (6.33) or `import-volume` (6.27) is a JSON string with more escapes than a value. Another start message can show a path as it is. Write each of these characters as `\uXXXX`: the C0 controls, `DEL`, U+0080 to U+009F, U+2028, U+2029 and each character of the category Cf. Write a character above U+FFFF as a pair of surrogates.
- The source is `file`, `env:VAR`, `file:/path` or `default`.
- A key of the labelled block shows its label: `storage.volume "web".path`.
- A key that is optional, has no default and is absent has no line, for example `storage.postgres.seed_path`. With the key, the line is `storage.postgres.seed_path = "/var/lib/pupitre/seed"  # file`. A key of the block `storage` that is forbidden by `storage.read_only = true` has no line.
- With `storage.postgres.tls_mode = "verify-full"` and no `storage.postgres.server_name`, the line of `server_name` shows the value of `storage.postgres.host` with `(derived)` in place of a source: `storage.postgres.server_name = "db-01.example.test" (derived)`. With `disable`, there is no line. With the key, the line is `storage.postgres.server_name = "db-01.example.test"  # file`.
- The line `storage.profile` has no source. It shows `(derived)`, and the value follows from the block `storage.sqlite` or `storage.postgres` (6.10).

### 6.23 `print-reference`

`print-reference --format hcl --profile volume|postgres` writes a complete file of the profile (6.18, 6.19). `print-reference --format markdown` writes the document `docs/configuration-reference.md`. The two outputs come from the table of keys only. They read no file and no variable.

### 6.24 The start log

`serve` writes the line `server.config` at the level `info` after stage 3. Its field `config` holds one member for each line of `print-config`, with the value as JSON. Its field `sources` holds the source of each key whose source is not `file`. A secret is `"<hidden>"`.

### 6.25 The environment

`main` calls `CapturedEnvironment::capture_and_clear` first, before any other thread starts. It copies each variable, then removes it from the process, except `SSL_CERT_FILE` and `SSL_CERT_DIR`. No code of Pupitre reads these two variables. The engine reads the variables that `_env` attributes name from the copy. A test of the crate `hclconf` checks the capture in its own process.

### 6.26 The command line

| Command | Options | Function |
|---|---|---|
| `serve` | `--config <path>` | Start the server. It first sets `FD_CLOEXEC` on each descriptor above 2 that its parent left open, so no child of the server gets it (4.21). With `storage.postgres.seed_path`, it reads the seed folder before it opens a store, and it runs the seed before it opens a port (2.29). |
| `check-config` | `--config <path>` | Run the three stages and print `the configuration is valid`. It sends nothing on the network. |
| `print-config` | `--config <path>` | Print the effective configuration (6.22). |
| `print-reference` | `--format hcl --profile volume\|postgres`, or `--format markdown` | Print a reference (6.23). |
| `check-files` | `--config <path>` | Read the files of the volume, or the seed folder, and print each fault (6.33). |
| `import-volume` | `--config <path> --from <folder>` | Read a folder into the volume of the profile `postgres` (6.27). It needs `storage.read_only = false`. |
| `export-volume` | `--config <path> --to <folder>` | Write the volume of the profile `postgres` into an empty folder (6.27). It accepts `storage.read_only = true`. |
| `sandbox-exec` | `--rules <path> -- <program> [<argument>]...` | Apply the sandbox of 4.20 to the process, then start the program in its place. Only the runner uses it, through `/proc/self/exe` (4.21). The process takes the phase from its environment (4.19): `main` with the variable `PUPITRE_EVENTS_FILE`, else `plan`. |
| `ssh-signer` | `--rules <path>` | Apply the sandbox of the phase `signer` to the process, read the data of the run from the standard input, and check the sign requests of the broker (4.23). Only the runner uses it. |
| `ssh-broker` | `--rules <path> --run <folder>` | Apply the sandbox of the phase `ssh` to the process, and serve the sockets of the hosts of the run with the SSH connections of the run (4.22). Only the runner uses it. |
| `version` | none | Print `pupitre <version>` and the licence. `--version` and `-V` are the same. |
| `help` | none | Print the usage text. `--help` and `-h` are the same. |

- Each path of an option is absolute. A relative path, a repeated option, an unknown option and an unknown command give the exit code 2. The usage text then goes to the standard error.
- The exit code 0 is a success. The exit code 1 is a configuration error or a failure. The exit code 2 is a command line that is not valid.
- `sandbox-exec` has other exit codes. It ends with 125 when a step of the sandbox fails or when the rules file is not valid. It then writes a line `sandbox-exec: sandbox_failed: ...` on the standard error. It ends with 126 when the program cannot run, and with 127 when it does not find the program. Else its exit code is the code of the program.

### 6.27 The commands `import-volume` and `export-volume`

The two commands work in the profile `postgres` only (2.29). With the block `storage.sqlite`, they stop with exit code 1. The message is `<command>: expected the block "storage.postgres", found "storage.sqlite"`. `<command>` is `import-volume` or `export-volume`.

`pupitre import-volume --config <file> --from <folder>` reads the folder `<folder>` into the volume that the block `storage.volume "<id>"` names. `pupitre export-volume --config <file> --to <folder>` writes the files of that volume into the empty folder `<folder>`. Each folder is an absolute path. The two commands read the layout keys `inventories_dir`, `playbooks_dir` and `excluded_dirs` of the block `storage.volume`. Part 2 (2.29) gives what happens to the files, the versions and the refused files.

- The read mode is Storage (6.20).
- With `storage.read_only = true`, `import-volume` stops with exit code 1. The message is `storage.read_only: expected false for a command that writes to the store, found true`. `export-volume` accepts `true`, because it only reads (2.32).
- The exit code 0 is a success. The exit code 1 is a configuration error or a failure. The exit code 2 is a command line that is not valid.
- A failed import changes nothing: the import is one transaction.
- The export reads one consistent state of the volume in one read transaction. A write during the export does not change the result.
- Both commands can run while instances serve. An instance sees the files that an import writes at its next poll (`storage.postgres.poll_interval`, 2.19).
- The two commands move no run state.
- `import-volume` stops when the walk meets more than `limits.max_volume_files` times `limits.max_file_depth` entries, as the seed does (2.29).
- A path in a message of `import-volume` is a JSON string with the path escapes of 6.22. The form of a line is `<path>: <cause>`.
- `import-volume` makes the store equal to the folder: it replaces and it deletes. To create only the files that the store never held, use the seed of `serve` (2.29).

### 6.28 Limits of the file

| Limit | Value |
|---|---|
| Size of the configuration file | 1 MiB |
| Size of the content of a `_file` value | 65,536 bytes |
| Errors for one key | 10, then one line `and <n> more errors` |
| Errors in one list | 100, then one line `and <n> more errors` |
| Levels of nesting of blocks and lists together | 32 |
| Levels of nesting of the brackets in one expression | 32 |

### 6.29 The log

Pupitre writes the log on the standard error: one JSON object on each line. Each line has `t` (the time of 5.3), `level` (`error`, `warn`, `info` or `debug`), `event` and the fields of the event. A line of a request also has `request_id`. A line never holds a secret, a token, a credential, the content of a file or a value that a person typed (7.9). `log.level` is the lowest level that Pupitre writes.

Only the line `access.decision` names a person, in its field `subject`. No other line, no run record and no version names a person.

### 6.30 The log events

| Event | Level | Fields |
|---|---|---|
| `server.start` | info | `version`, `listen`, `ops_listen` |
| `server.config` | info | 6.24 |
| `server.stop` | info | `reason` |
| `access.mode_open`, `access.pdp_plain_http`, `runner.apply_in_open_mode`, `telemetry.plain_http` | warn | `message` (6.17) |
| `access.decision` | info | `subject`, `action`, `resource`, `match`, `decision`, `cached` |
| `access.no_rule` | error | `method`, `route` |
| `server.internal_error` | error | `route`, `detail`: a defect that the code finds (5.4). `detail` never holds a value or a secret. |
| `store.unavailable` | warn | `method`, `detail`: a call to the store that gives `store_unavailable` (5.4) |
| `access.pdp_failed`, `access.pdp_invalid_answer`, `access.ceiling_unenforceable` | warn | `action`, `resource`, `error` |
| `http.request` | info | `method`, `route`, `status`, `duration_ms` |
| `file.written` | info | `volume`, `path`, `kind` (`create` or `save`), `version`, `etag_before`, `etag_after`: a whole-file write or a creation (2.12, 2.14). It never holds the content. |
| `file.edit` | info | `volume`, `path`, `target`, `version`, `etag_before`, `etag_after`: an edit of one value (2.13). `target` is the target of 5.16 as compact JSON, with no space and with the members in the byte order of their names, for example `{"yaml":[0,"vars","release"]}`. It never holds a value. |
| `file.changed` | info | `volume`, `path`: the rescan finds an external change (2.17) |
| `volume.rescan_rejected` | warn | `volume`, `path`, `reason`: the rescan finds a file that a rule of 2.7 or part 9 refuses (2.17). `reason` is the id of the rule of 9.3 of the first problem of the file, for example `F1`. One line for each change. |
| `volume.limit_exceeded` | error | `volume`, `limit` (2.30) |
| `volume.cleanup_cut` | warn | `volume`, `path`: the removal of leftover temporary files at the open reaches its bound in the folder `path` and stops. The open goes on. |
| `volume.poll_failed` | error | `volume`, `error`: a rescan or a poll of the store fails (2.17) |
| `store.seed.done` | info | `path`, `files`, `created`, `unchanged`, `kept`, `deleted`, `kept_paths`, `duration_ms`: the result of the seed at start (2.29). `path` is the value of `storage.postgres.seed_path`. The counts are the counts of this instance. `deleted` counts the paths whose head version has the kind `delete`. `kept_paths` lists the paths of the `kept` files in the byte order, at most 50, and `kept` holds the full count. `duration_ms` is the time of the seed. A line is written at each start with `storage.postgres.seed_path`, also when `created` is 0. It never holds the content of a file. |
| `store.mac_invalid` | warn | `run`, `result` (`mac` or `columns`): a run record with no valid MAC (2.22) |
| `run.created` | info | `run`, `mode`, `volume`, `inventory`, `playbook`, `hosts` (the count) |
| `run.refused` | warn | `mode`, `inventory`, `playbook`, `code` (`host_busy` or `runner_busy`), `hosts` (the host names, for `host_busy`) |
| `run.started`, `run.finished` | info | `run`, `mode`, `node`, `hosts`, and for `run.finished` also `status`, `reason`, `run_hash` (4.17). `node` is absent for a run that no runner node claimed. |
| `run.cancel` | info | `run` |
| `run.adopted` | warn | `run` |
| `run.lost` | warn | `run`, `reason` (4.31) |
| `run.module_refused` | warn | `run`, `action` (4.25) |
| `run.ssh` | warn | `run`, `host`, `reason`, `count`: a refusal or a failure of the broker (4.22). A host and a reason give a line at their events 1, 2, 4, 8 and so on, and `count` is the count of their events. It never holds a key. The broker writes its lines `run.ssh` to the standard error of Pupitre, with no filter of `log.level`. |
| `run.inputs_opened` | info | `run`: the runner opened the sealed inputs (4.9). It never holds a value. |
| `run.inputs_expired` | warn | `run`: the sealed inputs reached `runner.input_ttl` (4.9), or the bound of the claim (4.8 step 1) |
| `relay.attached`, `relay.detached` | info | `run` (4.24) |
| `relay.mac_refused` | warn | `run`, `n`: a sign request row with a wrong MAC (2.25). The instance drops the row. |
| `lease.seal_key_refused` | warn | `generation`: a lease row whose `seal_key_mac` is wrong (2.21). The instance gives no seal key. |
| `run.signer_lost` | warn | `run`, `grace`: the relay stayed detached for `runner.signer_lost_grace` (4.24) |
| `key.store_ignored` | warn | `count`: the rows of `stored_keys` that Pupitre keeps and ignores, because `runner.server_key_store = false` (2.24) |
| `key.stored` | info | `name`, `action` (`put` or `delete`), `fingerprint`: a stored key on the server (5.25). It never holds the blob. |
| `runner.sandbox` | info | `mode`, `abi`: the value of `runner.sandbox`, and the highest Landlock ABI that the kernel accepts as decimal text. The ABI is `0` when Landlock is off. Each instance with `runner.enabled = true` writes it one time at start, after the start checks. |
| `runner.sandbox_none` | warn | `message` (6.17) |
| `runner.lease_taken` | info | `generation` (2.21) |
| `runner.lease_lost` | warn | `generation` (2.21) |
| `runner.seal_key` | info | `seal_key_id`: the runner made its seal key (4.9). It never holds the key. |
| `runner.store_error` | error | `error`: a call to the store from the loop of the runner node fails (4.7). It also covers the faults of the folders and the cgroup, the stop signals and the relay counter. |
| `plan.failed` | warn | `reason`, `run` for the plan of a run, and `limit` for the reason `limit` (10.20) |

### 6.31 The metrics

`GET /metrics` of the ops listener gives these metrics in the Prometheus text format (5.27). A label never holds a subject, an id of a node, a host name or a value.

The two metrics of the plan count each plan that the helper computes for a run (10.20). `pupitre_plan_seconds` is the time from the start of the helper to the end of the resolution.

`pupitre_runs_total` counts each run that reaches a final status on this instance. `pupitre_plans_total` and `pupitre_plan_seconds` count each plan of a run on this instance.

| Metric | Type | Labels |
|---|---|---|
| `pupitre_http_requests_total` | counter | `route`, `status` |
| `pupitre_http_request_seconds` | histogram | `route` |
| `pupitre_pdp_requests_total` | counter | `result` (`allow`, `deny`, `error`) |
| `pupitre_pdp_cache_hits_total` | counter | |
| `pupitre_store_errors_total` | counter | `method` |
| `pupitre_runs_total` | counter | `mode`, `status` |
| `pupitre_runs_live` | gauge | |
| `pupitre_runs_refused_total` | counter | `code` (`host_busy`, `runner_busy`) |
| `pupitre_signatures_total` | counter | `result` (`signed`, `refused`) |
| `pupitre_volume_refused_files` | gauge | |
| `pupitre_plans_total` | counter | `status` (`complete`, `partial`, `failed`) |
| `pupitre_plan_seconds` | histogram | Buckets 0.1, 0.25, 0.5, 1, 2.5, 5, 10, 30, 60, 120, 300 and 600 seconds |
| `pupitre_telemetry_spans_dropped_total` | counter | |

### 6.32 The spans

With `telemetry.enabled = true`, Pupitre exports spans with OTLP over HTTP to `<endpoint>/v1/traces`, at the period `telemetry.export_interval`. The resource has `service.name` equal to `telemetry.service_name`. The spans are `http.request`, `access.decide`, `store.<method>`, `run.copy`, `run.plan` and `run.child`. A span attribute never holds a secret or the content of a file. Pupitre keeps at most `telemetry.max_queued_spans` spans for the export. Above it, Pupitre drops the new span and counts it (6.31).

Pupitre exports a batch of at most 512 spans. An export has the timeout of 10 s.

`run.plan` is the root span of a trace of its own. It has the attributes `run`, `status` and `reason`, and the status error for a failed plan.

### 6.33 The command `check-files`

`pupitre check-files --config <path>` checks the files that `serve` reads from a folder, before a deploy. It opens no connection to a database and no SQLite file, binds no port and reads no secret. So it runs in a CI job on the files of a commit, or on the built image.

1. The command runs the three stages of 6.21 on the complete file. The read mode is None (6.20): it reads no `_env` value and no `_file` value. It skips the checks of 6.15 that need such a value, and the check of each CA file. A configuration error stops the command with the errors of 6.16, before it reads a folder.
2. In the profile `volume`, the command reads the folder `storage.volume.path`. In the profile `postgres`, it reads the folder `storage.postgres.seed_path`. A file with the profile `postgres` and no `seed_path` stops the command with exit code 1. The message is `storage.postgres.seed_path: absent, so check-files has no folder to check`.
3. The command reads the folder with the reader of `import-volume` and the stops of the seed (2.29), with the limits of the model. It uses the layout keys of the block `storage.volume`, the keys of the block `limits` and the lists of the block `playbooks`.
   - In the profile `postgres`, it applies the owner and mode rules of the seed. The user of the command takes the place of the user of `serve`.
   - In the profile `volume`, it applies the checks of `serve` (2.16) and reports each refused file. It applies no owner rule and no mode rule.
   - After a fault of one file or one folder, the command goes on with the next entry. A fault of a limit of the folder ends the read: it is the last line.
   - The walk also counts each entry that it meets: a regular file, a folder and a refused entry. More than `limits.max_volume_files` times `limits.max_file_depth` entries end the read (2.29).
4. The command opens the folder read-only, also when `storage.read_only = false`. It takes no lock, makes no file and removes no file. So it can run next to a `serve` that uses the folder.
5. The folder that holds no file is a fault in the profile `postgres`, and in the profile `volume` with `storage.read_only = true` (2.32). A folder that holds no file in the profile `volume` with `false` is not a fault.
6. The command does not stop at the first fault. It writes each fault on the standard error, one line for each fault, in the byte order of the paths. A line has the form `<key>: <cause> (path <path>)`. `<key>` is `storage.volume.path` or `storage.postgres.seed_path`. A refused file gives one line for each rule, with the rule id of 9.3.
   - The command writes 100 fault lines at most. Then it writes the line `and <N> more faults`, with the count of the faults that it did not write. The fault of a limit stays the last line.
   - The command keeps in memory the 100 faults of the smallest paths and the count of the others. So the memory does not grow with the count of the faults.
   - `<path>` is a JSON string with the path escapes of 6.22. A name with a C1 control, U+2028, U+2029 or a Cf character shows it as `\uXXXX`, never as raw bytes.
   - The start messages of the seed write a path in the same form.
7. With no fault, the command writes `ok: <N> files` on the standard output. `N` is the count of regular files that it read. It writes each warning of 6.17 on the standard error.

| Exit code | Meaning |
|---|---|
| 0 | The configuration is valid, and the folder has no fault. |
| 1 | The configuration has an error, or the folder has one fault or more. |
| 2 | The command line is not valid. |

The command is stricter than `serve` in the profile `volume` for one thing only: `serve` shows a refused file in red and goes on, and the command reports it as a fault. In the profile `postgres`, a folder that passes `check-files` as the user of `serve` also passes the seed (2.29).

### 6.34 Rewrite a 0.1.1 file

Version 0.1.2 gives no default to a key of the block `storage`. It adds the key `storage.read_only`. It renames two keys of the profile `postgres`. A file of 0.1.1 stops at start until you rewrite it. The old names are unknown keys: Pupitre has no alias.

| In a 0.1.1 file | In a 0.1.2 file |
|---|---|
| (no line) | Add `read_only = false` to the block `storage`. |
| `storage.volume.history_keep` absent (default `100`) | Add `history_keep = 100` to the block `volume`. With `read_only = true`, give no `history_keep`. |
| `storage.volume.rescan_interval` absent (default `5s`) | Add `rescan_interval = "5s"` to the block `volume`, in the profile `volume`. |
| `storage.sqlite.max_bytes` absent (default `4294967296`) | Add `max_bytes = 4294967296` to the block `sqlite`. |
| `storage.postgres.max_connections` absent (default `8`) | Add `max_connections = 8`. |
| `storage.postgres.connect_timeout` absent (default `5s`) | Add `connect_timeout = "5s"`. |
| `storage.postgres.statement_timeout` absent (default `10s`) | Add `statement_timeout = "10s"`. |
| `storage.postgres.poll_interval` absent (default `5s`) | Add `poll_interval = "5s"`. |
| `sslmode = "verify-full"` | `tls_mode = "verify-full"` |
| `sslmode = "disable"` | `tls_mode = "disable"` |
| `tls { ca_file = "..." }` | `ca_file = "..."` in the block `postgres`. |
| `tls { server_name = "..." }` | `server_name = "..."` in the block `postgres`. It is optional when `host` is a DNS name. |

Before:

```hcl
storage {
  secret_key_file = "/run/secrets/pupitre/store-key"

  volume "web" {
    inventories_dir = "inventories"
    playbooks_dir   = "playbooks"
    excluded_dirs   = ["secrets"]
  }

  postgres {
    host          = "db-01.example.test"
    port          = 5432
    database      = "pupitre"
    user_file     = "/run/secrets/pg/username"
    password_file = "/run/secrets/pg/password"
    sslmode       = "verify-full"

    tls {
      ca_file     = "/run/secrets/pg-ca/ca.crt"
      server_name = "db-01.example.test"
    }
  }
}
```

After:

```hcl
storage {
  secret_key_file = "/run/secrets/pupitre/store-key"
  read_only       = false

  volume "web" {
    inventories_dir = "inventories"
    playbooks_dir   = "playbooks"
    excluded_dirs   = ["secrets"]
    history_keep    = 100
  }

  postgres {
    host              = "db-01.example.test"
    port              = 5432
    database          = "pupitre"
    user_file         = "/run/secrets/pg/username"
    password_file     = "/run/secrets/pg/password"
    tls_mode          = "verify-full"
    ca_file           = "/run/secrets/pg-ca/ca.crt"
    server_name       = "db-01.example.test"
    max_connections   = 8
    connect_timeout   = "5s"
    statement_timeout = "10s"
    poll_interval     = "5s"
  }
}
```

Run `pupitre check-config` after the rewrite. It gives the errors of one stage at a time (6.21). Run it again after each fix, until it prints `the configuration is valid`.

### 6.35 Rewrite a 0.1.2 file

Version 0.1.3 removes the key `server.base_path`. Each 0.1.2 file has this key, so each file stops at start with `server.base_path: unknown attribute`. Pupitre has no alias.

| In a 0.1.2 file | In a 0.1.3 file |
|---|---|
| `base_path = "/"` in the block `server` | Remove the line. Pupitre serves from the root. |
| `base_path = "/console/"` in the block `server` | Remove the line. Make the proxy remove the prefix `/console/` (5.2). |

The proxy and the binary change in the same step. The binary of 0.1.2 needs the prefix in the path, and the binary of 0.1.3 needs the path with no prefix. A proxy that keeps the prefix gives `404 not_found` to each request of the new binary.
