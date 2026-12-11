# Pupitre specification, part 7: security and limits

This part uses ASD-STE100 Simplified Technical English. Part 1 gives the rules of the document.

## 7. Security and limits

### 7.1 Assets

Pupitre can run playbooks as root on production hosts. A person with `file.write` decides which code runs. A person with `run.apply` decides when it runs (7.13). Treat Pupitre as the most sensitive part of the system.

| Asset | Where |
|---|---|
| The power to change the hosts | The run routes, the runner node, the action `run.apply`, and the action `file.write`, because the files of the volume are code |
| The code of the runs | The files of the volume and their versions (2.15) |
| The page keys | The memory of the page only. In a stored blob, the passphrase encrypts the key (11.5) |
| The vault password | The page. Sealed in transit (11.11). In the profile `postgres`, a row of `run_inputs`, sealed, for at most `runner.input_ttl` (2.25). The private folder of a run (4.18) |
| The seal key | The memory of the runner node (4.9) |
| The channel of a run | The page that started the run. The store keeps only its SHA-256 (4.24) |
| The key of the store | `storage.secret_key` (2.27). The MACs of the run records, the sign requests and the seal key come from it (2.21, 2.22, 2.25) |
| The credential of Pupitre at the PDP | `access.pdp.token` |
| The account of `serve` on PostgreSQL | `storage.postgres.password`. It owns the tables of the store (2.28). It can write files that run as code. It can also insert run rows. The MAC of 2.22 makes the runner refuse a forged run with `record_not_authentic`. It cannot forge a sign request or a seal key (2.21, 2.25) |
| The pinned host keys | `runner.known_hosts_file` |

### 7.2 Trust boundaries and deployment rules

The operator MUST follow these rules. A deployment that breaks one of them is outside the security model.

1. Only the edge or the proxy reaches the main listener. A network rule enforces it (P 9.4).
2. Nothing outside the operator network reaches the ops listener. The edge never routes to it.
3. In the mode `open`, a reverse proxy authenticates each person before the main listener. Pupitre then trusts each request. With `storage.read_only = false`, each person that the proxy lets in can write each file, so can change code (7.13).
4. The runner node is a dedicated machine or container. Only its operators have a shell on it.
5. The edge gives HTTPS to the page. The page needs a secure context for WebCrypto. On plain HTTP the page key is off (11.14). For secrecy against a future quantum computer, the edge SHOULD offer the hybrid TLS key exchange `X25519MLKEM768` (7.13 item 40).
6. The private folder of a run is on `tmpfs`, outside `/dev/shm` (4.18). The configuration file and the key of the store have the mode 0600 or 0400. They are outside each path that a phase of the sandbox reads, for example `/usr`. Each instance with `runner.enabled = true` checks it at start (6.15).
7. Keep the Ansible folder in a Git repository with a review. Pupitre keeps versions (2.15) but has no rule of review.
8. The database of the profile `postgres` serves only Pupitre. The account of `serve` makes and owns the store (2.28). No other account connects to the database, except an administrator of PostgreSQL.
9. Only persons who can have root on the hosts get `file.write` on the volume or on an inventory. A playbook is code. They also get the user of Pupitre on the runner node (7.13). In the mode `open`, only such persons reach the page.
10. The runner node runs Linux 6.12 or later with Landlock on, and `runner.sandbox = "landlock"` (4.20). A network rule of the runner node permits only SSH to the hosts and DNS to one resolver (7.13 item 14).
11. The user of Pupitre has no user manager of systemd and no login session. It is not in the group `docker`, and it has no login by `peer` to a local database. No operator forwards an SSH agent as this user. So no Unix socket of the user gives more than the sandbox (4.20, 7.13 item 25).
12. A key that a person uses in the page is a key that only the hosts of the selected inventories trust. Use one dedicated key for each scope. A defect of the broker and a private host key of the run can give signatures of the key for other machines. Then the key opens only the hosts that trust it (4.22, 7.13 item 15).
13. Each managed machine has its own private host key. Two machines can have one host key, for example from one disk image. Then a host of a run can send the connection of the broker to the other machine (4.22, 7.13 item 15).
14. In the profile `postgres`, all instances are equal. Each instance serves the page and the API. The edge can send any request to any instance (7.12). All instances of one store MUST have the same `storage.read_only`, as they have the same `storage.secret_key`. The start cannot check it, because the store holds no row for it. A command such as `import-volume` reads its own file and can have `false`.
15. The page of Pupitre has an origin of its own. No other application and no other instance of Pupitre serves on the same scheme, host and port. `server.base_path` does not make a separate origin. A script of the same origin acts as the person in the page.
16. The seed folder (2.29) is trusted input of the operator, as the folder of the profile `volume` is. Only the operator can change the image or the folder. Make the files owned by the user of `serve`, with no write bit for the group and the others.

### 7.3 Threats and controls

