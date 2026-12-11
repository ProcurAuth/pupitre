# Pupitre configuration reference

This document is the reference of the configuration keys of Pupitre. It is part of part 6 of the specification. The command `pupitre print-reference --format markdown` generates it from the table of keys in the code. Do not edit it by hand.

Pupitre reads one HCL file. The file is the only source of the configuration. A key whose description gives a default can be absent: the default then applies, and `print-config` shows the source `default`. A key whose description says that it is optional can be absent too: it has no effect, and `print-config` prints no line for it. Each other key that applies is necessary, and each key that does not apply is forbidden.

The column Forms uses three letters. V is a value in the file. E is `<name>_env`, the name of an environment variable. F is `<name>_file`, the absolute path of a file. Give exactly one form for each key. A secret accepts only E and F.

A duration is a text with one whole number and one unit: `ms`, `s`, `m` or `h`. A size is a whole number of bytes. An integer is a whole number with no sign and no zero at the start. A text is in double quotes. A list is texts or whole numbers in brackets with commas.

The profile follows from the block `storage.sqlite` (profile `volume`) or the block `storage.postgres` (profile `postgres`). The reference value is the value that the reference files use. It is not a default. Run `pupitre print-reference --format hcl --profile volume` or `--profile postgres` to get a complete file.

Part 6 of the specification gives the checks after the table of keys, the contradictions and the warnings.

## Blocks

| Block | Count | Necessary when | Forbidden when |
|---|---|---|---|
| `server` | 1 | always | never |
| `log` | 1 | always | never |
| `telemetry` | 1 | always | never |
| `storage` | 1 | always | never |
| `storage.volume "<name>"` | 0 to 1000 | always (exactly one block) | never (exactly one block) |
| `storage.sqlite` | 0 or 1 | the profile is `volume` | the block `storage.postgres` is present |
| `storage.postgres` | 0 or 1 | the profile is `postgres` | the block `storage.sqlite` is present |
| `access` | 1 | always | never |
| `access.identity` | 0 or 1 | `access.mode = "authzen"` | `access.mode = "open"` |
| `access.pdp` | 0 or 1 | `access.mode = "authzen"` | `access.mode = "open"` |
| `runner` | 1 | always | never |
| `runner.plan` | 0 or 1 | never (the block is optional) | `runner.enabled = false` |
| `playbooks` | 0 or 1 | `runner.enabled = true` | `runner.enabled = false` |
| `limits` | 0 or 1 | never (the block is optional) | never |

## Block `server`

The two listeners, the base path, the host names and the limits of the HTTP server (5.1, 5.2, 7.4, 7.10).

| Key | Type and range | Secret | Forms | Necessary when | Forbidden when | Reference value | Description |
|---|---|---|---|---|---|---|---|
| `server.listen` | an IP address and a port in canonical form | no | V | always | never | `"127.0.0.1:8080"` (volume), `"0.0.0.0:8080"` (postgres) | The main listener (5.1). The value is an IP address and a port in canonical form. |
| `server.ops_listen` | an IP address and a port in canonical form | no | V | always | never | `"127.0.0.1:9090"` (volume), `"0.0.0.0:9090"` (postgres) | The ops listener (5.27). Its port is not the port of `server.listen` (C1). |
| `server.base_path` | a text of 1 to 128 bytes with no control character | no | V | always | never | `"/"` | The prefix of the routes of the main listener (5.2). The value is `/`, or a path that starts and ends with `/`. A segment has 1 to 64 characters from `A-Z a-z 0-9 . _ ~ -`, and is not `.` or `..`. |
| `server.allowed_hosts` | a list of 1 to 32 texts, each of 1 to 261 bytes with no space and no control character | no | V | `server.listen` is not a loopback address | never | absent (volume), `["pupitre.example.test"]` (postgres) | The values of the header `Host` that the main listener serves (7.4). Each entry is a host name, an IPv4 address or an IPv6 address in brackets, with an optional port. A request with another value gets `misdirected_request` (5.4). Absent: the default is `localhost`, `127.0.0.1`, `[::1]` and the address of `server.listen`. It applies only to a loopback address. |
| `server.max_connections` | an integer from 16 to 65536 | no | V | never (the key is optional) | never | `1024` | The most open connections of the main listener (7.10). The default is 1024. |
| `server.idle_timeout` | a duration from 1s to 10m | no | V | never (the key is optional) | never | `"75s"` | Pupitre closes a kept connection that is idle for this time (7.10). The default is `75s`. |
| `server.shutdown_grace` | a duration from 5s to 10m | no | V | never (the key is optional) | never | `"30s"` | The longest graceful stop (7.10). The default is `30s`. |
| `server.header_read_timeout` | a duration from 1s to 1m | no | V | never (the key is optional) | never | `"10s"` | The longest read of the request line and the headers (7.10). The default is `10s`. |
| `server.body_read_timeout` | a duration from 1s to 5m | no | V | never (the key is optional) | never | `"30s"` | The longest read of a body (7.10). The default is `30s`. |
| `server.max_request_bytes` | a size in bytes from 65536 to 16777216 | no | V | never (the key is optional) | never | `1048576` | The largest request body (7.10). The default is 1048576. |
| `server.max_inflight_bodies` | an integer from 1 to 4096 | no | V | never (the key is optional) | never | `64` | The most request bodies in flight at one time (7.10). The default is 64. |
| `server.max_page_items` | an integer from 1 to 1000 | no | V | never (the key is optional) | never | `200` | The most items of one list page (5.6). The default is 200. |

