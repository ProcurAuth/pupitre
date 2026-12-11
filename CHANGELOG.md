# Changelog

This file follows the layout of [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and uses ASD-STE100 Simplified Technical English. The versions follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html). Before 1.0, a minor version or a patch version can change a key, a route or a format. The changelog gives each such change on a line that starts with `BREAKING:`.

Each version has a section `## <version> - <YYYY-MM-DD>`. The newest version is first. The release workflow reads the section of the version as the notes of the release. The section `## Unreleased` holds the changes that no version has yet, when it exists. A version that waits for its release can have the heading `## <version> - Unreleased`. The release replaces the word `Unreleased` with the date.

## 0.1.3 - 2026-12-11

Version 0.1.3 removes the key `server.base_path`. Pupitre serves each route from the root `/`, and a proxy can publish it under a path prefix that the proxy removes. Before, a proxy that removed the prefix gave a page that asked `/static/...` and got `404`. The store does not change, so a store of 0.1.2 still works. Each 0.1.2 file has this key, so each 0.1.2 file does not start, and the proxy needs a change in the same step.

### Breaking changes

Each line starts with `BREAKING:`. A step for the operator ends each line.

- `BREAKING:` the key `server.base_path` is removed. Each 0.1.2 file has this key, and a file that has the key stops the start with `server.base_path: unknown attribute`. Remove the key from the file.
  - Make the proxy remove the prefix. For `base_path = "/console/"`, a proxy that kept `/console/` in the path must now remove it.
  - Change the proxy and the binary in the same step. The binary of 0.1.2 needs the prefix in the path. The binary of 0.1.3 needs the path with no prefix.
  - [Operations](docs/OPERATIONS.md#path-prefixes) gives an example for nginx and one for Traefik (5.2, 6.35).
- `BREAKING:` the header `Location` of the answer `201` of `POST /api/runs` is a relative reference: `runs/<id>`. Before, it was an absolute path that began with the base path. A script that reads `Location` as an absolute path fails. The request `POST https://pupitre.example.test/pupitre/api/runs` gives `https://pupitre.example.test/pupitre/api/runs/<id>` (RFC 9110 section 10.2.2, 5.21). Resolve `Location` against the URL of the request.

### Changed

- The `<base href>` of the shell of the page comes from the path of the request: `./` for the path `/` (the server gives the shell only for `/`). The page makes each URL relative to the document, so it works at the root and under a path prefix (5.28, 12.1).
- The action document and the options route stay at `/.well-known/procurauth/` of the root, with no prefix. When a proxy publishes Pupitre under a prefix, the edge maps this path of the origin to the same path of Pupitre (5.26).
- The path `/` gives the shell. A path that is not a route, for example `/pupitre/static/<build>/js/main.js`, gives `404 not_found`. Pupitre has no knowledge of a prefix.
- The rule that the page needs an origin of its own stays (7.2 rule 15). A path prefix does not make a separate origin.

### Added

- The section "Path prefixes" in the operations guide, with the proxy examples and the check of the result.
- The steps to go from 0.1.2 to 0.1.3 in the section "Upgrade" of the operations guide.
- The section "Run in a container" in the operations guide. It gives the settings that were checked with a runner node in a Kubernetes pod.
  - The image `FROM scratch` needs the files of the locale `C.utf8`.
  - With these items, the runner node passes the start checks of 6.15.
  - `runner.work_dir` and `runner.secrets_dir` name sub-folders that Pupitre makes.
  - `runner.cgroup` is `none`.
- The part 6.15 and the table "Find a problem" now tell the start check of the user of `runner.work_dir` and `runner.secrets_dir`. The behaviour of the check does not change.

### Rewrite a 0.1.2 file

Section 6.35 of the specification gives the table.

| In a 0.1.2 file | In a 0.1.3 file |
|---|---|
| `base_path = "/"` in the block `server` | Remove the line. |
| `base_path = "/console/"` in the block `server` | Remove the line. Make the proxy remove the prefix `/console/`. |

## 0.1.2 - 2026-12-11

Version 0.1.2 adds a read-only store and a seed for the profile `postgres`. It makes the keys of the block `storage` strict: none has a default. The base schema of the store stays 3, so a store of 0.1.1 still works. The configuration file of 0.1.1 does not start.

### Breaking changes

Each line starts with `BREAKING:`. A step for the operator ends most lines. The table in "Rewrite a 0.1.1 file" at the end of this section gives each old line and its new line.

- `BREAKING:` the key `storage.read_only` is necessary in both profiles. It has no default. Add `read_only = false` to the block `storage` to keep the behaviour of 0.1.1 (2.32, 6.10).
- `BREAKING:` no key of the block `storage` has a default. Each of these keys is now necessary: `storage.volume.rescan_interval` (profile `volume`), `storage.volume.history_keep` (with `read_only = false`), `storage.sqlite.max_bytes`, `storage.postgres.max_connections`, `storage.postgres.connect_timeout`, `storage.postgres.statement_timeout` and `storage.postgres.poll_interval`. Write the value of 0.1.1 to keep the behaviour. The keys of the block `limits` keep their defaults.
- `BREAKING:` with `read_only = false`, a volume folder that Pupitre cannot write now stops the start. Version 0.1.1 started on such a folder and gave `503 store_unavailable` to each write. For a read-only mount, set `read_only = true` and remove `history_keep`. Or make the folder writable for the user of `serve` (2.16).
- `BREAKING:` `storage.postgres.sslmode` is now `storage.postgres.tls_mode`. The values `verify-full` and `disable` stay. The old name is an unknown key.
- `BREAKING:` the block `storage.postgres.tls` is removed. Its keys are now `storage.postgres.ca_file` and `storage.postgres.server_name`, in the block `storage.postgres`. `ca_file` is necessary with `verify-full`. `server_name` is optional with a host name, and necessary with an IP address. Both keys are forbidden with `disable`.
- `BREAKING:` the configuration file and each file that a key names must be outside the data folder. The data folder is `storage.volume.path` in the profile `volume`, and `storage.postgres.seed_path` in the profile `postgres`. These files are the configuration file, each `_file` path, `runner.known_hosts_file`, `runner.ansible_playbook`, `runner.ansible_python` and each `ca_file`. A file inside the data folder stops the start. Move the file out of the data folder (6.16, C6).

### Added

- `storage.read_only`. With `true`, the routes that write a file give `403 read_only_store`. The runs, the keys and the run state stay writable, and a Check and an Apply work (2.32, 5.4).
- With `storage.read_only = true`, the action document has no `file.write`. The check C9 counts the published actions (3.3, 3.12, 3.15).
- The session answer has the member `read_only`. The page shows the tag `read-only`, and it hides the button `New` and each switch `Edit` (5.8, 12.3).
- The volume open: with `read_only = false`, a write probe stops the start on a folder that Pupitre cannot write (see the break above). With `true`, there is no probe and no clean-up, and `.history/` is never made (2.16).
- A read-only store that holds no file stops the start (2.32).
- The command `pupitre check-files --config <file>`. It reads the volume folder or the seed folder, prints each fault, and exits with 1 on a fault (6.33).
- The seed of the profile `postgres`. With the key `storage.postgres.seed_path`, `serve` reads a folder at each start and creates each file that the store never held. The version has the kind `create` (2.29). The folder normally comes from a container image.
- The seed reads and checks the folder before it opens a store, so a bad folder stops the start with no database access. It stops on an absent folder, a folder with no file, a failed check of `import-volume`, a refused file and a limit. The message names the key and the path.
- The seed never changes, moves or deletes a file that the store holds. It is safe with several instances and after a crash.
- The log event `store.seed.done` with the members `path`, `files`, `created`, `unchanged`, `kept`, `deleted`, `kept_paths` and `duration_ms` (6.30).
- The contradictions C17 to C20 (6.16). The check C6 also covers `storage.postgres.seed_path`.
- The sections "Seed a PostgreSQL store from the image" and "Run a read-only store" in the operations guide. The seed folder is not synchronised with Git.

### Changed

- `import-volume` refuses `storage.read_only = true` with exit code 1. `export-volume` accepts it (6.27).
- `import-volume` stops when the walk meets more than `limits.max_volume_files` times `limits.max_file_depth` entries, as the seed does (2.29, 6.27).
- A path in a message of `import-volume` is a JSON string with the path escapes of 6.22. An error of C6 about the configuration file has the key `config file` (6.16).

### Security

- The seed folder is trusted input of the operator. The seed reads it with the reader and the checks of `import-volume`, and it runs no file. A person who can change the image or the folder can put any file that passes the checks in a new store. A store that holds the path ignores the file (7.3).
- With `storage.read_only = true`, Pupitre writes no file, so the files change only at their source (7.15).

### Rewrite a 0.1.1 file

| In a 0.1.1 file | In a 0.1.2 file |
|---|---|
| (no line) | `read_only = false` in the block `storage` |
| `history_keep` absent (default `100`) | `history_keep = 100` in the block `volume`. Give none with `read_only = true`. |
| `rescan_interval` absent (default `5s`) | `rescan_interval = "5s"` in the block `volume`, in the profile `volume` |
| `max_bytes` absent (default `4294967296`) | `max_bytes = 4294967296` in the block `sqlite` |
| `max_connections` absent (default `8`) | `max_connections = 8` in the block `postgres` |
| `connect_timeout` absent (default `5s`) | `connect_timeout = "5s"` |
| `statement_timeout` absent (default `10s`) | `statement_timeout = "10s"` |
| `poll_interval` absent (default `5s`) | `poll_interval = "5s"` |
| `sslmode = "verify-full"` | `tls_mode = "verify-full"` |
| `sslmode = "disable"` | `tls_mode = "disable"` |
| `tls { ca_file = "..." }` | `ca_file = "..."` in the block `postgres` |
| `tls { server_name = "..." }` | `server_name = "..."` in the block `postgres`. It is optional when `host` is a DNS name. |

## 0.1.1 - 2026-12-10

Version 0.1.1 is a new product with the same name. Pupitre now serves one Ansible folder as it is. A person edits the values in the page and starts a Check or an Apply from the same page. The page signs each SSH login. The server never holds a private SSH key in clear text.

### Breaking changes

Each line starts with `BREAKING:`. The lines are in the order of their impact on an upgrade from 0.1.0. A step for the operator ends most lines.

- `BREAKING:` 0.1.1 does not read the store of 0.1.0. It stops at start on a store of an earlier schema, with a message that names the store. The store schema is now the version 3. There is no migration and no import tool. Make a new SQLite file or an empty database. Keep your Ansible folder: it is a normal Ansible folder.
- `BREAKING:` a PostgreSQL database that holds a table and has no schema `pupitre` stops the start, and the message names the table. This includes a database of 0.1.0. Use an empty database for the profile `postgres` (2.28).
- `BREAKING:` the old features are removed. Examples are the environments, the units, the closed schemas, the layers of values, the secrets of the store, the named commands and the snapshots. The rule that an Apply needs a Check that passed is also gone. So are the commands `migrate`, `import`, `export` and `copy-store`, and the backends `files` and `postgres`. A configuration file of 0.1.0 stops the start. Write a new file with `pupitre print-reference --format hcl --profile volume`.
- `BREAKING:` the configuration file has a new schema. The blocks are `server`, `log`, `telemetry`, `storage`, `access`, `runner`, `playbooks` and `limits`. The profile follows from the block `storage.sqlite` or `storage.postgres`. An unknown key stops the start. Read the reference in `docs/configuration-reference.md`.
- `BREAKING:` the server never holds a private SSH key in clear text. The key `runner.ssh_key_file` is removed. The page signs each SSH login with a key that the person gives. Keep the page open until the run ends, or the run stops after `runner.signer_lost_grace`.
- `BREAKING:` the member of the events that names a step of the plan is `step` only. The callback plugin never writes `plan_step`. The value is the key of the step, as 64 lower-case hexadecimal characters. A reader of the events must read `step`.
- `BREAKING:` `runner.ssh_kex_policy` is a new key with no default. Set it to `prefer` or `require`.
  - With `prefer`, the broker offers the post-quantum key exchange `mlkem768x25519-sha256` first, then the classical methods.
  - With `require`, the broker offers only the post-quantum method.
  - OpenSSH has the method from version 9.9. A host with an older OpenSSH stays classical with `prefer`. The same host fails with `require`, with the reason `kex`.
  - The stock `sshd` of Debian 12 and of Ubuntu 24.04 is such a host.
  - The user authentication and the host keys stay classical.
- `BREAKING:` the broker needs the strict key exchange of OpenSSH on each host. A host that does not send `kex-strict-s-v00@openssh.com` fails with the reason `connect`. OpenSSH 9.6 has it.
- `BREAKING:` the host keys in `runner.known_hosts_file` are keyed by the inventory host name, not by `<environment>.<host>`. Rewrite the file with one line for each host name.
- `BREAKING:` the pages and the routes of the old model are removed. The page has four tabs: Run, Details, History and Hosts. The API has new routes. A script of 0.1.0 must change.
- `BREAKING:` the actions of the mode `authzen` are `file.read`, `file.write`, `run.check`, `run.apply`, `key.read` and `key.write`. The resource tree is service, volume, inventory and playbook. Update the rules of the PDP.
- `BREAKING:` the mode `open` refuses an Apply, and a Check that holds hosts, with `403 apply_disabled`, unless `runner.allow_apply_in_open_mode` is `true`. The key is necessary in the mode `open` and forbidden in the mode `authzen`.
- `BREAKING:` the runner node needs ansible-core 2.19 or 2.20 with the sandbox `landlock`. It stops at start with ansible-core 2.21 or later. The sandbox needs Linux 6.12 or later with Landlock of ABI 6.
- `BREAKING:` `runner.secrets_dir` has at most 25 bytes, and it must be on `tmpfs` outside `/dev/shm`.
- `BREAKING:` the file `ansible.cfg` of the folder is a closed list of permitted options. A row of an option that is neither forced nor permitted gives the rule A17 and a refused file (4.12, 9.3). Remove the row, or use the keyword or the variable that 4.12 names.
- `BREAKING:` `runner.max_hosts` has the range 1 to 1,000. Lower a larger value to 1,000 or less.
- `BREAKING:` the inventory reader refuses a host name or a group name that ends in `.yml`, `.yaml` or `.json` (2.1). Rename the host or the group in the inventory.
- `BREAKING:` a vault file is a file that starts with `$ANSIBLE_VAULT` and holds only ASCII bytes. A file that starts with `$ANSIBLE_VAULT` and holds another byte gives the rule F5 (2.6). Encrypt the file again with `ansible-vault`.
- `BREAKING:` the page of Pupitre needs an origin of its own (7.2 rule 15). No other application and no other instance serves on the same scheme, host and port. `server.base_path` does not make a separate origin. Serve Pupitre on its own host name or its own port.

### Added

- One Ansible folder as it is. Pupitre reads inventories, `group_vars`, `host_vars`, playbooks, roles, templates and `ansible.cfg`, and it adds no format of its own.
- Two storage profiles. The profile `volume` serves a folder on disk with one instance and a SQLite file. The profile `postgres` keeps the files and the run state in PostgreSQL and serves two instances or more.
- The runner lease with a `generation` in the profile `postgres`. Each write of the state of a run carries the `generation`, so a paused node cannot write after a takeover.
- The page with the tabs Run, Details, History and Hosts, and one selector for the volume, the inventory and the playbook. A value goes to its file when the user leaves the field. There is no Save button. Each write makes a version of the file.
- The edit of one value in place. It keeps the comments and the format of the file. An etag on each file stops a second write over a changed file.
- Check and Apply as two buttons with no order. A Check runs `ansible-playbook --check --diff`. The page shows the exact command.
- The plan: the targeted hosts, the Run variables, the used files, the steps and the source of each value. The plan is information and never stops a run.
- The safe subset of Ansible. The analysis has the rules A1 to A17 and F1 to F6, the lists `playbooks.modules` and `playbooks.lookups` in the configuration, and the refused files. A refused file blocks only the pairs that use it. The Rules page lists the rules.
- The page signs each SSH user authentication. The key lives in a worker of the page. A key can be stored encrypted with Argon2id and AES-256-GCM, in the place `this browser` or `server (encrypted)`.
- The broker and the signer of each run. The child reaches a host only through a socket of the broker. The broker checks pinned host keys by the inventory host name.
- The vault password: the page asks for it at each run and seals it with X25519 to the runner node. The server never stores it in clear.
- The post-quantum key exchange `mlkem768x25519-sha256` with the key `runner.ssh_kex_policy`. The record of a run keeps the method of each host, and the History tab shows it.
- The sandbox: Landlock of ABI 6, a seccomp filter, `no_new_privs` and no core file. The cgroup `delegated` or `none`.
- The run copy, the manifest and the run hash, and the effective `ansible.cfg` with forced options. A scrubber hides secrets in the output. A run survives a restart of Pupitre when its child survives.
- Host locks and the cap `runner.max_parallel`, with `409 host_busy` and `409 runner_busy`.
- The commands `import-volume` and `export-volume` for the profile `postgres`. Each one is one transaction.
- The access modes `open` and `authzen`, with the ceiling `max_hosts`.
- The ops listener with `/livez`, `/readyz` and `/metrics`. The JSON log with its events, the Prometheus metrics and the OTLP spans.
- The guides for the new model, and the examples `examples/volume` and `examples/postgres`.
- The member `permitted` of each option in the answer of the options route (5.13, 10.17). It is `true` when the folder `ansible.cfg` can set the option.

### Changed

- The configuration is one HCL file with a closed schema and the nine rules. The reference comes from the table of keys in the code.
- The commands are `serve`, `check-config`, `print-config`, `print-reference`, `import-volume`, `export-volume` and `version`. The commands `sandbox-exec`, `ssh-signer` and `ssh-broker` are for the runner.
- The History tab keeps each run with its variables, its options and its output. A run is the run of one playbook.
- The specification has twelve parts for the new model.
- The release binary is a static glibc binary (gnu target with `crt-static`, no dynamic loader). It was a musl binary in 0.1.0. The host needs no glibc. Each name lookup of Pupitre reads `/etc/nsswitch.conf`. Name only the sources `files` and `dns` there, because another source loads a module and the libc of the host.
- The Run tab sends the key path of the pair when it writes a Run variable (5.10). So the write goes to the right place in a playbook. Apply follows `runner.allow_apply` of the session: the button is off when the value is `false` (12.5).
- `POST /api/runs` makes the plan of the pair before it starts the run. It refuses the request with `422 plan_failed` when the plan fails (3.13).
- The start checks `access.options_max_questions` with both numbers of 3.15. The start stops when the value is below the larger one (C9).
- `runner.allow_apply_in_open_mode` is necessary in the mode `open` only with `runner.enabled = true`. It is forbidden with `runner.enabled = false` (3.22).
- The event plugin writes the member `kind` first. A refused line that holds the bytes `"kind":"task_start"` at any place stops the run (4.25). A line `stats` has its own bound: `runner.max_hosts` x 512 + 65,536 bytes (4.27).
- The metric `pupitre_signatures_total` counts each reply of the signer (6.31).
- The effective `ansible.cfg` forces `remote_tmp = $HOME/.ansible/tmp`, `facts_modules = smart` and `[inventory] unparsed_is_failed = True` (4.12).
- The effective `ansible.cfg` has one reader for each hosts file name. The options `yaml_valid_extensions`, `force_valid_group_names`, `precedence` and `[ssh_connection] host_key_checking` have no row, so ansible-core reads the files as Pupitre does (4.12).
- The rules A2, A5, A8 and A9 refuse more forms that ansible-core can read in another way than Pupitre (9.3, 9.4).

### Removed

- The environments, the units, the schemas, the layers of values, the secrets of the store and the named commands.
- The snapshots and the rule that an Apply needs a Check that passed.
- The playbook builder, the raw editor of playbooks and the publication of playbooks.
- The backends `files` and `postgres` of 0.1.0, and the commands `migrate`, `import`, `export` and `copy-store`.
- The key `runner.ssh_key_file` and each plain SSH key on the server.
- The example `examples/local`.

### Security

- The start of the profile `postgres` checks the rights in the schema `pupitre`. It stops when another account has a right on a table. It stops when the schema holds a trigger, a policy, a rule or an object of another owner. A superuser and an account with `CREATEROLE` count as administrators (2.28, 7.13).
- `import-volume` and `export-volume` check the owner and the write mode of each file and folder of the folder. The export checks its target folder too (2.29).
- A line `hosts` of `/etc/nsswitch.conf` can hold a word other than `files` and `dns`. Then the start stops when `access.pdp.url`, `telemetry.otlp_endpoint` or `storage.postgres.host` names a host by a name. `import-volume` and `export-volume` run this check for `storage.postgres.host`. Use an IP address, or fix the file (6.15, 4.20).
- With `runner.sandbox = "landlock"`, the start stops when the process has a supplementary group. It stops when its real, effective and saved groups differ from the group of its user (6.15). Start Pupitre with one group.
- The rule `F6` refuses a plugin folder of ansible-core in the playbooks folder, and a file `*.py` at any depth below it (9.11). The rule `A10` refuses the play keyword `validate_argspec` (9.3). The child of a run has `PYTHONSAFEPATH=1` (4.19). Remove such a folder, a file or a keyword from the Ansible folder.

### Known limits

- The page checks in a browser run by hand.
- Pupitre keeps no support for an earlier store. See the first line of the section 0.1.1.
- See `SECURITY.md` and `docs/SECURITY-MODEL.md` for the limits that touch security.

## 0.1.0 - 2026-11-24

First release.

### Added

- One static binary `pupitre` with a web page inside. It edits the configuration of services on many hosts, and it starts Ansible runs and named commands from the page.
- The tree service, environment, unit and host. A unit gets its values from four layers: the default of its schema, the environment, the unit and the host. The page shows the layer of each value.
- Closed schemas of the unit that the operator gives in the configuration file. Each key has a type, a range and a default. A value that breaks its schema is refused.
- Two stores. The backend `files` keeps documents in folders, and it fits a review in Git. The backend `postgres` serves two instances or more, with TLS and an account that cannot change a table. Both keep a history of each document, with etags and a conflict answer.
- Secrets. A secret value never leaves the store through the API. The page shows its fingerprint only. The backend `files` keeps secrets in a separate folder, and the backend `postgres` encrypts them with a key file.
- The runner. A run is a check or an apply of one playbook on a snapshot of the values. An apply needs a check that passed, with the same snapshot hash, not older than `runner.check_max_age`. One runner node holds a lease for each environment. A run survives a restart of Pupitre.
- Commands. The operator lists named commands and their playbooks in the configuration file. A person starts a command by hand, with typed parameters that have ranges. No command runs by itself, and the product has no schedule.
- Two access modes. The mode `open` has no login and relies on a proxy. The mode `authzen` asks a ProcurAuth PDP for each request and publishes the action document.
- The commands `serve`, `check-config`, `print-config`, `print-reference`, `migrate`, `import`, `export`, `copy-store` and `version`. `import` reads an Ansible inventory as JSON. `copy-store` moves all data from one backend to the other.
- A configuration with a closed schema, fail-fast errors, no coercion, and the forms `_env` and `_file` for secrets. The reference of the keys is generated from the table of keys.
- The specification in eight parts, the guides, the website, and the example in `examples/local`.
- Static `musl` release archives with a `SHA256SUMS` file. Two builds give the same bytes. No container image exists.

### Security

- The runner node needs ansible-core 2.19 or later. It runs `runner.ansible_playbook --version` at start and stops with an older version. Before 2.19, the tag `!unsafe` is lost when a playbook reads a value through `hostvars`.
- The variable files of a snapshot are YAML. Each object and array of the values of documents and parameters has the tag `!unsafe`, so Ansible never evaluates a template in them. The server and the runner also refuse `{{`, `{%` and `{#` in a text value, a list item and a text parameter.
- Each run sets `HostKeyAlias=<environment>.<host>` and `CheckHostIP=no`. A host that gets the address of another host fails the key check. Each line of `runner.known_hosts_file` names a host by `<environment>.<host>`.
- The main listener serves a request only when its header `Host` is in `server.allowed_hosts`, else the answer is `421 misdirected_request`. A loopback listener has a default list. Any other listener needs the key.
- A request runs in its own task, so a client that closes the connection does not cancel a write after the store committed it.
- The runner node refuses a playbook whose folder holds an entry `group_vars` or `host_vars`. A schema cannot name its variable with a name that Ansible reserves. A host id or a host label cannot be `all`, `ungrouped` or `localhost`.
- A label, a note, a subject and the message of a run refuse the Unicode format characters, for example the bidirectional controls.
- The render phase writes its files in the private folder of the run on `tmpfs`. The runner node sets `PR_SET_DUMPABLE` to 0, so a child cannot read the environment of Pupitre.
- The scrubber replaces copies of a secret that overlap with one `[secret]`. It also finds a secret with a quote or a backslash after two layers of escapes.
- The fingerprint of a secret is part of the associated data of its encryption in the backend `postgres`. The poll of the backend `postgres` uses a barrier, so it does not miss a commit that arrives late.
- When the record of a run refuses a write, the runner stops the child and removes the private folder before the environment is free.

### Known limits

- The hosted CI runs the format, lint, unit tests and documents checks. The tests of the stores, the series U of the ProcurAuth conformance suite and the acceptance tests run by hand.
- The page checks in a browser run by hand, in Chrome only.
- `Store::update_run` compares the status only, so a cancel that arrives between two writes of the runner can be lost.
- See `SECURITY.md` for the limits that touch security.
