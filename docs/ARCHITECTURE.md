# Architecture

This page tells how Pupitre is built. It is for the operator who installs and runs Pupitre. It gives the parts, the two storage profiles, the path of a run and the SSH signatures. Parts 1, 4 and 11 of the [specification](SPECIFICATION.md) give the full rules.

## One binary

Pupitre is one static Rust binary, `pupitre`. It serves one web page and an HTTP API. It also holds the command line tools. These are the checks of the configuration and the import and export of a folder. They include three helper commands that the runner starts by itself.

```text
 Page: key in memory, signing worker
   |  HTTP
 Edge or proxy (TLS) ------------ PDP (mode authzen only)
   |  HTTP
 Instances: API, access guard, relay, helper (one or more)
   |  SQL
 Store: SQLite (volume) or PostgreSQL (postgres)
   |
 Runner node: runner, signer, broker
   |  child process in the sandbox:
   |    ansible-playbook
   |  SSH
 Hosts
```

- The **page** is plain JavaScript, HTML and CSS. The binary embeds it. It holds the SSH key in memory, in a worker, and it signs.
- The **edge or proxy** ends TLS. In the mode `open`, it also guards the page.
- An **instance** is one process of `pupitre serve`. It serves the page and the API, and it reads and writes the store.
- The **runner node** is the instance that starts the runs. Only the runner node starts `ansible-playbook`.
- The **store** holds the files and the run state.
- The **PDP** is the policy decision point of ProcurAuth. Only the mode `authzen` uses it.

Pupitre has no scheduler and no user management. No run starts by itself. Each run starts from one HTTP request. Pupitre makes no request to the internet. It connects only to the PDP, to PostgreSQL and to the OTLP collector, and each one is in the configuration. It reaches the hosts of a run through the broker.

## The Ansible folder

Pupitre reads one Ansible folder as it is. It adds no format of its own. The configuration names the layout:

- `storage.volume.inventories_dir` holds one folder for each inventory.
- `storage.volume.playbooks_dir` holds the playbooks, the roles and the templates.
- `storage.volume.excluded_dirs` lists the folders that Pupitre never reads or writes.

A **pair** is one inventory and one playbook. The page works on one pair at a time. The page edits the files in place, one value at a time.

The edit keeps the comments and the format of the file. A value goes to its file when the user leaves the field. Each write makes a version of the file. An etag on each file makes a second write fail when the file changed since the person read it.

### The safe subset

Pupitre refuses the files that use forms outside a closed subset of Ansible. The rules have the ids A1 to A17 and F1 to F6. The Rules page shows them. The lists of permitted modules and lookups are in the configuration, in the block `playbooks`. A person who writes the folder cannot change them.

A refused file stays in the tree, in red. It blocks Check and Apply only for the pairs that use it. The analysis finds mistakes and simple attacks. It does not stop a determined attacker. A person who can write a playbook decides which code runs. See [Security model](SECURITY-MODEL.md).

## The two profiles

The block `storage.sqlite` selects the profile `volume`. The block `storage.postgres` selects the profile `postgres`.

| | `volume` | `postgres` |
| --- | --- | --- |
| Files | The folder on disk. Pupitre also writes `.history/` in it. | Rows of PostgreSQL. A folder has no row. |
| Versions | Files in `.history/` | Rows of `file_versions` |
| Run state | One SQLite file, outside the folder | PostgreSQL |
| Instances | One | One or more. Each one serves. |
| Runner node | The one instance | The instance that holds the runner lease |
| Change by another tool | A rescan finds it | A poll finds it |
| Sign relay | In the memory of the process | Rows with a MAC and a short life |
| Move a folder | Use the folder | `import-volume` and `export-volume` |
| Fill a new store from a folder | Not needed | The seed of `serve`, with `storage.postgres.seed_path` |
| Keep the files read-only | `storage.read_only = true`: no file write, runs still work | The same. It forbids the seed. |

In the profile `volume`, the process takes an exclusive `flock` on the folder and on the SQLite file. A second instance cannot start. The rescan finds changes that another tool makes, for example `git pull`. The period is the key `storage.volume.rescan_interval`.

In the profile `postgres`, the files and the runs are rows. Any instance serves any request. The edge can send a request to any instance. The poll finds the changes that other instances make.