## Block `log`

The lowest level of the log (6.29).

| Key | Type and range | Secret | Forms | Necessary when | Forbidden when | Reference value | Description |
|---|---|---|---|---|---|---|---|
| `log.level` | "error", "warn", "info" or "debug" | no | V | always | never | `"info"` | The lowest level that Pupitre writes (6.29). |

## Block `telemetry`

The export of the spans with OTLP (6.32).

| Key | Type and range | Secret | Forms | Necessary when | Forbidden when | Reference value | Description |
|---|---|---|---|---|---|---|---|
| `telemetry.enabled` | a boolean | no | V | always | never | `false` | The value `true` exports the spans with OTLP (6.32). |
| `telemetry.otlp_endpoint` | a text of 1 to 2048 bytes with no control character | no | V, E, F | `telemetry.enabled = true` | `telemetry.enabled = false` | `"http://otel-collector.example.org:4318"` | A URL with the scheme `http` or `https`, a host and an optional port, with no path, query, fragment or user info. Pupitre sends to `<endpoint>/v1/traces`. |
| `telemetry.ca_file` | an absolute path of 1 to 4096 bytes | no | V | `telemetry.enabled = true` and an `https` endpoint | `telemetry.enabled = false`, or an `http` endpoint | `"/run/secrets/otel/ca.pem"` | A PEM file of CA certificates. It is necessary for an `https` endpoint and forbidden for an `http` endpoint (C8). |
| `telemetry.service_name` | a text of 1 to 64 bytes of printable ASCII | no | V | `telemetry.enabled = true` | `telemetry.enabled = false` | `"pupitre"` | The resource attribute `service.name`. |
| `telemetry.export_interval` | a duration from 1s to 5m | no | V | `telemetry.enabled = true` | `telemetry.enabled = false` | `"15s"` | The period of the export. |
| `telemetry.max_queued_spans` | an integer from 1 to 1000000 | no | V | never (the key is optional) | `telemetry.enabled = false` | `2048` | The most spans that wait for the export (6.32). The default is 2048. |

## Block `storage`

The profile, the secret key and the write mode of the store (6.10). The block `storage.sqlite` gives the profile `volume`. The block `storage.postgres` gives the profile `postgres`. No key of this block has a default.

| Key | Type and range | Secret | Forms | Necessary when | Forbidden when | Reference value | Description |
|---|---|---|---|---|---|---|---|
| `storage.secret_key` | a text of 64 to 64 bytes with no control character | yes | E, F | always | never | `secret_key_file = "/run/secrets/pupitre/store-key"` | The secret key of the store (2.27): 64 lower-case hexadecimal characters. All instances of one store have the same key. |
| `storage.read_only` | a boolean | no | V | always | never | `false` | The value `true` makes the store accept no write of a file (2.32). The value `false` makes the store accept them. The keys `storage.volume.history_keep` and `storage.postgres.seed_path` depend on it (C17, C18). |

## Block `storage.volume "<name>"`

The volume (2.1, 2.2). Exactly one block, in both profiles (C4). Its label is the id of the volume.