| Threat | Control | Limit |
|---|---|---|
| A person who reaches the page starts a deploy | The grants of `run.apply` (3.9). In the mode `open`, an Apply, and a Check that holds hosts (4.5), give `403 apply_disabled` unless `runner.allow_apply_in_open_mode = true` (3.22). | In the mode `open`, the proxy is the only guard. With `storage.read_only = false`, a file write stays open, so a visitor can change code (7.13). |
| A person who writes a file makes code run | The power belongs to `file.write` (7.1). The analysis refuses some forms (part 9). Each write makes a version (2.15). | Pupitre has no rule of four eyes. A person with `file.write` and `run.apply` runs her own code. Grant `file.write` only to persons who may have root on the hosts (7.2 rule 9). |
| A typed value makes a role run code | The page and the server refuse the markers `{{`, `{%` and `{#` in a typed value (4.4). The server sends the values as data in a private file (4.14). | The refusal is defence in depth, not a guarantee. A value can hide a marker, for example in base64, and a filter can decode it. A role that puts a value in a shell with no quotes stays unsafe. Review the roles. |
| A person who changes the seed folder or the image puts a file in a store | The seed reads the folder with the reader and the checks of `import-volume` (2.29). It stops the start on a refused file, a link, a link count above 1, a wrong owner, a write bit of the group or the others, and a folder above a limit. It runs no file. A seeded file passes the same reader and the same rules F and A at read time as each other file (parts 2 and 9). | A person who can change the image or the folder can put any file that passes these checks in a new store. A store that already holds the path ignores the file, because the seed never changes a file that the store holds. A seeded file is code when a person starts a run (7.2 rule 16). |
| A person who writes a file adds a dangerous module | The lists `playbooks.modules` and `playbooks.lookups` are in the configuration, not in the folder (6.13). The analysis refuses a module or lookup outside the lists (9.6). The runner stops a run with such a task (4.25). | A module on the lists can be used in a bad way. The task can start on a host before the stop (7.13 item 28). |
| A person who writes a file adds a connection variable | The analysis refuses the variables of 9.5. The forced options of 4.12 set the plugin paths, the SSH arguments and the key file. | Code can change the address of a host at run time. The broker finds the host key by the host name, so another machine fails the check (4.22). |
| A person who writes a file adds a plugin folder or a link | The analysis refuses the folders and the files of 9.11. The plugin paths name empty folders (4.12). The volume has no symbolic link (7.7). | The plugins of ansible-core and of the collections of the runner node stay (7.13 item 30). |
| A run reads files that change during the run | The run copy (4.10). The manifest and the hash show the files that the run read (4.17). | A role that reads a file of the runner node outside the run copy (7.13 item 3). |
| Two Applies change one host | The host locks (4.5). The check and the insert of the run are one transaction, also across instances. | A plain Check holds no host. A Check with a `check_mode: false` task holds like an Apply. |
| A person writes a forged run row in the store | The MAC of the run record (2.22). The runner refuses a record with no valid MAC with `record_not_authentic`. | The MAC does not tell the age of a state (7.13 item 33). |
| Code of a run attacks the runner node | The sandbox (4.20): no file of the store, of the configuration or of the other runs, no TCP right, no namespace and no new privilege. | The code sends data out with UDP. It can connect to a Unix socket with a path (7.13 items 14 and 25). |
| Code of a run copies the SSH key | The server holds no private key. The signer holds the public key only (4.23). The child gets no key, no agent and no signature. | None known. |
| A run reaches a host of another run | The child has no TCP right. The broker connects only to the hosts of the run, with their pinned host keys. The signer signs only for an exchange hash that a pinned host key signed. A socket of the broker refuses a process of another run (4.22, 4.23). | Two machines with one host key (7.2 rule 13). A defect of the broker with a private host key of the run (7.13 item 15). |
| A person records the SSH traffic of a run, and decrypts it later with a quantum computer | The broker offers the hybrid method `mlkem768x25519-sha256` first (4.22). With `runner.ssh_kex_policy = "require"`, it offers no other method. The record keeps the method of each host (4.35), and History shows it (12.12). | With `prefer`, a host without the method gets a classical session. The user authentication and the host keys stay classical (7.13 item 40). |
| The vault password or a value leaks | No route gives a vault password or a passphrase. The private folder is on `tmpfs` and goes after the run (4.18). The output and the events are scrubbed (4.26). | The scrubber finds exact values only. A task MUST use `no_log` (7.13 item 4). |
| A person reads or plants a stored key | The page encrypts the key before it leaves the page (11.5). The server stores a blob and never sees the passphrase. The actions `key.read` and `key.write` guard the routes (3.9). With `runner.server_key_store = false`, the routes do not exist (5.25). | In the mode `open`, each visitor lists and deletes the stored keys (7.13 item 37). The blob is as strong as its passphrase (7.11). |
| The runner node is taken | The node holds no private SSH key and no agent. The host keys are pinned. | The node reads the files of the runs and the vault password of each run. It makes the connections of the runs. Protect it as a key vault. |
| A log shows hidden control codes or HTML | The page shows logs as plain text with visible control characters (12.11). | None known. |
| A person learns that an inventory exists | Unknown and forbidden give the same `403` (3.14). The options route lists only what the caller can see (3.16). | The time of a PDP question can differ (7.13 item 11). |
| Two people save one file | The etag and `409 conflict` (2.12) | The second person merges by hand. |
| A page of another site uses the browser of a person | The host check and the write guard (7.4) and the strict policy of the page (7.5) | None known. |
| A grant is revoked | Each write and each run asks the PDP with no kept answer (3.17). | A read route can use a kept answer for `access.pdp.cache_ttl`, on each instance. |
| The PDP is down | Pupitre fails closed with `503 pdp_unavailable` (3.18). | No write and no run until it answers. |
| Pupitre is down | The hosts keep their services. A run in progress continues if its child lives (4.31). | No write and no new run until it is up. |
| A copy of the database leaks | The stored keys are encrypted in the page. The vault password is sealed (11.11). The relay rows hold no secret. | The files and the run output are in clear text. |
| A page or a server steals the page key | See 7.11. | Open. |

Section 10.24 gives the threats and the controls of the plan of a run.

### 7.4 The host check and the write guard

An attacker can make a name that he owns point to the address of the main listener (a rebound DNS name). The browser of a person then sends requests with the name of the attacker in `Host` and in `Origin`. Those two headers agree, so the cross-site check below passes. The host check stops this attack. It runs first, on each request of the main listener, also a `GET`, before the route and before the token.

- The key `server.allowed_hosts` lists the values of `Host` that the listener serves. An entry is a host name, an IPv4 address or an IPv6 address in brackets, with an optional port. An entry has no wildcard.
- The request needs exactly one header `Host`. Its value must equal an entry, with no difference of case. An entry with no port matches each port. An entry with a port matches a request with the same explicit port.
- A request target in the absolute form must also have an authority that equals an entry.
- Else the answer is `421 misdirected_request`, and no later step runs. A request with a body also closes the connection.
- When the key is absent and `server.listen` is a loopback address, the default is `localhost`, `127.0.0.1`, `[::1]` and the address of `server.listen`. The key is necessary when `server.listen` has any other address, and its absence stops the start (6.8).
- A reverse proxy MUST send the public name in `Host`, and the key MUST list that name. A proxy that rewrites `Host` to the name of the upstream needs that name in the key.
- The ops listener has no host check. It serves three read-only routes and no file (5.27).

A page of another site must not use the browser of a person to change a file or to start a run. Each `POST`, `PUT`, `PATCH` and `DELETE` on the main listener also passes the guard below before Pupitre reads the body. This includes `POST /api/runs/{r}/signer` and the key routes.

- When the request has `Sec-Fetch-Site`, its value must be `same-origin` or `none`. Else the answer is `403 cross_site_request`.
- When the request has no `Sec-Fetch-Site` but has `Origin`, the host and the port of `Origin` must equal the header `Host`. `Origin: null` fails. Else the answer is `403 cross_site_request`.
- A host without a port has the default port of the scheme of `Origin`: 80 for `http` and 443 for `https`.
- A request with a body must have `Content-Type: application/json`, with an optional parameter `charset=utf-8`. Else the answer is `415 unsupported_media_type`.
- No answer has an `Access-Control-Allow-*` header. Pupitre sets no cookie.