The relay is how the page and the runner node talk about signatures. In `postgres`, the page can talk to an instance that is not the runner node. So the sign requests and the sealed inputs go through rows. Each row has a MAC with a key that comes from `storage.secret_key`, and each row has a short life. In `volume`, the one process does all the work. The relay stays in memory and never reaches SQLite.

**The key of the store.** `storage.secret_key` is 32 random bytes. All instances of one store use the same key. Pupitre derives three keys from it. One key is for the MAC of the run records. One key is for the tag of the cursors. One key is for the relay rows.

A store made by another key stops the start.

**The schema version.** The store has the schema version 3. A store of an earlier schema stops the start. There is no migration and no import tool for an earlier store.

## The access modes

The access mode is separate from the profile. Each of the four pairs is valid.

- **`open`.** Pupitre asks no question and trusts each request. A reverse proxy guards the page and authenticates each person. An Apply, and a Check that holds hosts, give `403 apply_disabled` unless `runner.allow_apply_in_open_mode` is `true`. With `storage.read_only = false`, a file write stays open to each person that reaches the page.
- **`authzen`.** The edge gives an identity token. Pupitre checks it. Then it asks the PDP of ProcurAuth for a decision on each request. Pupitre is a PEP: a policy enforcement point.

In the mode `authzen`, six actions exist: `file.read`, `file.write`, `run.check`, `run.apply`, `key.read` and `key.write`. With `storage.read_only = true`, the action `file.write` does not exist. The resources form a tree: the service, then the volume, then the inventory, then the playbook. An unknown node and a forbidden node give the same `403`. A grant can set a ceiling `max_hosts` on the number of hosts of a run.

If the PDP is down, Pupitre fails closed with `503 pdp_unavailable`. A write and a run always ask the PDP with no kept answer. A read route can use a kept answer for `access.pdp.cache_ttl`.

Pupitre has no user names and no roles. The edge and the PDP give the identity.

## The path of a run

A run is a Check or an Apply of one pair on selected hosts. The two modes have no order. An Apply needs no Check before it.

1. **The request.** The page sends the inventory, the playbook, the mode, the hosts and the Run variables. For an SSH host, it also sends the public key of the run and the hash of a channel. It sends the vault password sealed, when the pair needs one. It never sends a private key or a passphrase.
2. **The checks.** The server checks the shape of the request and the names and types of the variables. It checks the hosts, the refused files, the SSH users and ports, the key and the seal key. It then checks the host locks and the cap of live runs. A run starts at once, or the server refuses it. A run never waits for a lock or for a free slot.
3. **The record.** The server writes the run record in the store with a MAC. The status is `starting`.
4. **The start.** The runner node takes the run. It copies the files that the run can read into a run folder, writes a manifest with a hash, and makes the effective `ansible.cfg`. It applies the analysis again with its own lists of modules and lookups.
5. **The sandbox.** It starts the broker and the signer. It then starts `ansible-playbook` in the sandbox, with an explicit environment and no key.
6. **The run.** Ansible runs. A callback plugin sends the events of each task. The runner stores the output and the events, after the scrubber removes the secrets that it knows.
7. **The end.** The child ends. The runner writes the status, the hashes and the SSH method of each host. It removes the private folder, the vault password file and the relay rows.

The statuses of a run are `starting`, `running`, `passed`, `failed`, `canceled` and `lost`. A person can stop a run from any tab. The runner sends `SIGTERM`, waits `runner.cancel_grace`, then sends `SIGKILL`. With the cgroup `delegated`, it also kills the cgroup.

### The run copy

The run never reads the live folder. A change of a file after the start has no effect on it. The copy holds the files that the pair uses and the vault files. It holds no refused file, no hidden file, no excluded folder and no file of another inventory. The manifest and its hash show what the run read.

### Host locks and the cap

A run holds its hosts when it is an Apply, or when it is a Check with a task that has `check_mode: false`. A plain Check holds nothing. A run that conflicts with a live run gets `409 host_busy`. The key `runner.max_parallel` is the most live runs. At the cap, a run gets `409 runner_busy`.

### The sandbox

With `runner.sandbox = "landlock"`, the kernel enforces the sandbox of the child. Pupitre needs no root. The sandbox has these parts:

- A Landlock rule set of ABI 6, fully enforced. A right that the kernel cannot enforce stops the step.
- A seccomp filter.
- `no_new_privs`, so `sudo` gives nothing.
- No core file.
- No TCP right. The child cannot open a network connection. It cannot make a Unix socket or a symbolic link.