| Key | Type and range | Secret | Forms | Necessary when | Forbidden when | Reference value | Description |
|---|---|---|---|---|---|---|---|
| `storage.volume "<name>".path` | an absolute path of 1 to 4096 bytes | no | V | the block `storage.sqlite` is present | the block `storage.postgres` is present | `"/srv/ansible"` (volume), absent (postgres) | The folder of the volume (2.16). |
| `storage.volume "<name>".rescan_interval` | a duration from 1s to 1h | no | V | the block `storage.sqlite` is present | the block `storage.postgres` is present | `"5s"` (volume), absent (postgres) | The period of the rescan for external changes (2.17). |
| `storage.volume "<name>".inventories_dir` | a text of 1 to 4096 bytes with no control character | no | V | always | never | `"inventories"` | The relative path of the folder of the inventories (2.2, 6.6). |
| `storage.volume "<name>".playbooks_dir` | a text of 1 to 4096 bytes with no control character | no | V | always | never | `"playbooks"` | The relative path of the folder of the playbooks (2.2, 6.6). |
| `storage.volume "<name>".excluded_dirs` | a list of 0 to 16 texts, each of 1 to 4096 bytes with no control character | no | V | always | never | `["secrets"]` | A list of 0 to 16 relative paths, each one time. Pupitre never reads, lists or copies them (2.2, 2.7). The list `[]` is permitted. |
| `storage.volume "<name>".history_keep` | an integer from 1 to 10000 | no | V | `storage.read_only = false` | `storage.read_only = true` | `100` | The versions that Pupitre keeps for each file (2.15). It is necessary with `storage.read_only = false` and forbidden with `true` (C18). |

## Block `storage.sqlite`

The SQLite file of the run state. It gives the profile `volume` (2.18).

| Key | Type and range | Secret | Forms | Necessary when | Forbidden when | Reference value | Description |
|---|---|---|---|---|---|---|---|
| `storage.sqlite.path` | an absolute path of 1 to 4096 bytes | no | V | the block `storage.sqlite` is present | the block `storage.postgres` is present | `"/var/lib/pupitre/state.db"` (volume), absent (postgres) | The SQLite file of the run state (2.18). It is outside the volume, and its parent folder exists. |
| `storage.sqlite.max_bytes` | a size in bytes from 67108864 to 1099511627776 | no | V | the block `storage.sqlite` is present | the block `storage.postgres` is present | `4294967296` (volume), absent (postgres) | The size at which Pupitre refuses a new run (2.18, 7.10). |

## Block `storage.postgres`

The connection to PostgreSQL. It gives the profile `postgres` (2.19).

| Key | Type and range | Secret | Forms | Necessary when | Forbidden when | Reference value | Description |
|---|---|---|---|---|---|---|---|
| `storage.postgres.host` | a DNS name of 1 to 253 bytes, or an IP address | no | V | the block `storage.postgres` is present | the block `storage.sqlite` is present | absent (volume), `"db-01.example.test"` (postgres) | The host of the PostgreSQL server. |
| `storage.postgres.port` | an integer from 1 to 65535 | no | V | the block `storage.postgres` is present | the block `storage.sqlite` is present | absent (volume), `5432` (postgres) | The port of the PostgreSQL server. |
| `storage.postgres.database` | a text of 1 to 63 bytes with no control character | no | V | the block `storage.postgres` is present | the block `storage.sqlite` is present | absent (volume), `"pupitre"` (postgres) | The name of the database. It holds one volume and serves only Pupitre (2.19, 7.2). |
| `storage.postgres.user` | a text of 1 to 63 bytes with no control character | no | V, E, F | the block `storage.postgres` is present | the block `storage.sqlite` is present | absent (volume), `user_file = "/run/secrets/pg/username"` (postgres) | The name of the account. |
| `storage.postgres.password` | a text of 1 to 1024 bytes | yes | E, F | the block `storage.postgres` is present | the block `storage.sqlite` is present | absent (volume), `password_file = "/run/secrets/pg/password"` (postgres) | The password of the account. |
| `storage.postgres.tls_mode` | "verify-full" or "disable" | no | V | the block `storage.postgres` is present | the block `storage.sqlite` is present | absent (volume), `"verify-full"` (postgres) | The value `verify-full` checks the certificate and the name. The value `disable` uses no TLS. |
| `storage.postgres.ca_file` | an absolute path of 1 to 4096 bytes | no | V | `storage.postgres.tls_mode = "verify-full"` | `storage.postgres.tls_mode = "disable"` | absent (volume), `"/run/secrets/pg-ca/ca.crt"` (postgres) | A PEM file of CA certificates (6.15). It is necessary with `verify-full` and forbidden with `disable` (C19). |
| `storage.postgres.server_name` | a DNS name of 1 to 253 bytes | no | V | `storage.postgres.tls_mode = "verify-full"` and `storage.postgres.host` is an IP address | `storage.postgres.tls_mode = "disable"` | absent (volume), `"db-01.example.test"` (postgres) | The name that the certificate MUST hold. With `verify-full` the key is optional: when it is absent, the name is `storage.postgres.host`. The key is necessary when the host is an IP address (C20) and forbidden with `disable` (C19). |
| `storage.postgres.max_connections` | an integer from 2 to 64 | no | V | the block `storage.postgres` is present | the block `storage.sqlite` is present | absent (volume), `8` (postgres) | The size of the connection pool (2.19). |
| `storage.postgres.connect_timeout` | a duration from 1s to 1m | no | V | the block `storage.postgres` is present | the block `storage.sqlite` is present | absent (volume), `"5s"` (postgres) | The longest wait for a connection (2.19). |
| `storage.postgres.statement_timeout` | a duration from 100ms to 1m | no | V | the block `storage.postgres` is present | the block `storage.sqlite` is present | absent (volume), `"10s"` (postgres) | The longest statement (2.19). |
| `storage.postgres.poll_interval` | a duration from 1s to 5m | no | V | the block `storage.postgres` is present | the block `storage.sqlite` is present | absent (volume), `"5s"` (postgres) | The period of the poll for changes of the files (2.19). |
| `storage.postgres.seed_path` | an absolute path of 1 to 4096 bytes | no | V | never (the key is optional) | `storage.read_only = true` | `"/var/lib/pupitre/seed"` | The folder of the seed (2.29). The key is optional. Absent: the store gets no seed. It is forbidden with `storage.read_only = true` (C17). |