A client that is not a browser sends neither `Sec-Fetch-Site` nor `Origin`. It passes the guard. The token check and the proxy still apply to it. The signer route also needs the channel of its run (5.22). The guard runs first.

### 7.5 Security headers

Each answer that Pupitre makes on the main listener has these headers:

| Header | Value |
|---|---|
| `Content-Security-Policy` | `default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; font-src 'self'; connect-src 'self'; base-uri 'self'; form-action 'self'; frame-ancestors 'none'; worker-src 'self'` |
| `X-Content-Type-Options` | `nosniff` |
| `X-Frame-Options` | `DENY` |
| `Referrer-Policy` | `same-origin` |
| `Cross-Origin-Resource-Policy` | `same-origin` |
| `Cross-Origin-Opener-Policy` | `same-origin` |
| `Permissions-Policy` | `camera=(), microphone=(), geolocation=(), payment=(), usb=()` |
| `X-Request-Id` | The id of the request |

The HTTP library answers a request that is not valid HTTP with a bare `400` or `431`. It does the same for a head above 64 KiB or with more than 256 header lines. It does this before Pupitre sees the request. The answer has no body and no header of the table, and the connection closes. It holds no content, so the headers protect nothing in it.

The policy permits no inline script and no `style` attribute in the HTML. It has no `wasm-unsafe-eval`, so the page has no WebAssembly. The worker of the page key comes from the same origin. A script of the page can set a style property through the CSS object model.

### 7.6 Secrets in the configuration

A secret key of the configuration accepts only `_env` and `_file` (6.5). `print-config` and the start log show `<hidden>` for its value (6.22, 6.24). The secret keys are `storage.secret_key`, `storage.postgres.password` and `access.pdp.token`.

### 7.7 Path safety

- Each path of the configuration is absolute and canonical: no `.` or `..` segment, no repeated `/` and no `/` at the end (6.6).
- Each path that the store or the runner builds comes from names of 2.1. A name has no `/`, no `.` at the start and no `..`.
- The profile `volume` opens each segment of a path with `O_NOFOLLOW`. It refuses a symbolic link and a file with more than one hard link. It never reads or writes in an excluded folder (2.16).
- The runner writes the run copy, then removes the write bits (4.10). A child can still read it.

### 7.8 The runner node

- The runner node checks that `runner.known_hosts_file` is a regular file with one or more lines. The broker of each run checks the host key of each host with this file only. It finds the key by the host name, not by the address (4.22).
- No file of a run holds a private key. The signer holds the public key only (4.23).
- At start, the runner node runs `runner.ansible_playbook --version`. The program starts with no shell, with an explicit environment as in 4.19 and with a private folder in `runner.work_dir`. The runner reads the line `ansible-playbook [core X.Y.Z]`. A version before `core 2.19`, a failure of the program and an output that the runner cannot parse stop the start. The error names the key `runner.ansible_playbook`, the expected range (`core 2.19 or later`) and the version found.
- With `runner.sandbox = "landlock"`, the range is `core 2.19` to `core 2.20`. A version from `core 2.21` stops the start, until a test proves this version in the sandbox. The error names the key `runner.sandbox`, the version and the reason: `runner.sandbox: ansible-core <x.y.z> is not accepted with "landlock": ansible-core 2.21 and later make a Unix socket below TMPDIR, which the sandbox refuses (7.8); use ansible-core 2.19 or 2.20`.
- The reason is a fact of ansible-core 2.21. Each start of `ansible-playbook` starts a local RPC host that binds a Unix socket below `TMPDIR`: `<TMPDIR>/pymp-<8 characters>/listener-<8 characters>`. No phase of the child has the right `MAKE_SOCK` (4.20), so the child cannot make this socket. The versions 2.19 and 2.20 make no such socket.
- With `runner.sandbox = "none"`, ansible-core 2.21 runs. But the path of a Unix socket has 107 bytes at most, and `TMPDIR` is a folder of the run (4.11). So with 2.21, a `runner.work_dir` longer than about 29 bytes can make each run fail with `Local RPC server did not start`. The start does not check this length.
- Before the first child or helper starts, each instance with `runner.enabled = true` sets `PR_SET_DUMPABLE` to 0 on its process. A child of the same user then cannot read `/proc/<pid>/environ` of Pupitre, where a secret of the form `_env` is (6.5). The broker and the signer of each run also set it, so a child cannot read their memory (4.22, 4.23).
- With `runner.sandbox = "landlock"`, the child runs in the sandbox of 4.20. It cannot read the files of `_file` values, the key of the store, the store and the other runs. With `none`, it can read each file that the user of Pupitre can read (7.13 item 26). At start, the runner node checks the Landlock ABI and the seccomp filter (6.12).
- The child has an explicit environment with no `SSH_AUTH_SOCK` (4.19). `ansible.cfg` sets `ControlMaster=no`, `IdentityAgent=none` and `ForwardAgent=no`. The child reaches a host only through the socket of the broker (4.22).
- `ssh_args` starts with `-F /dev/null`, so `ssh` reads no configuration file (4.12). OpenSSH reads `~/.ssh/config` of the passwd entry and `/etc/ssh/ssh_config`, and `HOME` does not isolate them. A configuration file could name another socket, a program of `ProxyCommand` or a forward. A bastion or a `ProxyJump` in such a file does not apply.
- The runner reads the files of the run copy only (4.10). It never reads a live file of the volume during a run.
- Before each run, the runner node applies the analysis of part 9 with its own block `playbooks` (4.8). The callback plugin reports the module of each task, and the runner stops a run with a module that is not in the list (4.25).
- The runner starts no shell. The arguments hold paths and flags only (4.16).
- At start, the runner node checks that `runner.ansible_python` is the interpreter that `runner.ansible_playbook --version` names (6.12). The helper of the plan runs with it in the sandbox of 4.20, with the environment of 4.19 and its own limits (10.4, 10.24).
- The runner checks that the private folder of a run is a folder of its user with the mode 0700 on `tmpfs` or `ramfs` (4.18).
- The seal key lives in memory only (4.9). The vault password file lives on `tmpfs` for the run only (4.15). The runner removes it with the private folder.

### 7.9 Logs, metrics and traces

- A log line, a metric label and a span attribute never hold a secret, a token or a credential. They never hold a vault password, a passphrase, a signature, a channel or a value of a file edit.
- A log line of a file write holds the volume, the path, the kind of the version, and the old and the new etag. It never holds a value.
- The output and the events of a run are scrubbed before the store keeps them (4.26). The log of the server never holds the output.
- The error message of a configuration key never holds the value of a secret (6.16).
- A log line and a span show a standard method of HTTP by its name. They show any other method token as `other`, so a client cannot make a long line.

