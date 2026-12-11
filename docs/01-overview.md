# Pupitre specification

Version 0.1.3, 2026-12-11. This document uses ASD-STE100 Simplified Technical English.

The key words MUST, MUST NOT, SHOULD and MAY are as RFC 2119 and RFC 8174 define them. This applies when they are in capital letters.

The specification has twelve files in `docs/`:

| File | Part | Content |
|---|---|---|
| `01-overview.md` | 1 Overview | What Pupitre is, the storage profiles, architecture, crates, terms, fixed decisions |
| `02-folder-and-storage.md` | 2 The Ansible folder and the storage | Names, the layout of the folder, the files, the YAML reader, the etag, the two store contracts, the two profiles, the run state |
| `03-access.md` | 3 Access | The modes `open` and `authzen`, the resource tree, the actions, the action document, the options route |
| `04-runs.md` | 4 Runs | Check and Apply, host locks, the run copy, the sandbox, the broker, the signer, the relay, output, the end of a run |
| `05-api.md` | 5 API | The listeners, the common rules, the errors, the route table and the body of each route |
| `06-configuration.md` | 6 Configuration | The file, the blocks, the checks, the contradictions, the command line, the logs, the metrics, the spans |
| `07-security-and-limits.md` | 7 Security and limits | Assets, threats, controls, headers, the limits and what Pupitre does not protect |
| `08-delivery.md` | 8 Delivery | The build, the archive, the CI, the dependencies, the release and the tests |
| `09-safe-subset.md` | 9 The safe subset of Ansible | The analysis, its rules, the forbidden keywords, the refused variables and files |
| `10-plan-and-sources.md` | 10 The plan and the sources of a variable | The helper, the outline, the used files, the Run variables, the sources of a value |
| `11-page-key.md` | 11 The SSH key in the page | The page key, the stored key, the relay loop, the sealed inputs, the page checks |
| `12-page.md` | 12 The page | The tabs, the Run tab, the live run, the terminal, History, Hosts, Details, the Rules page, the rules of the page |

The file `configuration-reference.md` is part of 6.7. The command `pupitre print-reference --format markdown` generates it from the table of keys in the code.

Rules of this document:

- Before 1.0, a version can change the numbers of the paragraphs. The code and the tests cite the numbers, so a change of a number changes them in the same version.
- A cross-reference gives a paragraph number, for example "2.13" or "P 4.3". "P" means the ProcurAuth protocol, version 1.1.
- A code span holds an exact name: a key, a member, a route, a type, a status or a command.
- Each item is a rule. When the code and this document disagree, the document wins, and the code changes.

## 1. Overview

### 1.1 What Pupitre is

Pupitre is a web console in Rust for one Ansible folder. It is one static binary, `pupitre`. The binary serves one web page and an HTTP API, and it holds the command line tools.

Pupitre does these things:

1. It reads an Ansible folder as it is. In the profile `volume`, the folder is on disk. In the profile `postgres`, PostgreSQL stores the same files (1.3).
2. It edits the files in place, one value at a time (2.13). A value goes to its file when the user leaves the field.
3. It starts a Check or an Apply of one playbook on the selected hosts of one inventory (4.2). The two modes have no order and no Save.
4. It shows the command line, the variables with their files and layers, and the Ansible options (4.16, 10.13, 10.17).
5. The page signs each SSH authentication of a run. No private SSH key lives on the server (part 11).
6. History keeps each run with its variables and its options (4.35). The Details tab shows the plan of a run (part 10).

Pupitre has no scheduler. No run starts by itself. Each run starts from one HTTP request.

### 1.2 What Pupitre does not do