## Block `access`

The access mode (section 3).

| Key | Type and range | Secret | Forms | Necessary when | Forbidden when | Reference value | Description |
|---|---|---|---|---|---|---|---|
| `access.mode` | "open" or "authzen" | no | V | always | never | `"open"` (volume), `"authzen"` (postgres) | The access mode (3.2). The mode `open` writes a warning at each start (6.17). |
| `access.options_max_questions` | an integer from 1 to 10000 | no | V | never (the key is optional) | `access.mode = "open"` | `200` | The most questions of one list request or options request (3.15, 3.16). The default is 200. |
| `access.options_page_items` | an integer from 1 to 50 | no | V | never (the key is optional) | `access.mode = "open"` | `50` | The most items of one page of the options route (3.16). The default is 50. |

## Block `access.identity`

The identity token of the edge (3.4).

| Key | Type and range | Secret | Forms | Necessary when | Forbidden when | Reference value | Description |
|---|---|---|---|---|---|---|---|
| `access.identity.header` | a text of 1 to 64 bytes with no control character | no | V | always | never | absent (volume), `"X-Identity-Token"` (postgres) | The name of the header that holds the identity token (3.4): 1 to 64 token characters (RFC 9110). It is not a reserved header. |
| `access.identity.issuer` | a text of 1 to 1024 bytes with no control character | no | V | always | never | absent (volume), `"https://example.org"` (postgres) | The value that the claim `iss` MUST have (3.4). |
| `access.identity.audience` | a text of 1 to 256 bytes with no control character | no | V | always | never | absent (volume), `"pupitre"` (postgres) | The service id (3.6). |
| `access.identity.public_keys` | a text of 1 to 65536 bytes | no | V, E, F | always | never | absent (volume), `public_keys_file = "/run/secrets/edge/jwks.json"` (postgres) | The public keys of the edge (3.4): PEM text, or a JWK Set with 1 to 16 keys. |
| `access.identity.max_age` | a duration from 1s to 24h | no | V | always | never | absent (volume), `"5m"` (postgres) | The longest life of a token (3.4). A whole number of seconds. |
| `access.identity.clock_skew` | a duration from 0s to 5m | no | V | always | never | absent (volume), `"1m"` (postgres) | The skew that applies to `iat`, `exp` and `nbf` (3.4). A whole number of seconds. |

## Block `access.pdp`

The link to the policy decision point (3.5).