### 7.10 The limits

Each list, cache and wait has a bound. A bound is a key of the configuration, except the bounds of the formats and of the protocol. Part 6 gives the value of each key (6.8 to 6.14).

| Limit | Key or fixed value | Effect at the limit |
|---|---|---|
| Open connections of the main listener, with the requests that still run after their client closed the connection | `server.max_connections` | `503 server_busy` with `Retry-After: 1`, then close |
| Time to read the request line and the headers | `server.header_read_timeout` | Close the connection |
| Time to read a body | `server.body_read_timeout` | `408 request_timeout` |
| Idle time of a kept connection | `server.idle_timeout` | Close the connection |
| Time to finish the requests at a stop | `server.shutdown_grace` | Close the connections that remain |
| Request target | 8,192 bytes | `414 uri_too_long` |
| Headers | 16,384 bytes and 100 headers. A header counts its name, its value and 4 bytes. | `431 headers_too_large` |
| Body of a request | `server.max_request_bytes` | `413 payload_too_large` |
| Bodies in flight at one time | `server.max_inflight_bodies` | `503 server_busy` with `Retry-After: 1` |
| Items of a list page | `server.max_page_items` | The request gets `400 bad_request` |
| JSON depth of a body | 16 (2.10) | `400 bad_request` |
| Calls to the PDP at one time | `access.pdp.max_connections`, wait `access.pdp.timeout` | `503 pdp_unavailable` |
| Kept answers of the PDP | `access.pdp.cache_entries` | No new answer is kept |
| Display questions of one list or options request | `access.options_max_questions` | A page with `next` |
| Items of one options page | `access.options_page_items` | The request gets `400 invalid_options_request` |
| Connections to PostgreSQL | `storage.postgres.max_connections`, wait `storage.postgres.connect_timeout` | `503 store_unavailable` |
| Time of one statement of PostgreSQL | `storage.postgres.statement_timeout` | The statement fails with `503 store_unavailable` |
| Size of the SQLite file | `storage.sqlite.max_bytes` | `503 store_over_limit` |
| Versions of one file | `storage.volume.history_keep` | The oldest versions go |
| Files of the volume | `limits.max_volume_files` | `422 limit_exceeded` (2.30). The seed stops the start (2.29). |
| Bytes of the volume | `limits.max_volume_bytes` | `422 limit_exceeded` (2.30). The seed stops the start (2.29). |
| Bytes of one file | `limits.max_file_bytes` | `422 limit_exceeded` (2.30) |
| Depth of the folders of the volume | `limits.max_file_depth` | `422 limit_exceeded` (2.30) |
| Inventories, hosts of one inventory, playbooks | `limits.max_inventories`, `limits.max_hosts_per_inventory`, `limits.max_playbooks` | `422 limit_exceeded` (2.30) |
| Depth of a YAML file and of the chain of the roles of a run | `limits.max_yaml_depth`, `limits.max_role_depth` | The file is refused (2.5). A value edit gives `invalid_file`, or a problem of the analysis (9.15) |
| Run variables, bytes of one value, bytes of all values | `limits.max_run_vars`, `limits.max_run_value_bytes`, `limits.max_run_vars_bytes` | `422 limit_exceeded` (4.4) |
| Stored keys on the server, with `runner.server_key_store = true` | `limits.max_stored_keys` | `422 limit_exceeded` (5.25) |
| Stored keys in `this browser`, with `runner.browser_key_store = true` | 64 | The page stores no more and shows the error (11.6) |
| Signatures of the page for one host | `limits.max_signatures_per_host` | The signer refuses the sign request (4.23) |
| Files in one create request | 256 | `422 limit_exceeded` (5.17) |
| Plays in a pair answer | 64 | `422 limit_exceeded` (5.10) |
| Outlines in the cache | 1024 | The oldest outlines go (2.26) |
| Depth of the brackets of an expression | 32 | A problem `A7` (9.15) |
| Rows of the connection card | 6 | The card holds 6 rows at most (5.13) |
| Events that one request reads for the state of the hosts of the runs with no stats | 100,000 | The state comes from the events that the request read. A host past the bound shows `pending` (5.10, 5.19) |
| Items of the list of opened `epk` values | 2^20 | A new `epk` over the bound ends the run `sealed_unreadable` (4.9) |
| Bytes of one run record | 1 MiB | `422 limit_exceeded` |
| Bytes of one stored-key blob | 8 KiB | `422 invalid_key` (5.25) |
| Live runs at one time on the runner node | `runner.max_parallel` | `409 runner_busy` |
| Hosts of one run | `runner.max_hosts` and the ceiling `max_hosts` | `403 ceiling_exceeded` for the ceiling. `422 limit_exceeded` for `runner.max_hosts` (4.4). |
| Time of one run | `runner.run_timeout` | The run fails with the reason `timeout` |
| Time between the stop signal and the kill | `runner.cancel_grace` | The runner kills the process group (4.29) |
| Stored output of one run | `runner.max_log_bytes` | `output_truncated` (4.27) |
| Events of one run, and bytes of one event | `runner.max_events`, `runner.max_event_bytes` | `events_truncated`, or an event `invalid` (4.27) |
| Bytes of one `stats` line | `runner.max_hosts` x 512 + 65,536 | An event `invalid` (4.27) |
| Finished runs in the store | `runner.runs_keep` | The oldest finished runs go (4.33) |
| Time of the lease of the runner node | `runner.lease_ttl` | The node loses the lease and stops its children (4.7) |
| Time to connect, to do the key exchange and to find the host key of one connection | `runner.ssh_connect_timeout` | The broker refuses the session with `timeout` (4.22) |
| Time to wait for one signature of the page | `runner.ssh_sign_timeout` | The connection fails and the host can become `unreachable` (4.23) |
| Time that the relay stays detached | `runner.signer_lost_grace` | The run stops with the status `canceled` and the reason `signer_lost` (4.24) |
| Time that the sealed inputs of a run wait | `runner.input_ttl` | The row goes. The run fails with the reason `inputs_expired` (4.9) |
| Time and memory of the child with `runner.cgroup = "delegated"` | `runner.run_timeout` and `runner.run_max_memory`, and the processes `runner.run_max_pids` (4.21) | The run fails with the reason `timeout`, or the kernel refuses the process or the memory |
| Time and memory of one helper of the plan | `runner.plan.timeout`, `runner.plan.max_memory` | The plan fails with `timeout` or `memory`. The run continues (10.20). |
| Bytes, files, steps and uses of one plan | `runner.plan.max_bytes`, `runner.plan.max_files`, `runner.plan.max_steps`, `runner.plan.max_uses_per_step` | The plan fails with `limit`, or the step has the reason `too_many_uses` (10.23) |
| Sessions of the broker of a run, and open sign requests | 2 × `runner.forks` | The broker refuses the session with `limit` (4.22) |
| Bytes of one message of the broker | 262,144 bytes | The broker refuses the session with `limit` (4.22) |
| Bytes of one message of the signer | 64 KiB | The signer refuses the message (4.23) |
| Bytes of the sign data of one request | 8,192 bytes | The signer refuses the request with `limit` (4.24) |
| Refusals that wait behind an open request | 4 × 2 × `runner.forks` | The signer ends (4.24) |
| Long poll of the signer route | 25 s | The answer holds no request. The page polls again (5.22) |
| Window of the state attached | 40 s | The relay becomes detached (4.24) |
| Poll of the relay rows in the profile `postgres` | 200 ms, while a run is live | A new connection waits for the next poll (2.25) |
| Caps of the page for one run | 11.10 | The page stops to sign (11.10) |
| Spans that wait for the export | `telemetry.max_queued_spans` | The new span is dropped and counted (6.32) |
| Spans in one export batch | 512 | The batch is sent (6.32) |
| Time of one export | 10 s | The export fails (6.32) |
| Open connections of the ops listener | 64 | A new connection is closed |
| Time to read the head of a request on the ops listener | 10 s | Close the connection |
| Refusal tasks of the ops listener at one time | 64 | The connection is closed with no answer |
| Time to send a refusal on the ops listener | 1 s | Close the connection |
| Idle time of a connection of the ops listener | 60 s | Close the connection |
| Size of the configuration file and of a `_file` value | 1 MiB and 64 KiB (6.28) | The start stops |