- Pupitre has no cron, no schedule, no periodic run and no automatic run after another run.
- Pupitre decides no rollback. The roles do it.
- Pupitre has no login of its own. A reverse proxy guards the page in the mode `open`. ProcurAuth decides in the mode `authzen` (part 3).
- Pupitre has no user management. It has no user names and no roles. The edge and the PDP give the identity of a person (3.4).
- Pupitre runs no code of a playbook outside a sandbox (4.20).
- Pupitre opens no shell on a host outside Ansible. A run makes no network connection except SSH through the broker (4.22).
- Pupitre never keeps a vault password in clear (4.9). It never holds a private SSH key in clear (11.1).
- Pupitre starts a run at once or refuses it. A run never waits for a lock or for a free slot (4.5, 4.6).
- Pupitre does no Git operation. A person moves a folder in or out with the commands of 2.29. The seed of 2.29 fills a new store from a folder, and it never updates a file that the store holds. With `storage.read_only = true`, the instance writes no file (2.32).
- Pupitre serves one volume for each instance (1.3).
- Pupitre makes no request to the internet. It connects only to the PDP, the PostgreSQL server and the OTLP collector. Each of them is in the configuration. It reaches the hosts of a run through the broker.
- Pupitre has no MCP binding. An agent uses the HTTP API like a person (part 3).

### 1.3 The two storage profiles and the two access modes

The configuration file sets two independent choices: the storage profile and the access mode. Each of the four pairs is valid.

| | profile `volume` | profile `postgres` |
|---|---|---|
| mode `open` | One instance. A reverse proxy guards the page. | Two or more instances behind a proxy. A reverse proxy guards the page. |
| mode `authzen` | One instance. ProcurAuth decides. | Two or more instances. ProcurAuth decides. |

- **Profile `volume`.** One instance serves one folder on disk. The run state is in SQLite. The relay of the sign requests is in the memory of the process (2.16, 2.18, 6.18).
- **Profile `postgres`.** PostgreSQL holds the files, their versions and the run state. Two or more instances share the database (2.19, 2.20, 6.19).
- **Every instance serves.** In the profile `postgres`, each instance serves the page and the API. No instance waits idle (4.1).
- **One runner node.** One instance at a time holds the runner lease and starts the runs (2.21, 4.7).
- **The relay in `postgres`.** The sign requests and the sealed inputs go through rows of PostgreSQL with a short life (4.9, 4.24, 7.12).
- **The choice of the profile.** The block `storage.sqlite` selects `volume`. The block `storage.postgres` selects `postgres`. Both blocks, or none, stop the start (6.10).
- **One volume.** An instance serves one volume. The block `storage.volume` appears one time (6.10).
- **The modes.** The mode `open` asks no question. The mode `authzen` checks the identity token and asks the PDP (3.2). The configuration file has no default mode (6.11).

### 1.4 Architecture

```text
 Page: key in memory, signing worker
   |  HTTP
 Edge or proxy (TLS) ------------ PDP (mode authzen only)
   |  HTTP
 Instances: API, PEP, relay, helper (one or more)
   |  SQL
 Store: SQLite (volume) or PostgreSQL (postgres)
   |
 Runner node: runner, signer, broker
   |  child process in the sandbox:
   |    ansible-playbook
   |  SSH
 Hosts
```

The page talks to the edge in HTTP. The page holds the private key in memory, in a worker (11.4). It polls the relay of the run (11.8).

The edge ends TLS and forwards each request to an instance. In the mode `authzen`, the instance asks the PDP about each request (part 3).

An instance reads and writes the files and the run state in the store through the two store contracts (2.11). In the profile `volume`, the store is the folder and SQLite. In the profile `postgres`, it is PostgreSQL.

The runner node reads the run rows of the store and starts each run (4.7). It makes the run copy and starts the child process in the sandbox (4.10, 4.20, 4.21). Each instance runs the helper in a sandbox (10.3).

The child process never opens an SSH connection. The broker of the run opens each connection. The signer checks each sign request and asks the page for the signature through the relay (4.22, 4.23, 4.24).

The broker connects to the hosts through SSH. The hosts see an SSH client that proves its identity with a signature that the page made. The broker offers the post-quantum method first (4.22).

### 1.5 Crates

The Cargo workspace has five crates:

| Crate | Kind | Content |
|---|---|---|
| `hclconf` | library | The strict configuration engine (6.1) |
| `pupitre-core` | library, no I/O | The folder model, the strict JSON reader, the canonical form, the YAML reader, the analysis, the edit splice, the code that makes the command line, the run record, the manifest and its hash, the resolution of the plan |
| `pupitre-store` | library | `FileStore` and `RunStore` for the two profiles (2.11), the MAC of the records, the contract suites (2.31) |
| `pupitre-runner` | library | The runner loop, the run copy, the sandbox, the broker, the signer, the relay, the scrubber, the callback plugin and the helper |
| `pupitre` | binary | The command line, the configuration and its table of keys (6.7), the PEP, the HTTP server, the page files, the log, the metrics and the telemetry |

The dependency order is `hclconf`, `pupitre-core`, `pupitre-store`, `pupitre-runner`, then `pupitre`. No crate depends on a crate after it in this order. Dispatch uses enums, not `dyn` trait objects.

### 1.6 Terms

Each part uses each term as this table defines it. A term in a code span is an exact name. The last column gives the section that defines the term in full.

| Term | Meaning | Section |
|---|---|---|
| instance | One process of `pupitre serve`. | 4.1 |
| runner node | The instance that starts the runs. In the profile `volume`, the one instance. In the profile `postgres`, the instance that holds the runner lease. | 4.1 |
| profile | The storage profile: `volume` or `postgres`. | 1.3, 6.10 |
| volume | The one Ansible folder that an instance serves. Its id is the label of the block `storage.volume`. | 2.1 |
| Ansible folder | The files of the volume: inventories, playbooks, roles, `ansible.cfg`, vars files, templates, vault files. | 2.2 |
| inventory | One folder under the inventories folder of the volume. It holds one hosts file, `group_vars` and `host_vars`. | 2.2 |
| host | An inventory host name (`inventory_hostname`). | 2.1 |
| group | An inventory group. | 10.10 |
| playbook | A YAML file of plays under the playbooks folder of the volume. | 2.2 |
| pair | One inventory and one playbook. The page shows one pair at a time. | 5.10 |
| targeted hosts | The hosts of the inventory that the `hosts:` patterns of the plays of the playbook match. | 10.10 |
| selected hosts | The targeted hosts that the user selects. A run passes them in `--limit`. | 4.3 |
| run | One execution of `ansible-playbook` for a pair and its selected hosts. | 4.2 |
| mode | `check` or `apply`. | 4.2 |
| Check | A run in the mode `check` (`--check --diff`). | 4.2 |
| Apply | A run in the mode `apply`. | 4.2 |
| controller play | A play with `connection: local`. It runs on the runner node, in the sandbox. | 9.7 |
| run request | The body of `POST /api/runs`. | 5.21 |
| run record | The stored description of a run. | 4.35 |
| live run | A run with the status `starting` or `running`. | 4.6 |
| hold | A live run holds a host when its lock keys block other runs. | 4.5 |
| lock key | One of the two keys of a host (name, address) that a hold uses. | 4.5 |
| run copy | The copy of the files that a run reads, made at the start of the run. | 4.10 |
| manifest | The list of the files of the run copy with the size and the SHA-256 of each one. | 4.17 |
| used files | The files that a pair reads for the selected hosts: playbook, roles, task files, templates, vars files, inventory files, `ansible.cfg`, vault files. | 10.11 |
| refused file | A file that fails a rule of 2.7 or of part 9. | 2.7 |
| problem | One finding of the analysis: file, line, rule, title, change. | 9.12 |
| analysis | The checks of part 9 on the files of the volume. | 9.1 |
| Run variable | A variable of the Run tab: from the first play `vars:`, `vars_prompt` or role `argument_specs`. | 10.12 |
| host variable | A variable that the inventory, `group_vars` or `host_vars` give to a host. | 10.13 |
| layer | One place where Ansible reads a value, in the order of Ansible precedence. | 10.13 |
| field write | The write of one value to its file when the user leaves the field. | 2.13 |
| etag | The SHA-256 of the raw bytes of a file. | 2.8 |
| version | One stored earlier state of a file. | 2.15 |
| external change | A change to a file that Pupitre did not make. | 2.17 |
| effective `ansible.cfg` | The `ansible.cfg` of the folder plus the forced options. | 4.12 |
| forced option | An Ansible option that Pupitre sets. The page shows it with a lock. | 4.12 |
| helper | The Python program `pupitre_plan.py` that computes the outline. | 10.3 |
| outline | The plays, groups and steps of a playbook. | 10.8 |
| step | One task of the outline, with its step key. | 10.9 |
| page | The one web page of Pupitre. | 12.1 |
| page key | The SSH private key that the page holds in memory for one run. | 11.1 |
| stored key | A page key that the page encrypted and stored. | 11.5 |
| storage place | `this browser` or `server (encrypted)`. | 11.6 |
| passphrase | The passphrase of a key. It never leaves the page. | 11.4 |
| vault password | The Ansible vault password of one run. | 4.9 |
| sealed inputs | The vault password of a run, sealed in the page to the seal key. | 11.11 |
| seal key | The X25519 key pair that the runner node makes at each start. It lives in memory only. | 4.7 |
| broker | The process that opens every SSH connection of a run. | 4.22 |
| post-quantum method | The SSH key exchange method `mlkem768x25519-sha256`. A recorded session stays secret against a future quantum computer. | 4.22 |
| signer | The process that checks each sign request and gets the signature from the page through the relay. | 4.23 |
| relay | The path of the sign requests and the signatures between the signer and the page. | 4.24 |
| channel | The 32 random bytes that the page that started a run holds. The server keeps only its SHA-256. | 4.24, 11.8 |
| sign request | One request of the signer for one SSH user authentication signature. | 4.23 |
| attached, detached | The state of the relay: a page poll came in the attached window, or not. | 4.24 |
| Pupitre variables | `pupitre_check`, `pupitre_run_id`, `pupitre_render_dir`. | 9.10 |
| PEP | The policy enforcement point: the part of Pupitre that asks and applies the answer. | 3.1 |
| PDP | The policy decision point: the service that answers the questions of the PEP. | 3.5 |
| action | A name that a question to the PDP carries, for example `run.apply`. | 3.9 |
| node | One element of the resource tree: service, volume, inventory or playbook. | 3.7 |
| ceiling | A limit that the PDP gives for an action. The ceiling `max_hosts` limits the hosts of a run. | 3.11 |
| display filter | The rule that shows a person only the parts of the tree that the person can read. | 3.15 |