| Key | Type and range | Secret | Forms | Necessary when | Forbidden when | Reference value | Description |
|---|---|---|---|---|---|---|---|
| `access.pdp.url` | a text of 1 to 2048 bytes with no control character | no | V, E, F | always | never | absent (volume), `"https://example.com:4182"` (postgres) | The address of the PDP (3.5): a URL with the scheme `http` or `https`, a host, an optional port and an optional path, with no user info, query or fragment. |
| `access.pdp.token` | a text of 1 to 4096 bytes with no space and no control character | yes | E, F | always | never | absent (volume), `token_file = "/run/secrets/pdp/token"` (postgres) | The credential of Pupitre at the PDP (3.5). |
| `access.pdp.ca_file` | an absolute path of 1 to 4096 bytes | no | V | `access.pdp.plain_http = false` | `access.pdp.plain_http = true` | absent (volume), `"/run/secrets/pdp/ca.pem"` (postgres) | A PEM file of CA certificates. It is necessary when `access.pdp.plain_http = false`. |
| `access.pdp.plain_http` | a boolean | no | V | always | never | absent (volume), `false` (postgres) | The value `true` accepts an `http` URL, with a warning (6.17). It MUST agree with the scheme of `access.pdp.url` (C7). |
| `access.pdp.timeout` | a duration from 10ms to 1m | no | V | always | never | absent (volume), `"500ms"` (postgres) | The longest wait for the PDP (3.18). |
| `access.pdp.cache_ttl` | a duration from 0s to 1h | no | V | always | never | absent (volume), `"30s"` (postgres) | The longest life of a kept answer (3.17). |
| `access.pdp.max_connections` | an integer from 1 to 32 | no | V | always | never | absent (volume), `4` (postgres) | The most requests to the PDP at one time (3.5). |
| `access.pdp.cache_entries` | an integer from 1 to 1000000 | no | V | never (the key is optional) | `access.mode = "open"` | `16384` | The most kept answers (3.17). The default is 16384. |

## Block `runner`

The runs (part 4). The keys of the runner node apply when `runner.execute = true`.