### 7.11 The page key: threats and controls

The page code comes from the server. So a compromised server defeats what the page protects. This is the central limit of the page key.

| Threat | Control | Limit |
|---|---|---|
| A compromised server serves a page that steals the key and the passphrase | None. A CSP or a hash cannot help, because the same server sets them. Use a dedicated key for each scope (7.2 rule 12). | Open. The page steals a key when a person types it. It gets nothing for a key that nobody uses. |
| A server controls the API but not the page code | The page signs only for the live runs that it started, for the hosts that the person approved, and within the caps (11.9, 11.10). The signer checks each request and each signature (4.23). | Open. The server can ask signatures for each host that trusts the key, while a page is open and a run is live. The page cannot prove which machine answers. It can also give its own seal key (5.24) and read the vault password of each run that it receives. |
| An attacker reads the store, a backup or the logs of the edge | The page encrypts a stored key before it leaves the page (11.5). The vault password is sealed (11.11). The relay rows hold no secret. | The attacker gets an oracle for passphrase guesses. |
| A stored blob has a weak passphrase | The cost of Argon2id in the header of the blob (11.5). The page refuses a header with a cost below the floor. | Open. The blob is as strong as its passphrase. Pupitre cannot check the entropy of a passphrase. |
| An attacker swaps a stored key for another stored key | The AAD binds the header to the blob. The person sees the name and the fingerprint. | Accepted. A person that does not compare the fingerprint uses the other key. |
| A downgrade of the header of a stored key | The page checks the floors and the ceilings of the cost. The AAD binds the header. | None known. |
| XSS in the page | The strict policy of 7.5. The key and the checks of a sign request are in a module worker. The key is non-extractable and is not on `window`. The page signs only the forms of 11.9, within the caps. | Open. The passphrase is typed in the main thread, so a script can read it. A script can call the signing code within the caps. |
| A pasted key stays in the clipboard history | The page prefers a chosen file to a pasted key. The page clears the field after the read. | Open. Pupitre cannot clear the clipboard history. |
| The memory, the swap or a crash dump of the page | The page overwrites the raw key bytes after the import, as far as JavaScript permits. | Accepted. The passphrase string stays in the heap until the collector frees it. |
| Code of the run, or a malicious host | The code reads no key, because no key is on the server. It can read the vault password of its run, because Ansible reads it. A host sends only a valid key exchange, within the caps (4.22). | The code reads the vault password of its own run (7.13 item 4). |
| A replay of a sign request | The exchange hash is unique for each connection. The page signs one hash one time. The signer checks each hash one time (11.9, 4.23). | None known. |
| A page closed or a network cut during a run | The run holds new connections, then stops after `runner.signer_lost_grace` with the reason `signer_lost` (4.24). | Open. The hosts can be in a half state (7.13 item 35). |
| A tab in the background on a phone | The page asks for a wake lock and holds a Web Lock (11.13). | Open. A phone can freeze or discard a hidden tab. The run then holds, and then stops. |
| A key in `this browser` | The browser keeps the blob in IndexedDB of the page origin. The blob has the same format as the blob of the server (11.5). With `runner.browser_key_store = false`, the page keeps no blob, and it deletes each blob of `this browser` when it loads (11.6). | The blob is lost when the person clears the browser data. It does not reach another browser. |
| Plain HTTP | The page has no `crypto.subtle` and turns the page key off with a message (11.14). | The edge MUST give HTTPS (7.2 rule 5). |

### 7.12 Several instances: the relay and the sealed inputs

In the profile `postgres`, any instance serves the page. The page can talk to an instance that is not the runner node. So the sign relay and the sealed inputs of a run go through rows of PostgreSQL (2.25). The runner node and the instance of the page poll these rows every 200 ms while a run is live.

In the profile `volume`, one instance does all the work. The relay and the sealed inputs stay in the memory of this process and never reach SQLite. The page uses one code path in both profiles. The threats of 7.11 apply to both profiles.

