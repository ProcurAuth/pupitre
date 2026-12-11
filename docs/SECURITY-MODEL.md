# Security model

This page tells what Pupitre protects, what it does not protect and what you must do. It is for the operator. Parts 7 and 11 of the [specification](SPECIFICATION.md) give the full rules. To report a vulnerability, read [SECURITY.md](../SECURITY.md).

Pupitre can run playbooks as root on production hosts. A person with `file.write` decides which code runs. A person with `run.apply` decides when it runs. Treat Pupitre as the most sensitive part of your system.

## What Pupitre protects

| Asset | Where it is |
| --- | --- |
| The power to change the hosts | The run routes, the runner node, and the actions `run.apply` and `file.write`. The files of the folder are code. |
| The code of the runs | The files of the folder and their versions |
| The SSH key of a person | The memory of the page. A stored blob is encrypted with the passphrase of the person. |
| The vault password | The page, then sealed in transit. In the profile `postgres`, a sealed row for at most `runner.input_ttl`. The private folder of a run. |
| The seal key | The memory of the runner node |
| The key of the store | `storage.secret_key`. It gives the MAC of the run records, of the sign requests and of the seal key. |
| The credential of Pupitre at the PDP | `access.pdp.token` |
| The database account | `storage.postgres.password`. It owns the tables of the store. It can write files that run as code, and it can insert run rows. |
| The pinned host keys | `runner.known_hosts_file` |

## The rules for your deployment

A deployment that breaks one of these rules is outside the security model.

1. Only the edge or the proxy reaches the main listener. A network rule must enforce it.
2. Nothing outside the operator network reaches the ops listener. The edge never routes to it.
3. In the mode `open`, a reverse proxy authenticates each person before the main listener. With `storage.read_only = false`, each person that the proxy lets in can write each file, so can change code.
4. The runner node is a dedicated machine or container. Only its operators have a shell on it.
5. The edge gives HTTPS to the page. The page needs a secure context. On plain HTTP, the page key is off.
6. The private folder of a run is on `tmpfs`, outside `/dev/shm`. The configuration file and the key of the store have the mode 0600 or 0400, and they are outside each path that the sandbox reads.
7. Keep the Ansible folder in a Git repository with a review. Pupitre keeps versions but has no rule of review.
8. The database of the profile `postgres` serves only Pupitre. The account of `serve` makes and owns the store. No other account connects to it, except an administrator of PostgreSQL.
9. Only persons who can have root on the hosts get `file.write` on a volume or an inventory. A playbook is code. In the mode `open`, only such persons reach the page.
10. The runner node runs Linux 6.12 or later with Landlock, and `runner.sandbox = "landlock"`. A network rule of the runner node permits only SSH to the hosts and DNS to one resolver.
11. The user of Pupitre has no user manager of systemd and no login session. It is not in the group `docker`. No operator forwards an SSH agent as this user.
12. Use one dedicated SSH key for each scope. Use a key that only the hosts of the selected inventories trust.
13. Each managed machine has its own private host key. Two machines with one host key can receive the connection of each other.
14. In the profile `postgres`, all instances are equal. The edge can send any request to any instance.

## The layers of defence

A file of the folder is code. A person with `file.write` and `run.apply` can run any code in two places. The first place is each host of a run, as the SSH user and as root with `become`. The second place is the runner node, as the user of Pupitre, inside the sandbox. In the mode `open`, with `storage.read_only = false`, each person who reaches the page can write each file.

The layers below limit what the code reaches. The order is the order of a run.

| Layer | What it stops | What passes it |
| --- | --- | --- |
| The lists of modules and lookups in the configuration | A module or lookup that you did not list. A person who writes the folder cannot change the lists. | A listed module used in a bad way. A filter of an installed collection. A role. |
| The analysis and the refused files | The forbidden keywords, the plugin folders and links, and the mistakes that the rules know | A form that the rules do not know. What the code decides at run time. |
| The forced options and the refused connection variables | A change of the plugin paths, the SSH arguments, the host key check and the key file | Code that changes the address of a host at run time |
| The run copy | A change of the files during a run. A read of a live file of the folder. | A file of the runner node that a role reads outside the run copy |
| The sandbox of the child | A read of the store, of the configuration and of the other runs. Each TCP connection. `ptrace`, new privileges and core files. | UDP. The paths that the sandbox permits. A Unix socket with a path. CPU. |
| The broker and the signer | A copy of the key, because the signer holds none. A connection to a host outside the run or after the run. | Two machines with one host key. A defect of the broker with a private host key of the run. |
| The checks of the page | A sign request for a run that the page did not start, for a host that the person did not approve, a replay, or a request above the caps | The page cannot prove which machine answers. A compromised page code. |