| Key | Type and range | Secret | Forms | Necessary when | Forbidden when | Reference value | Description |
|---|---|---|---|---|---|---|---|
| `runner.enabled` | a boolean | no | V | always | never | `true` | The value `true` serves the runs (3.3, 4.1). The value `false` serves no run and gives no run action to the PDP. |
| `runner.execute` | a boolean | no | V | `runner.enabled = true` | `runner.enabled = false` | `true` | The value `true` makes this instance able to be the runner node (4.1, 4.7). |
| `runner.allow_apply_in_open_mode` | a boolean | no | V | `access.mode = "open"` and `runner.enabled = true` | `access.mode = "authzen"`, or `runner.enabled = false` | `false` (volume), absent (postgres) | The value `true` lets an Apply, and a Check that holds hosts, run in the mode `open` (3.22). The mode `authzen` forbids the key (C13). |
| `runner.max_hosts` | an integer from 1 to 1000 | no | V | `runner.enabled = true` | `runner.enabled = false` | `100` | The most hosts of one run (4.4). It is also the `max` of the ceiling `max_hosts` (3.11). |
| `runner.max_parallel` | an integer from 1 to 64 | no | V | never (the key is optional) | `runner.enabled = false` | `1` | The most live runs at one time (4.6). The default is 1. |
| `runner.runs_keep` | an integer from 10 to 1000000 | no | V | never (the key is optional) | `runner.enabled = false`, or `runner.execute = false` | `1000` | The most final runs that the store keeps (2.22). The default is 1000. |
| `runner.work_dir` | an absolute path of 1 to 4096 bytes | no | V | `runner.enabled = true` | `runner.enabled = false` | `"/var/lib/pupitre/runner"` | The folder of the runs (4.11). |
| `runner.secrets_dir` | an absolute path of 1 to 25 bytes | no | V | `runner.enabled = true` and `runner.execute = true` | `runner.enabled = false`, or `runner.execute = false` | `"/run/pupitre"` | The base of the private folders of the runs (4.18). It has 1 to 25 bytes. It MUST be on `tmpfs` or `ramfs` and outside `/dev/shm`. |
| `runner.ansible_playbook` | an absolute path of 1 to 4096 bytes | no | V | `runner.enabled = true` and `runner.execute = true` | `runner.enabled = false`, or `runner.execute = false` | `"/usr/bin/ansible-playbook"` | The one program that the runner starts (4.21). It MUST be ansible-core 2.19 or later (7.8). |
| `runner.ansible_python` | an absolute path of 1 to 4096 bytes | no | V | `runner.enabled = true` | `runner.enabled = false` | `"/usr/bin/python3"` | The Python interpreter of ansible-core (6.15, 10.3). It MUST be the path that `ansible-playbook --version` gives as `python version`. |
| `runner.path` | a text of 1 to 4096 bytes with no space and no control character | no | V | `runner.enabled = true` | `runner.enabled = false` | `"/usr/local/bin:/usr/bin:/bin"` | The value of `PATH` for the child (4.19). |
| `runner.known_hosts_file` | an absolute path of 1 to 4096 bytes | no | V | `runner.enabled = true` and `runner.execute = true` | `runner.enabled = false`, or `runner.execute = false` | `"/etc/pupitre/known_hosts"` | The pinned host keys: one line for each host name, and no other line (4.22). |
| `runner.ssh_kex_policy` | "prefer" or "require" | no | V | `runner.enabled = true` and `runner.execute = true` | `runner.enabled = false`, or `runner.execute = false` | `"prefer"` | The key exchange methods of the broker (4.22). The value `require` offers only `mlkem768x25519-sha256`. The value `prefer` offers it first. Each runner node MUST have the same value. |
| `runner.run_timeout` | a duration from 1m to 48h | no | V | `runner.enabled = true` | `runner.enabled = false` | `"2h"` | The longest run (4.30). |
| `runner.forks` | an integer from 1 to 100 | no | V | never (the key is optional) | `runner.enabled = false` | `5` | The largest value of `forks` of a run (4.12). The default is 5. |
| `runner.cancel_grace` | a duration from 1s to 10m | no | V | never (the key is optional) | `runner.enabled = false`, or `runner.execute = false` | `"30s"` | The time between `SIGTERM` and `SIGKILL` (4.29). The default is `30s`. |
| `runner.lease_ttl` | a duration from 5s to 10m | no | V | never (the key is optional) | `runner.enabled = false`, or `runner.execute = false` | `"30s"` | The time to live of the runner lease (2.21, 4.7). It exists only in the profile `postgres`. The default is `30s`. |
| `runner.input_ttl` | a duration from 10s to 1h | no | V | never (the key is optional) | `runner.enabled = false` | `"2m"` | The longest time that sealed inputs wait for the runner (2.25, 4.9). It exists only in the profile `postgres`. The default is `2m`. |
| `runner.max_log_bytes` | a size in bytes from 65536 to 1073741824 | no | V | never (the key is optional) | `runner.enabled = false`, or `runner.execute = false` | `16777216` | The most stored output bytes of one run (4.27). The default is 16777216. |
| `runner.max_events` | an integer from 100 to 10000000 | no | V | never (the key is optional) | `runner.enabled = false`, or `runner.execute = false` | `100000` | The most stored events of one run (4.27). The default is 100000. |
| `runner.max_event_bytes` | a size in bytes from 1024 to 1048576 | no | V | never (the key is optional) | `runner.enabled = false`, or `runner.execute = false` | `65536` | The longest event line (4.25). A `stats` line has its own bound (4.27). The default is 65536. |
| `runner.sandbox` | "landlock" or "none" | no | V | `runner.enabled = true` | `runner.enabled = false` | `"landlock"` | The sandbox of the processes of a run (4.20). The value `none` gives the warning `runner.sandbox_none` (6.17). |
| `runner.sandbox_read_paths` | a list of 0 to 16 texts, each of 1 to 4096 bytes with no control character | no | V | never (the key is optional) | `runner.enabled = false` | `[]` | More absolute paths that the child can read and execute (4.20), for example the folder of a Python environment of Ansible. The list has 0 to 16 paths, each one time. The default is `[]`. |
| `runner.cgroup` | "delegated" or "none" | no | V | `runner.enabled = true` | `runner.enabled = false` | `"none"` (volume), `"delegated"` (postgres) | The run identity and the end of the processes of a run (4.21). |
| `runner.run_max_pids` | an integer from 16 to 65536 | no | V | never (the key is optional) | `runner.enabled = false` | `1024` | The value of `pids.max` of each run with `runner.cgroup = "delegated"` (4.21). The default is 1024. |
| `runner.run_max_memory` | a size in bytes from 268435456 to 68719476736 | no | V | never (the key is optional) | `runner.enabled = false` | `4294967296` | The value of `memory.max` of each run with `runner.cgroup = "delegated"` (4.21). The default is 4294967296. |
| `runner.ssh_ports` | a list of 1 to 16 integers, each from 1 to 65535 | no | V | never (the key is optional) | `runner.enabled = false` | `[22]` | The SSH ports of the hosts. The port of each SSH host of a run MUST be in the list (4.4, 4.22). The default is `[22]`. |
| `runner.ssh_connect_timeout` | a duration from 1s to 5m | no | V | never (the key is optional) | `runner.enabled = false`, or `runner.execute = false` | `"10s"` | The longest time for the TCP connection, the key exchange, the service request and the answer of the host to the authentication. The default is `10s`. |
| `runner.ssh_sign_timeout` | a duration from 5s to 110s | no | V | never (the key is optional) | `runner.enabled = false` | `"60s"` | The longest wait for one signature (4.23). The default is `60s`. |
| `runner.signer_lost_grace` | a duration from 1m to 1h | no | V | never (the key is optional) | `runner.enabled = false` | `"10m"` | The time that a run waits while the relay is detached, before it stops (4.24, 4.29). The default is `10m`. |
| `runner.collections_paths` | a list of 0 to 8 texts, each of 1 to 4096 bytes with no control character | no | V | `runner.enabled = true` | `runner.enabled = false` | `[]` | The absolute paths of the collections of Ansible (4.12). The list has 0 to 8 paths, each one time. An empty list gives the collections of ansible-core only. |
| `runner.key_types` | a list of 1 to 4 texts, each of 1 to 16 bytes with no control character | no | V | `runner.enabled = true` | `runner.enabled = false` | `["ed25519", "ecdsa-p256"]` (volume), `["ed25519", "ecdsa-p256", "rsa"]` (postgres) | The key types that Pupitre accepts (4.4, 11.2): 1 to 4 of `ed25519`, `ecdsa-p256`, `ecdsa-p384` and `rsa`, each one time. |
| `runner.key_rsa_min_bits` | an integer from 2048 to 4096 | no | V | `runner.key_types` holds `rsa` | `runner.key_types` has no `rsa` | absent (volume), `3072` (postgres) | The smallest RSA key (4.4, 11.2). It is necessary when `runner.key_types` holds `rsa`, and forbidden else (C12). |
| `runner.key_require_passphrase` | a boolean | no | V | `runner.enabled = true` | `runner.enabled = false` | `true` | The value `true` makes the page refuse an OpenSSH key with the cipher `none` (11.2). The page checks it, not the server (7.13). |
| `runner.key_min_kdf_rounds` | an integer from 16 to 1024 | no | V | `runner.enabled = true` | `runner.enabled = false` | `100` | The fewest `bcrypt` rounds of an OpenSSH key file with a cipher (11.2). The page checks it, not the server (7.13). It does not apply to a stored blob (11.5). |
| `runner.server_key_store` | a boolean | no | V | `runner.enabled = true` | `runner.enabled = false` | `false` (volume), `true` (postgres) | The value `true` lets the server keep stored keys in the place `server (encrypted)` (5.25, 11.6). The value `false` keeps no key on the server. |
| `runner.browser_key_store` | a boolean | no | V | `runner.enabled = true` | `runner.enabled = false` | `true` | The value `true` lets the page keep stored keys in the place `this browser` (11.6). The value `false` makes the page delete each such blob when it loads. |
| `runner.stored_key_max_age` | a duration from 1h to 8760h | no | V | `runner.server_key_store` or `runner.browser_key_store` is `true` | `runner.server_key_store` and `runner.browser_key_store` are `false` | `"720h"` | The longest time that Pupitre accepts a stored key (5.25, 11.5). It is necessary when `runner.server_key_store` or `runner.browser_key_store` is `true`, and forbidden when both are `false` (C16). |