| Threat | Control | Limit |
|---|---|---|
| The vault password crosses PostgreSQL | The page seals it to the seal key. The AAD binds it to the run request. The runner node makes the AAD from the run record. It deletes the row when it opens it, before the child starts (4.9). A row that nobody opens goes at `runner.input_ttl`. | A database backup in this window holds only cipher text. Only the holder of the private seal key that the page got can open it. A compromised instance can give its own seal key (7.11). The vault password is never stored in clear. It is sealed and kept at most `runner.input_ttl`. |
| A database writer swaps a sealed blob between runs | The AAD of the blob is the SHA-256 of the canonical form of the run request, with the channel hash and the seal key id (11.11). The runner node makes the AAD from the run record, never from the store (4.9, 11.11). It refuses a blob of another run. It opens each blob one time (4.9). | The run fails with `sealed_unreadable`. A database writer can seal another password for a run that did not start. |
| A database writer injects a sign request | Each row has a MAC with the relay key of 2.27, which is not in the database (2.25). The instance of the page drops a row with a wrong MAC. The page checks each request (11.9). The signer checks each signature (4.23). | A person who holds `storage.secret_key` and writes the database can ask the page for signatures, within the caps (7.11). |
| A database writer replaces the seal key | The seal key fields of the lease row carry a MAC with the relay key (2.21). An instance serves no seal key with a wrong MAC (5.24). | A person who holds `storage.secret_key` and writes the database, or who controls an instance, can read the vault password of the next runs. |
| A database writer or a client sends a false reply | The reply needs the channel of the run (5.22). The signer verifies the signature (4.23). | A false reply is a denial of service for one connection. |
| Relay rows flood the database | Each run has caps of open requests and of signatures. Each row has a TTL. Each page poll has a cap (2.25, 7.10). | A flood from a writer of the database stays possible. The caps bound its size. |
| The seal key is lost at a restart or at a move of the lease | The runner node makes a new key at each start. A run that did not start fails with `sealed_unreadable`. A page with an old key id gets `409 seal_key_changed`. The page fetches the key again and seals again (4.9, 5.24). | The person starts the run again. |
| The PDP cache of each instance | Each instance keeps its own cache. A write and a run ask the PDP with no kept answer (3.17). | A refusal can lag on another instance for `access.pdp.cache_ttl`, on a read route. |
| Two Applies on one host, on two instances | The check and the insert of a run are one transaction with an advisory lock (4.5). | A defect here lets two Applies run on one host. A contract test covers it (2.31). |
| PostgreSQL fails over during a sign wait | The wait ends at `runner.ssh_sign_timeout` (4.23). | The relay rows are gone for the time of the failover. The host becomes `unreachable`. |
| A runner node takeover during a run | Another instance takes the lease. It marks the run `lost` with the reason `node_changed` after `runner.lease_ttl` plus `runner.cancel_grace` (4.32). | The hosts can be in a half state. A node that pauses between its last check and the start of a child can start one child after the takeover. The fences of 2.21 stop it at its first write, and the page signs nothing for it. |
| A database writer changes the relay times | None | A run can stay attached, or stop with `signer_lost`. No signature and no secret leaks. |
| Latency of each new connection | The relay adds one round trip through PostgreSQL to each new SSH connection (7.10). | A large Apply starts more slowly. Pupitre has no measured value. |

### 7.13 What Pupitre does not protect

These limits are part of the design. They are not vulnerabilities.

1. **The power of the writers.** A person with `file.write` changes what the code does on the hosts. A person with `run.apply` runs it as root with `become`. Pupitre has no rule of four eyes, so a stolen account of such a person has the same power. Review the code, not only the grants.
2. **Roles that use values in a shell.** The refusal of template markers (4.4) is defence in depth. A role that puts a value in a shell with no quotes can run it. A role that evaluates a value as a template on purpose, for example with the filter `template` or a lookup, can also run it.
3. **The run hash.** It covers the files of the run copy (4.17). It does not cover the program `ansible-playbook`, its collections, or a file of the runner node that a role reads.
4. **The scrubber.** It finds exact copies of the vault password (4.26). It also finds the JSON forms and the Python `repr` form of the password. Another form, for example base64, stays in the output. Ansible decrypts the values of the vault files. The scrubber does not find them, unless the task uses `no_log`. Use `no_log` in each task that handles a secret.
5. **Adoption.** A run survives a restart of Pupitre only when its child survives (4.31). Else it becomes `lost` with the reason `process_gone`, and the hosts can be in a half state. After a restart, an adopted run has no relay. Its open connections continue, and its new connections fail.
6. **A lost runner node.** When the runner node loses the lease or the store, it stops its children (4.7). A child that it cannot stop can still run.
7. **Rules across files.** In the profile `postgres`, two instances can accept two writes of two files that break a rule of part 9 together. The next analysis shows the problem (9.13).
8. **Approvals.** No route can wait for an approval (3.19). A grant with `confirm` cannot use that action through the API.
9. **The mode `open`.** It has no login. Pupitre trusts each request, and the proxy is the only guard. With `storage.read_only = false`, each person who reaches the page can write each file, so can change the code of a Check (3.22). `runner.allow_apply_in_open_mode = false` refuses an Apply and a Check that holds hosts. It does not refuse a write.
10. **Kept answers.** A revoked grant stays active on a read route for `access.pdp.cache_ttl` at most, on each instance.
11. **The time of a refusal.** The PDP can take another time for an unknown node and for a forbidden node.
12. **The poll of the profile `postgres`.** The poll uses a barrier of the database (2.19). A transaction that stays open delays each poll of all instances, up to `storage.postgres.statement_timeout`. A person with the account of `serve` can hold the barrier open. The barrier does not cover a row that a person writes with SQL and no barrier. The restart of the instance reads such a row.
13. **The raw output and the raw diff.** The output of the child before the scrubber stays on the disk of the runner node until the cleanup (4.27, 4.33). So does the difference of each file of a Check. A file can hold a secret, so these two can hold it. Only the operators of the node can read them.
14. **Data that leaves the sandbox.** Landlock does not control UDP. Code of a run can send the vault password and the values of its run to an outside host in DNS queries. It can also send them through a host of its run. A network rule of the runner node is the barrier (7.2 rule 10). A controller play runs on the runner node in the same sandbox.
15. **The signer and one machine.** The signer does not bind a signature to one machine. It checks the signature of a pinned host key over the exchange hash, not the machine at the other end. Code of a run can read the private host key of a host of its run with `become`. A defect of the broker then gives the code a signature for each machine that trusts the key (7.2 rules 12 and 13). The signer holds no private key, so no defect gives the key.
16. **The mode `tls_mode = "disable"`.** The connection to PostgreSQL has no TLS. A person on the network path can read the password of the database account and the data. Use `verify-full` for each database that is not on the same host (6.19).
17. **Secrets in memory.** The type of a secret value and the type of the key of the store overwrite their bytes when the program frees them. This is a best effort. Copies in the buffers of a library, in the swap and in a core dump stay. A move of a value can also leave a copy. Disable core dumps and swap on the runner node.
18. **The ops listener has no check of `Host`.** The host check of 7.4 covers the main listener only. An attacker with a rebound DNS name can use a browser that reaches the ops listener to read `/metrics`. Put the ops listener on a network that no browser reaches (5.27).
19. **A panic.** The release build uses `panic = "abort"`. A panic in a handler stops the process, and it gives no `500` (5.4). A supervisor MUST restart Pupitre. A run in progress continues if its child lives (4.31).
20. **The count in a cursor and the time of a list.** The cursor of a list with the display filter holds the count of hidden items after the last visible item, never a name (3.15, 5.6). A person who decodes the cursor learns how many hidden items are between two pages. The time of the answer can also tell it, because a hidden item needs more questions than a visible one.
21. **The names in `runner.known_hosts_file`.** The broker finds the host key by the host name (4.22). A line that gives one key to two names, or a pattern, joins these names. A host can then reach each machine with that key. The operator MUST remove the lines of a host that he deletes from the inventory. Pupitre does not check the lines, because SSH also accepts hashed names and patterns.
22. **The disk of the volume.** The profile `volume` locks its files with the locks of the file system. These locks are a best effort on a network file system. Use a local disk for the volume and for the SQLite file (2.16).
23. **The store is in clear text.** The files, the versions, the run records and the run output are in clear text in the store, after the scrubber. A person who reads the store reads them. The vault files keep their values encrypted (2.6).
24. **A secret in a file.** A person with `file.write` can write a secret in clear text in a file. Each person with `file.read` reads it, and the versions keep it. Put a secret in a vault file (2.6).
25. **Unix sockets with a path.** Landlock of ABI 6 does not control `connect` on a Unix socket with a path. A child of the main phase can connect to each such socket that the user of Pupitre can open (4.20). The sockets of the brokers of the other runs refuse it (4.22). The system sockets that each user can open stay in reach. Examples are the system bus of D-Bus and `/dev/log`, where code can write a forged line of the log.
26. **The user of the child.** The child of a run has the user of Pupitre. With `runner.sandbox = "landlock"`, it reads only the paths of 4.20. With `none`, it can read each file that Pupitre can read. Examples are the secrets of the form `_file`, the key of the store and the SQLite file. Pupitre has no root, so it cannot give the child another user.
27. **What the sandbox lets the child read.** The child reads a closed list of files of `/etc`, and `/usr` and `/proc`. In `/proc`, it reads the command lines of the other processes of the user. An example is the arguments of the processes of other runs. It cannot read the memory or the environment of a process, because Pupitre and the brokers are not dumpable and the filter refuses `ptrace` (4.20).
    - Each phase can write in `/dev/shm` with no right to list it, because the queues of Ansible need it (4.20). Runs in parallel share `/dev/shm` while they overlap, so two runs can pass data through it.
    - After each run, the runner removes each entry that no live run made or changed (4.33). Mount `/dev/shm` with a small `size`, and give Pupitre a user of its own.