## Threats and controls

| Threat | Control | Limit |
| --- | --- | --- |
| A person who reaches the page starts a deploy | The grants of `run.apply`. In the mode `open`, `403 apply_disabled` unless `runner.allow_apply_in_open_mode = true`. | In the mode `open`, the proxy is the only guard. A visitor can still change code, unless `storage.read_only = true`. |
| A person who writes a file makes code run | Only `file.write` has the power. The analysis refuses some forms. Each write makes a version. | There is no rule of four eyes. A person with `file.write` and `run.apply` runs her own code. |
| A typed value makes a role run code | The page and the server refuse the markers `{{`, `{%` and `{#` in a typed value. The server sends values as data in a private file. | This is defence in depth. A value can hide a marker, for example in base64. A role that puts a value in a shell with no quotes is unsafe. |
| A person changes the seed folder or the image | The seed reads the folder with the reader and the checks of `import-volume`. It stops the start on a refused file, a link, a wrong owner or a write bit of the group or the others. It runs no file. | A person who can change the image or the folder can put any file that passes the checks in a new store. A store that already holds the path ignores the file. A seeded file is code when a person starts a run. With `storage.read_only = true`, the instance takes no seed. |
| A person adds a dangerous module | The lists in the configuration. The runner stops a run with a task that uses an unlisted module. | A task can start on a host before the stop. |
| A run reads files that change during the run | The run copy, the manifest and the hash | A role that reads a file of the runner node |
| Two Applies change one host | The host locks. The check and the insert of a run are one transaction. | A plain Check holds no host. |
| A forged run row in the store | The MAC of the run record. The runner refuses a record with a wrong MAC. | The MAC does not tell the age of a state. |
| Code of a run attacks the runner node | The sandbox | The code can send data out with UDP, and it can connect to a Unix socket with a path |
| Code of a run copies the SSH key | The server holds no private key. The child gets no key, no agent and no signature. | None known |
| A run reaches a host of another run | The child has no TCP right. The broker connects only to the hosts of the run, with pinned host keys. | Two machines with one host key |
| Someone records SSH traffic and decrypts it later with a quantum computer | The post-quantum key exchange, with `runner.ssh_kex_policy`. | With `prefer`, a host without the method gets a classical session. The user authentication and the host keys stay classical. |
| A leak of the vault password or of a value | No route gives a vault password or a passphrase. The private folder is on `tmpfs`. The scrubber hides exact values in the output. | The scrubber finds exact values only. A task must use `no_log`. |
| A person reads or plants a stored key | The page encrypts the key before it leaves the page. With `runner.server_key_store = false`, the routes do not exist. | In the mode `open`, each visitor lists and deletes the stored keys. A blob is as strong as its passphrase. |
| The runner node is taken | It holds no private SSH key and no agent. The host keys are pinned. | It reads the files and the vault password of each run, and it makes the connections. Protect it as a key vault. |
| A page of another site uses the browser of a person | The host check, the write guard and the strict policy of the page | None known |
| A grant is revoked | A write and a run ask the PDP with no kept answer. | A read route can use a kept answer for `access.pdp.cache_ttl`. |
| The PDP is down | Pupitre fails closed with `503 pdp_unavailable`. | No write and no run until it answers |
| Pupitre is down | The hosts keep their services. A run in progress continues if its child lives. | No write and no new run until it is up |
| A copy of the database leaks | The stored keys are encrypted in the page. The vault password is sealed. The relay rows hold no secret. | The files and the run output are in clear text. |

## The page key

The page code comes from the server. So a compromised server defeats what the page protects. This is the central limit of the page key.