## Block `runner.plan`

The limits of the helper of the plan (10.23).

| Key | Type and range | Secret | Forms | Necessary when | Forbidden when | Reference value | Description |
|---|---|---|---|---|---|---|---|
| `runner.plan.timeout` | a duration from 1s to 10m | no | V | never (the key is optional) | `runner.enabled = false` | `"60s"` | The time of one plan: the helper, then its resolution (10.23). The default is `60s`. |
| `runner.plan.max_memory` | a size in bytes from 67108864 to 17179869184 | no | V | never (the key is optional) | `runner.enabled = false` | `1073741824` | The memory of one helper, as `RLIMIT_AS` (10.23). The default is 1073741824. |
| `runner.plan.max_bytes` | a size in bytes from 65536 to 268435456 | no | V | never (the key is optional) | `runner.enabled = false` | `8388608` | The canonical bytes of one outline and of one plan, and of each file of the helper (10.23). The default is 8388608. |
| `runner.plan.max_files` | an integer from 1 to 100000 | no | V | never (the key is optional) | `runner.enabled = false` | `2000` | The files that one outline lists (10.23). The default is 2000. |
| `runner.plan.max_steps` | an integer from 1 to 100000 | no | V | never (the key is optional) | `runner.enabled = false` | `5000` | The steps of one outline (10.23). The default is 5000. |
| `runner.plan.max_uses_per_step` | an integer from 1 to 10000 | no | V | never (the key is optional) | `runner.enabled = false` | `256` | The uses of one step (10.6, 10.23). The default is 256. |