28. **The check of the modules at run time.** The runner stops a run with a module that is not in the list. The task can start on a host before the stop (4.25). Code that runs in the controller, for example a lookup, can write to the file of the events. So this check is no barrier against such code.
29. **The analysis is incomplete.** Rules A6 and A7 of 9.3 know some forms of a Jinja expression. A filter can decode a text, and an installed module or filter can run code. Ansible reads the YAML with another parser than Pupitre (9.15, 2.5). The analysis finds mistakes and slows an attacker, but it does not stop one.
30. **The helper loads the code.** The helper reads the run copy with the loader of Ansible, in the sandbox of 4.20 (10.4). The analysis refuses the folders of plugins (9.11), and each path key of the plugins names an empty folder (4.12). So Ansible can load only the plugins of ansible-core and of the collections that the runner node has. Such a plugin runs as the user of Pupitre at each plan. With `runner.sandbox = "none"`, only the audit hook and the limits of 10.24 apply, and the audit hook is not a sandbox. Review the collections of the runner node.
31. **The plan only reads the code.** The plan never runs the code. So it cannot know what the code decides at run time, for example a condition, a loop, an indirect variable or a lookup (10.7). It marks these parts unknown. A problem of a plan never stops a run (10.19).
32. **The kernel.** The sandbox needs Landlock of ABI 6, in Linux 6.12 or later. A defect of the kernel, of Landlock or of seccomp can open the sandbox. A container runtime that refuses the calls of Landlock stops the start.
33. **A person who writes the store.** This is a person with the account of `serve` on PostgreSQL, or with a write right on the folder of the volume. A restored copy of the database has the same effect.
    - The person can change the files. They have no MAC. The code that runs next is then the code that the person wrote. In the profile `volume`, the rescan shows such a change as an `external` version (2.17), and the analysis checks it (9.13).
    - The person cannot write a run record that runs, because the MAC of 2.22 needs `storage.secret_key`. The runner refuses a record with no valid MAC (`record_not_authentic`).
    - The MAC does not tell the age of a state. The person can keep a copy of a record that the store signed and put it again in the store later. A state of one record never fits another record. A copy of a `starting` record runs only within the bound of the claim of 4.8 step 1.
    - On `postgres`, the person cannot change the column `status` of a run that ended: a trigger refuses it (2.20).
    - The person can delete a run record. The person can read the sealed inputs, which are cipher text. The person can also seal another password for a run that did not start (7.12). The person can also read the sign requests and their signatures, which are of no use for another connection.
    - The person cannot add a sign request or change the seal key, because their MACs need `storage.secret_key` (2.21, 2.25).