The child can read a closed list of files and the run copy. It cannot read the store, the configuration or the other runs. The sandbox needs Linux 6.12 or later. It accepts ansible-core 2.19 and 2.20. The sandbox does not control UDP or a Unix socket with a path. [Security model](SECURITY-MODEL.md) tells what this means.

The cgroup `delegated` gives each run its own cgroup with a limit of processes and memory, and it ends each process of a run. The cgroup `none` stops the tree of the child with signals.

### Adoption and the lease

A run survives a restart of Pupitre only when its child survives. At start, the runner node adopts the runs that it owns, when the process is the same. The service manager must not kill the children. See [Operations](OPERATIONS.md).

In the profile `postgres`, one instance holds the runner lease. Each write of the state of a run carries the `generation` of the lease. The store refuses a write with another `generation`. A paused node that wakes after a takeover cannot write. A run of another node becomes `lost` with the reason `node_changed`.

## The page signs

The server holds no private SSH key. The page signs each SSH user authentication. The page holds the key in memory, in a module worker. The key is non-extractable.

```text
ansible-playbook -> ssh -> broker -> SSH connection -> host
 (sandbox, no TCP)    (one socket for each host)  |
                                                signer (public key only)
                                                  |
                                          runner node -> relay -> page
```

1. The child starts `ssh`, `scp` or `sftp`. They connect to a socket of the broker, not to a host.
2. The broker opens the SSH connection. It checks the host key against `runner.known_hosts_file`, by the inventory host name. Another key stops the connection.
3. After the key exchange, the broker needs a signature for the user authentication. It asks the signer.
4. The signer checks the request. It signs nothing itself, because it holds no private key. It sends the request through the relay.
5. The page gets the request. It checks three facts. The run is a live run that the page started. The host is a host that the person approved. The caps hold. It then signs and sends the signature back.
6. The signer checks the signature with the public key. The broker finishes the login.

Each request holds the hash of the key exchange. It is unique for each connection. The page signs one hash one time, and the signer checks each hash one time. The page signs only a user authentication over a hash that a pinned host key signed.

**The page must stay open.** If the page closes or loses the network, new connections wait. After `runner.signer_lost_grace`, the run stops with the reason `signer_lost`. The hosts can be in a half state. A phone can freeze a tab in the background. The page asks for a wake lock to help.

The key can sit in two places. `this browser` keeps an encrypted blob in the browser. `server (encrypted)` keeps an encrypted blob on the server. In both cases, the page encrypts the key before it leaves the page, with Argon2id and AES-256-GCM. The passphrase never leaves the page. The configuration switches each place on or off.

**The vault password.** The page asks for it at each run that needs it. It seals the password with X25519, to the seal key of the runner node. The seal key lives in the memory of the runner node. The password is never stored in clear. It stays sealed for at most `runner.input_ttl` in the profile `postgres`.

**The post-quantum key exchange.** The broker offers `mlkem768x25519-sha256` first. `runner.ssh_kex_policy` sets `prefer` or `require`. Only OpenSSH 9.9 and later hosts have the method. [Operations](OPERATIONS.md) tells the limits.

## The configuration and the logs

One HCL file sets everything. It has a closed schema: an unknown key stops the start. Pupitre reads it one time, at start. [Configuration](CONFIGURATION.md) tells the rules.

Pupitre writes JSON lines on the standard error. A second listener serves `/livez`, `/readyz` and `/metrics`. An OTLP exporter of traces is optional. The page makes no request to another origin and loads no script from a CDN.

## The crates

The Cargo workspace has five crates. The order of dependency is `hclconf`, `pupitre-core`, `pupitre-store`, `pupitre-runner`, then `pupitre`.

| Crate | Content |
| --- | --- |
| `hclconf` | The strict configuration engine |
| `pupitre-core` | The folder model, the readers, the analysis, the edits, the command line of a run, the run record, the manifest and the plan. It has no I/O. |
| `pupitre-store` | The two stores, the MAC of the records and the contract tests |
| `pupitre-runner` | The runner loop, the run copy, the sandbox, the broker, the signer, the relay, the scrubber and the callback plugin |
| `pupitre` | The command line, the configuration table, the access guard, the HTTP server, the page files, the log and the metrics |