- **A server that serves a bad page.** The page can steal the key and the passphrase when a person types them. Use a dedicated key for each scope. A key that nobody uses cannot be stolen.
- **A server that controls the API but not the page code.** The page signs only for the live runs that it started, for the hosts that the person approved, and within the caps. The server can still ask signatures for each host that trusts the key, while a page is open and a run is live.
- **A weak passphrase.** A stored blob uses Argon2id and AES-256-GCM. The blob is as strong as its passphrase. An attacker who reads the store can guess the passphrase offline.
- **A script in the page.** The policy of the page is strict. The key and the checks of a sign request are in a module worker. The key is non-extractable. The passphrase is typed in the main thread, so a script can read it.
- **The clipboard, the memory and the swap.** The page prefers a chosen file to a pasted key. It overwrites the raw key bytes after the import, as far as JavaScript permits. It cannot clear the clipboard history.
- **Plain HTTP.** The page has no `crypto.subtle`. It turns the page key off with a message.
- **A closed page.** New connections wait. After `runner.signer_lost_grace`, the run stops. The hosts can be in a half state.
- **The key rules.** `runner.key_require_passphrase` and `runner.key_min_kdf_rounds` are checks of the page only. The server never sees the private key. A page that the server changes can skip them.

## Several instances

In the profile `postgres`, the sign relay and the sealed inputs go through rows of PostgreSQL. The runner node and the instance of the page read them every 200 ms while a run is live.

- The page seals the vault password to the seal key. The sealed blob is bound to the run request. The runner node opens it one time, then deletes the row. A row that nobody opens goes at `runner.input_ttl`.
- Each row has a MAC with a key that comes from `storage.secret_key`. An instance drops a row with a wrong MAC.
- A person who holds `storage.secret_key` and writes the database can ask the page for signatures, within the caps. She can also replace the seal key, and then read the vault password of the next runs.
- Each instance has its own cache of PDP answers. A refusal can lag on another instance for `access.pdp.cache_ttl`, on a read route.
- When the lease moves, the new runner node marks the runs of the old node `lost`. The hosts can be in a half state.

## What Pupitre does not protect

These limits are part of the design. They are not vulnerabilities. Read them before you use Pupitre.

**The power of the writers**

- A person with `file.write` changes what the code does on the hosts. A person with `run.apply` runs it as root with `become`. A stolen account of such a person has the same power. Review the code, not only the grants.
- A role that puts a value in a shell with no quotes can run it. A role that evaluates a value as a template on purpose can also run it.
- The mode `open` has no login. `runner.allow_apply_in_open_mode = false` refuses an Apply and a Check that holds hosts. It does not refuse a write. A plain Check still runs code on the runner node.
- No route can wait for an approval. A grant with `confirm` cannot use that action through the API.

**The analysis and the plan**

- The analysis is incomplete. A filter can decode a text. An installed module or filter can run code. Ansible reads the YAML with another parser than Pupitre. The analysis finds mistakes and slows an attacker, but it does not stop one.
- The helper loads the plugins of ansible-core and of the collections of the runner node. Such a plugin runs as the user of Pupitre at each plan. Review these collections.
- The plan never runs the code. It cannot know what the code decides at run time. A problem of a plan never stops a run.
- The check of the modules at run time stops a run when a task uses an unlisted module. The task can start on a host before the stop.
- Two instances can accept two writes of two files that break a rule together. The next analysis shows the problem.

**The runner node and the sandbox**

- The sandbox needs Landlock of ABI 6 in Linux 6.12 or later. A defect of the kernel can open the sandbox.
- Landlock does not control UDP. A run can send the vault password and its values to an outside host in DNS queries. A network rule of the runner node is the barrier.
- Landlock of ABI 6 does not control `connect` on a Unix socket with a path. A child can connect to each such socket that the user of Pupitre can open. Examples are the system bus of D-Bus and `/dev/log`.
- The child has the user of Pupitre. With `runner.sandbox = "none"`, it can read each file that Pupitre can read.
- The child reads a closed list of files of `/etc`, and `/usr` and `/proc`. In `/proc`, it reads the command lines of the other processes of the user. Give Pupitre a user of its own.
- Runs in parallel share `/dev/shm` while they overlap. Two runs can pass data through it.
- The run hash covers the files of the run copy. It does not cover `ansible-playbook`, its collections or a file of the runner node that a role reads.
- The raw output and the raw difference of a Check stay on the disk of the runner node until the cleanup. They can hold a secret.
- A run survives a restart only when its child survives. Else it becomes `lost`, and the hosts can be in a half state. When the runner node loses the lease or the store, it stops its children. A child that it cannot stop can still run.

**Secrets**