### 1.7 Fixed decisions

These decisions are part of the product. A change needs a new version of this document.

1. The repository is `ProcurAuth/pupitre`, public, under `MIT OR Apache-2.0`.
2. Both storage profiles, `volume` and `postgres`, are in the version (1.3). Pupitre serves one volume for each instance.
3. Pupitre has no schedule. A person starts each run (1.1).
4. The access mode is `open` or `authzen`. The configuration file has no default for it (3.2).
5. A run has no rule of four eyes. In the mode `authzen`, the answer to `run.apply` alone decides an Apply. In the mode `open`, each person who reaches the page can start a Check. The key `runner.allow_apply_in_open_mode` decides the other runs (3.22).
6. The Details tab never decides a run. It shows the plan and decides nothing (part 10).
7. Pupitre has no Save. A Check and an Apply have no order: an Apply needs no Check before it (4.2).
8. The page signs each SSH authentication. The server holds no private SSH key (11.1).
9. The page asks for the vault password at each run that needs it. The server never keeps it in clear (4.9, 11.11).
10. A refused file blocks Check and Apply for the pairs that use it. It does not block the other pairs (4.4, 9.13).
11. Pupitre forces a list of Ansible options (4.12) and refuses the host variables that override them (9.5).
12. A run is the run of one playbook (4.2). Pupitre has no other kind of run.
13. Pupitre keeps no support for an earlier store. A store of an earlier schema stops the start (2.28).
14. The build and the tests run in Docker. The release is archives of a static glibc binary, with `SHA256SUMS`. No container image is ever pushed (part 8).