## Block `playbooks`

The closed lists of the modules and the lookups that a task can use (9.6).

| Key | Type and range | Secret | Forms | Necessary when | Forbidden when | Reference value | Description |
|---|---|---|---|---|---|---|---|
| `playbooks.modules` | a list of 1 to 256 texts, each of 1 to 255 bytes with no control character | no | V | always | never | `["ansible.builtin.template", "ansible.builtin.systemd_service"]` | The modules that a task can use (9.6). Each item has the form `<namespace>.<collection>.<module>`. The list has 1 to 256 items, each one time. |
| `playbooks.lookups` | a list of 0 to 64 texts, each of 1 to 255 bytes with no control character | no | V | always | never | `[]` | The lookups that a task can use (9.6). Each item is a short name or the full form. An empty list refuses each lookup. |

## Block `limits`

The limits of the folder and of the Run variables (7.10, 2.30, 4.4). The block and each key are optional.

| Key | Type and range | Secret | Forms | Necessary when | Forbidden when | Reference value | Description |
|---|---|---|---|---|---|---|---|
| `limits.max_volume_files` | an integer from 1 to 100000 | no | V | never (the key is optional) | never | `20000` | The most files of the volume (2.30). The default is 20000. |
| `limits.max_volume_bytes` | a size in bytes from 1048576 to 17179869184 | no | V | never (the key is optional) | never | `268435456` | The most bytes of the files of the volume (2.30). The default is 268435456. |
| `limits.max_file_bytes` | a size in bytes from 1024 to 4194304 | no | V | never (the key is optional) | never | `262144` | The most bytes of one file (2.30). The default is 262144. |
| `limits.max_file_depth` | an integer from 1 to 16 | no | V | never (the key is optional) | never | `12` | The most segments of the path of a file (2.30). The default is 12. |
| `limits.max_inventories` | an integer from 1 to 1024 | no | V | never (the key is optional) | never | `64` | The most inventories of the volume (2.30). The default is 64. |
| `limits.max_hosts_per_inventory` | an integer from 1 to 10000 | no | V | never (the key is optional) | never | `1000` | The most hosts of one inventory (2.30). The default is 1000. |
| `limits.max_playbooks` | an integer from 1 to 4096 | no | V | never (the key is optional) | never | `256` | The most playbooks of the volume (2.30). The default is 256. |
| `limits.max_yaml_depth` | an integer from 1 to 64 | no | V | never (the key is optional) | never | `32` | The most levels of the nodes of one YAML file (2.5). The default is 32. |
| `limits.max_role_depth` | an integer from 1 to 32 | no | V | never (the key is optional) | never | `8` | The most levels of the chain of roles of a pair (9.15). The default is 8. |
| `limits.max_run_vars` | an integer from 1 to 1000 | no | V | never (the key is optional) | never | `200` | The most Run variables in one run request (4.4). The default is 200. |
| `limits.max_run_value_bytes` | a size in bytes from 64 to 65536 | no | V | never (the key is optional) | never | `4096` | The most bytes of one typed value (4.4). The default is 4096. |
| `limits.max_run_vars_bytes` | a size in bytes from 1024 to 1048576 | no | V | never (the key is optional) | never | `65536` | The most bytes of the variables JSON of a run (4.4). The default is 65536. |
| `limits.max_stored_keys` | an integer from 1 to 1024 | no | V | never (the key is optional) | `runner.server_key_store` is not `true` in the file | `64` | The most stored keys on the server (2.24, 5.25). It is forbidden unless `runner.server_key_store` is `true` (C15). The default is 64. |
| `limits.max_signatures_per_host` | an integer from 1 to 64 | no | V | never (the key is optional) | never | `16` | The most signatures of one host in one run (4.23). The default is 16. |