- The scrubber finds exact copies of the vault password, and its JSON and Python `repr` forms. A form such as base64 stays in the output. Ansible decrypts the values of the vault files, and the scrubber does not find them. Use `no_log` in each task that handles a secret.
- The files, the versions, the run records and the run output are in clear text in the store. The vault files keep their values encrypted. A person with `file.write` can write a secret in clear text in a file. Put a secret in a vault file.
- The type of a secret value overwrites its bytes when the program frees it. This is a best effort. Copies in the buffers of a library, in the swap and in a core dump stay. Disable core dumps and swap on the runner node.
- With `storage.postgres.tls_mode = "disable"`, the connection has no TLS. Use `verify-full` for each database that is not on the same host.

**SSH**

- The signer does not bind a signature to one machine. It checks the signature of a pinned host key over the exchange hash, not the machine at the other end. Code of a run can read the private host key of a host of its run with `become`. A defect of the broker then gives the code a signature for each machine that trusts the key.
- The broker finds the host key by the host name. A line in `runner.known_hosts_file` that gives one key to two names joins these names. Remove the lines of a host that you delete. Pupitre does not check the lines.
- The page cannot know which machine answers a sign request. It shows the host name and counts the signatures. This is a display and not a proof.
- While new connections wait in the broker, Ansible can mark a host `unreachable` before `runner.signer_lost_grace` ends. The run then fails for that host before the reason `signer_lost`.

**What is post-quantum, and what is not**

- The SSH session is post-quantum only with the method `mlkem768x25519-sha256`. The host decides too. An `sshd` before OpenSSH 9.9 does not have the method. With `prefer`, such a host gets a classical session, and History shows it. With `require`, it fails with the reason `kex`. The stock `sshd` of Debian 12 and of Ubuntu 24.04 is such a host.
- The user authentication is classical. The page key and the host keys are Ed25519, ECDSA or RSA keys. A forged login needs a quantum computer at the time of the login, not later.
- The seal of the vault password uses X25519. A quantum computer can open a copy of a sealed row later, for example from a backup. The vault password then leaks.
- Pupitre has no TLS on its listeners. The edge decides the TLS key exchange of the page. The TLS clients of Pupitre use `rustls` with the provider `ring`, which has only classical key exchanges.

**The store and the operation**

- A person who writes the store, or restores a copy of it, can change the files. They have no MAC. The code that runs next is the code that this person wrote. She cannot write a run record that runs, because the MAC needs `storage.secret_key`.
- The ops listener has no check of `Host`. Put it on a network that no browser reaches.
- A panic stops the process. A supervisor must restart Pupitre.
- The locks of the folder are a best effort on a network file system. Use a local disk.
- A revoked grant stays active on a read route for `access.pdp.cache_ttl` at most, on each instance.
- The time of an answer can tell a forbidden node from an unknown node.

## Supply chain

- Each direct dependency has an exact version and one line with its reason in `Cargo.toml`.
- The file `deny.toml` permits only the crates.io registry and the ProcurAuth repository. It forbids OpenSSL, native TLS and bundled root certificates.
- The broker uses the crate `ml-kem` of RustCrypto for ML-KEM-768. The crate has no independent audit. The method is hybrid, so a defect of the crate leaves the X25519 part.
- The profile `volume` uses SQLite as vendored C code at a pinned version.
- The page has one third-party script: the vendored Argon2id file of `@noble/hashes`. The CI builds the file again and compares its hash.
- The page loads no script from a CDN and fetches no code at run time. The binary embeds each static file.
- Each CI action is pinned to a full commit SHA.
- Pupitre ships no container image. A release has static binaries and the file `SHA256SUMS`.

## The security headers

Each answer of the main listener has a strict `Content-Security-Policy` with no inline script and no WebAssembly. It also has `X-Content-Type-Options: nosniff`, `X-Frame-Options: DENY`, `Referrer-Policy: same-origin`, `Cross-Origin-Resource-Policy: same-origin`, `Cross-Origin-Opener-Policy: same-origin` and a restrictive `Permissions-Policy`. The server sets no cookie and no `Access-Control-Allow-*` header.

Each `POST`, `PUT`, `PATCH` and `DELETE` passes a write guard. The request must be `same-origin` by `Sec-Fetch-Site` or by `Origin`. A body must have `Content-Type: application/json`.