34. **The block `playbooks` of the instances.** An instance with other lists of modules and lookups can accept a file that the runner node refuses. The runner node applies its own block before each run (4.8), so such a run stops at the start.
35. **A page closed during a run.** New connections wait. After `runner.signer_lost_grace`, the run stops, so the hosts can be in a half state (4.24). Another tab can watch and stop the run. It cannot sign. After a reload of the same tab, the page asks for the key and the passphrase again.
36. **Ansible and the held connections.** While new connections wait in the broker, Ansible can mark a host `unreachable` before `runner.signer_lost_grace` ends. Then the run fails for that host before the reason `signer_lost`. This is not verified. A test with real hosts must confirm it.
37. **The stored keys in the mode `open`.** With `runner.server_key_store = true`, each visitor can list and delete the stored keys of the server. The list holds names and public keys only. A blob needs its passphrase. A key in `this browser` is lost when the person clears the browser data. A deleted blob can stay in the free pages of SQLite or in old rows of PostgreSQL until a vacuum. It still needs its passphrase.
38. **A key that has no proof of the machine.** The page cannot know which machine answers a sign request. It shows the host name and counts the signatures. This is a display and not a proof (11.9).
39. **The key rules are checks of the page.** `runner.key_require_passphrase` and `runner.key_min_kdf_rounds` are checked by the page only (11.2). The server never sees the private key, so it cannot check them. A page that the server changes can skip them (7.11).
40. **What is post-quantum, and what is not.**
    - The SSH session between the broker and a host is post-quantum only with the method `mlkem768x25519-sha256` (4.22). The host decides too: an `sshd` before OpenSSH 9.9 does not have the method. With `prefer`, such a host gets a classical session, and History shows it. With `require`, the host fails with the reason `kex`.
    - The user authentication is classical. The page key and the host keys are Ed25519, ECDSA or RSA keys. OpenSSH has no post-quantum user key. A forged login needs a quantum computer at the time of the login, not later.
    - The seal of the vault password uses X25519 (11.11). A quantum computer can open a copy of a sealed row later, for example from a backup. The vault password then leaks.
    - Pupitre has no TLS on its listeners (5.1). The edge decides the TLS key exchange of the page (7.2 rule 5). The TLS clients of Pupitre (PostgreSQL, the PDP, the OTLP collector) use `rustls` with the provider `ring`, which has only classical key exchanges.
    - A stored key uses AES-256-GCM with a key from Argon2id (11.5). A quantum computer does not make it weaker than its passphrase.
41. **Settings that start a program on the runner node.** A task of a controller play, or of a host whose connection is `local`, runs on the runner node. Some settings of the folder then choose the program that runs. Examples are `ansible_python_interpreter`, `ansible_become_exe`, the keyword `environment`, and the option `interpreter_python` of `ansible.cfg`. The analysis does not refuse these settings, and the sandbox of 4.20 is the barrier.
42. **Vault vars files.** A vault vars file is opaque (9.9). It can set a variable of 9.5 and can hold a template with a lookup. The analysis cannot read it. With `runner.sandbox = "landlock"`, the child opens no TCP connection, so it connects to a host only through the broker. With `none`, this protection is absent (item 41).
43. **The folder `ansible.cfg`.** The table of permitted options of 4.12 gives the folder file no power that a playbook or an inventory of the folder does not have. With `runner.sandbox = "none"`, a person with `file.write` can still start a program on the runner node as the user of Pupitre (items 26 and 41).
44. **Administrators of PostgreSQL.** A superuser and an account with `CREATEROLE` can become the owner of the schema `pupitre`. The start check of 2.28 does not count them. Such an account can change the store.

### 7.14 Supply chain

- Each direct dependency has an exact version, `default-features = false` where the crate permits it, and one line with its reason in `Cargo.toml` (8.9).
- `deny.toml` permits only the crates.io registry and the repository `ProcurAuth/procurauth`. It forbids OpenSSL, native TLS, `aws-lc` and the bundled root certificates.
- The broker uses the crate `ml-kem` of RustCrypto for ML-KEM-768, at an exact version (8.9). The crate has no independent audit. The method is hybrid, so a defect of the crate leaves the X25519 part (4.22). The tests use the vectors of FIPS 203 (8.12).
- The seal key of 11.11 uses the X25519 of the crate `curve25519-dalek`, at an exact version (8.9). The crate is already in the graph through `procurauth-core`. The tests open the seal vectors of 8.12.
- The ProcurAuth crates are git dependencies at one full commit.
- The profile `volume` uses SQLite as vendored C code at a pinned version, with fixed build options (8.9).
- The page has one third-party script: the vendored Argon2id file of `@noble/hashes`. A provenance record gives its version, its source commit, its build command and its SHA-256. The CI builds the file again and compares the hash (8.9).
- The page has an own port of `bcrypt_pbkdf` with test vectors. The vectors come from a public source and from keys that `ssh-keygen` made (8.12).
- The page loads no script from a CDN and fetches no code at run time. The binary embeds each static file.
- Each CI action is pinned to a full commit SHA with its version in a comment (8.8).

### 7.15 The Ansible folder: the layers of the defence

A file of the folder is code. A person with `file.write` and `run.apply`, or two persons with one action each, can run any code in two places:

- on each host of a run, as the SSH user, and as root with `become`;
- on the runner node, as the user of Pupitre, in the sandbox of 4.20. Examples are a `lookup('pipe', ...)` in a template, a controller play (9.7), the module `script`, and a filter of an installed collection.

In the mode `authzen`, the grants of `file.write` and `run.apply` alone decide who has this power. In the mode `open`, with `storage.read_only = false`, each person who reaches the page can write each file. The proxy of 7.2 rule 3 is then the only guard. `runner.allow_apply_in_open_mode = false` refuses an Apply and a Check that holds hosts. A plain Check still runs code on the runner node, so a visitor can change the code that it runs (3.22).

With `storage.read_only = true`, Pupitre writes no file. A person then changes the code only in the source of the files: a Git repository, an image or a mount. That source holds the review rules.

The layers below limit what the code reaches. The order is the order of a run.

| Layer | What it stops | What passes it |
|---|---|---|
| The lists of modules and lookups in the configuration (6.13) | A module or a lookup that the operator did not list. A person who writes the folder cannot change the lists. | A listed module used in a bad way. A filter of an installed collection. A role |
| The analysis and its refused files (part 9) | The forbidden keywords (9.4), the plugin folders and the links (9.11), and the mistakes and simple attacks that the rules of 9.3 know | A form that the rules do not know. What the code decides at run time (7.13 items 29 and 31) |
| The forced options (4.12) and the refused connection variables (9.5) | A change of the plugin paths, the SSH arguments, the host key check and the key file by a file of the folder | Code that changes the address of a host at run time. It reaches another host of its run, or no host (4.22) |
| The run copy (4.10) | A change of the files during a run. A read of a live file of the volume | A file of the runner node that a role reads outside the run copy (7.13 item 3) |
| The sandbox of the child (4.20) | A read of the store, of the configuration and of the other runs. Each TCP connection. `ptrace`, new privileges and core files | UDP. The paths that the sandbox permits. A Unix socket with a path. CPU (7.13 items 14, 25 and 27) |
| The broker and the signer (4.22, 4.23) | A copy of the key, because the signer holds none. A connection to a host outside the run or after the run. A signature for data that is not a user authentication over a signed exchange hash | Two machines with one host key. A defect of the broker with a private host key of the run (7.13 item 15) |
| The page checks (11.9) | A sign request for a run that the page did not start, for a host that the person did not approve, for a wrong user or key, a replay, or above the caps (11.10) | The page cannot prove which machine answers. A compromised page code (7.11) |
