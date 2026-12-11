<p align="center">
  <a href="https://github.com/ProcurAuth/pupitre/actions/workflows/ci.yaml"><img src="https://github.com/ProcurAuth/pupitre/actions/workflows/ci.yaml/badge.svg" alt="CI"></a>
  <a href="https://github.com/ProcurAuth/pupitre/releases/latest"><img src="https://img.shields.io/github/v/release/ProcurAuth/pupitre?color=4338ca&label=release" alt="Latest release"></a>
  <a href="#licence"><img src="https://img.shields.io/badge/licence-MIT%20OR%20Apache--2.0-lightgrey" alt="Licence: MIT OR Apache-2.0"></a>
  <img src="https://img.shields.io/badge/binary-linux%2C%20static%20glibc-4338ca" alt="Static binary for Linux">
  <img src="https://img.shields.io/badge/runs-Ansible%2C%20check%20and%20apply-0ea5e9" alt="Runs: Ansible, check and apply">
  <img src="https://img.shields.io/badge/config-HCL%2C%20closed%20schema-34d399" alt="Configuration: one HCL file with a closed schema">
</p>

<p align="center">
  <a href="https://procurauth.github.io/pupitre/"><b>Website</b></a> ·
  <a href="#documentation">Docs</a> ·
  <a href="docs/GETTING-STARTED.md">Guide</a> ·
  <a href="docs/CONFIGURATION.md">Configuration</a> ·
  <a href="SECURITY.md">Security</a> ·
  <a href="https://github.com/ProcurAuth/pupitre/releases/latest">Downloads</a>
</p>

# Pupitre

Pupitre is a web console for one Ansible folder. A person edits the values of the folder in the page. A person also starts a Check or an Apply of one playbook on the selected hosts of one inventory, from the same page.

Pupitre reads the Ansible folder as it is. It adds no format of its own. A folder that works with `ansible-playbook` keeps its layout: inventories, `group_vars`, `host_vars`, playbooks, roles and `ansible.cfg`.

**The page signs each SSH login of a run. The server never holds a private SSH key in clear text.** The page keeps the key in memory for one run. The server sees only the public key and the signatures. The page MUST stay open while a run uses SSH.

Pupitre has one static binary and one configuration file. It has no scheduler and no user management. No run starts by itself.

## How it works

A person opens the page and picks a pair: one inventory and one playbook. The page shows four tabs for the pair.

| Tab | What it shows |
| --- | --- |
| Run | The Run variables of the playbook, the Ansible options, the command that a run will start, and the live output of a run. |
| Details | The files that the pair reads, with the line of each value, and the steps of the playbook with the variables that each step reads. |
| History | The finished runs of the pair, with their variables, their options and their output. Each run is a read-only record. |
| Hosts | A table of the variables of each selected host. Each cell names the file and the layer that give the value. |

A value goes to its file when the user leaves the field. There is no Save button. The edit changes one value and keeps the comments and the format of the file.

Check and Apply are two buttons. They have no order: an Apply needs no Check before it. A Check runs `ansible-playbook --check --diff`. An Apply asks for a confirmation first. A run that uses SSH asks for the key in a popup.

```mermaid
flowchart LR
    B([Browser page<br/>holds the SSH key]) --> E[Edge or proxy]
    E --> P
    subgraph S[pupitre: one static binary]
        direction TB
        P[HTTP server and PEP] --> ST[Store]
        P --> R[Runner node]
        R --> SB[Sandbox: ansible-playbook]
        R --> BR[Broker and signer]
    end
    P <-. question and decision .-> D{PDP}
    ST --> F[(Folder and SQLite,<br/>or PostgreSQL)]
    BR -- signature request --> B
    BR --> H([Hosts over SSH])
```

For each SSH login, the broker of the run asks the signer for a signature. The signer asks the page through a relay. The page signs and sends the signature back. The hosts see a normal SSH client.

## What Pupitre does

| Area | What Pupitre does |
| --- | --- |
| Folder | Pupitre reads inventories, `group_vars`, `host_vars`, playbooks, roles, templates and `ansible.cfg`. It edits one value at a time and keeps a history of each file. |
| Safe subset | Pupitre refuses the files that use forms outside a closed subset of Ansible. A refused file blocks Check and Apply for the pairs that use it. The Rules page lists the rules. |
| Runs | A run copies the files that it reads, runs `ansible-playbook` in a sandbox, and stores the output and the events. One lock for each host stops two Applies on one host. |
| Command | The page shows the exact command, with one `-e` block that holds the Run variables. The server starts the same arguments. |
| SSH | The broker of the run opens each SSH connection. The page signs each login. The broker checks the host keys against a file of pinned keys and offers the post-quantum key exchange first. |
| Keys | The page can keep a key in the browser, or on the server, encrypted with a passphrase. The passphrase never leaves the page. |
| Vault | The page asks for the vault password at each run that needs it. It sends the password sealed to the runner node. The server never keeps it in clear. |
| Plan | The server computes the steps, the targeted hosts and the source of each value from the files and from ansible-core. The plan is information. Ansible decides what a run does. |
| Access | The mode `authzen` checks an identity token and asks a PDP. The mode `open` needs a proxy that signs users in. |
| Configuration | One HCL file. A closed schema. A mistake stops the start. `print-config` shows each value and its source. |
| Operation | JSON logs, Prometheus metrics, an OTLP exporter of traces and a second port for the probes. |
| Page | Plain JavaScript, HTML and CSS. No framework, no build step and no request to another origin. |

## The two profiles

The configuration file chooses the storage profile. The access mode is a separate choice. Each of the four pairs is valid.

| | Profile `volume` | Profile `postgres` |
| --- | --- | --- |
| Files | The folder on disk | Rows of PostgreSQL |
| Run state | A SQLite file | PostgreSQL |
| Instances | One | Two or more behind a proxy |
| Runner node | The one instance | The instance that holds the runner lease |
| Move a folder | Use the folder directly | `import-volume` and `export-volume` |
| Fill a new store from a folder | Not needed | The seed of `serve` creates the files that the store never held |
| Keep the files read-only | `storage.read_only = true` | `storage.read_only = true` |

The profile `volume` fits one machine and a Git checkout. The profile `postgres` fits a deployment with high availability. [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) tells how each profile works.

## Install

Pupitre ships as a static binary for Linux on amd64. A release has the amd64 archive and the file `SHA256SUMS`. The release workflow builds an arm64 archive too when its input `arm64` is `true`. **No container image exists.** Pupitre never publishes one.

```sh
VERSION=0.1.2
curl -fsSLO "https://github.com/ProcurAuth/pupitre/releases/download/v${VERSION}/pupitre_${VERSION}_linux_amd64.tar.gz"
curl -fsSLO "https://github.com/ProcurAuth/pupitre/releases/download/v${VERSION}/SHA256SUMS"
sha256sum --check --ignore-missing SHA256SUMS
tar -xzf "pupitre_${VERSION}_linux_amd64.tar.gz"
"pupitre_${VERSION}_linux_amd64/pupitre" --version
```

The last command prints `pupitre 0.1.2` and the licence. The binary needs no library.

The runner node needs these programs and features:

- Linux 6.12 or later with Landlock of ABI 6. A kernel that cannot enforce it stops the start.
- `ansible-playbook` of ansible-core 2.19 or 2.20. With the sandbox `landlock`, ansible-core 2.21 stops the start. With `runner.sandbox = "none"`, ansible-core 2.21 runs, but a `runner.work_dir` longer than 29 bytes can make each run fail (7.8).
- The `ssh` client of OpenSSH 8.9 or later.
- A file of pinned host keys: one line for each host name of the inventory.

The command `pupitre print-reference --format hcl --profile volume` prints a complete configuration file. The folder [examples/volume](examples/volume) has this file and a small Ansible folder. [docs/GETTING-STARTED.md](docs/GETTING-STARTED.md) goes from zero to the first Check.

To build the binary from the source, read [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md).

## Post-quantum SSH

The broker offers the key exchange `mlkem768x25519-sha256` first. It joins ML-KEM-768 and X25519, so a recorded session stays secret against a future quantum computer. The key `runner.ssh_kex_policy` has two values:

- `prefer` offers this method first, then the classical methods. A host without the method gets a classical session.
- `require` offers only this method. A host without it fails with the reason `kex`.

The limits are real. OpenSSH has the method from version 9.9. A host with an older OpenSSH stays classical with `prefer` and fails with `require`. The stock `sshd` of Debian 12 and of Ubuntu 24.04 is such a host. The user authentication and the host keys stay classical. The History tab shows the method of each host of a run.

## The ProcurAuth family

Pupitre is a program of the [ProcurAuth](https://github.com/ProcurAuth) organisation. The organisation holds the open specification and the programs that follow it. The [implementations page](https://procurauth.github.io/procurauth/implementations.html) lists them, with the results of the conformance runs.

<p align="center">
  <img src="https://procurauth.github.io/procurauth/assets/family.svg" alt="The specification defines the protocol, the schemas and the conformance cases. The reference tools read them and test the programs. The portal is a backend, an edge and a PDP. The programs of the family are services that ask the portal." width="90%">
</p>

| Part | Role | Repository | Site |
| --- | --- | --- | --- |
| **procurauth** | The specification and the reference tools | [ProcurAuth/procurauth](https://github.com/ProcurAuth/procurauth) | [procurauth.github.io/procurauth](https://procurauth.github.io/procurauth/) |
| **portal** | Backend, edge and PDP | [ProcurAuth/portal](https://github.com/ProcurAuth/portal) | [procurauth.github.io/portal](https://procurauth.github.io/portal/) |
| **Stowr** | PEP: a browser for S3, Google Cloud Storage and folders | [ProcurAuth/stowr](https://github.com/ProcurAuth/stowr) | [procurauth.github.io/stowr](https://procurauth.github.io/stowr/) |
| **Hune** | PEP: dashboards over ClickHouse, PostgreSQL and MongoDB | [ProcurAuth/hune](https://github.com/ProcurAuth/hune) | [procurauth.github.io/hune](https://procurauth.github.io/hune/) |
| **Pupitre** | PEP: Check and Apply of an Ansible folder | [ProcurAuth/pupitre](https://github.com/ProcurAuth/pupitre) | [procurauth.github.io/pupitre](https://procurauth.github.io/pupitre/) |
| **ClickHouse Dash** | PEP and MCP server: a query console for ClickHouse | Outside this organisation | [Implementations page](https://procurauth.github.io/procurauth/implementations.html#programs) |

To add a program to this list, open an issue in the [specification repository](https://github.com/ProcurAuth/procurauth/issues).

## Documentation

| Page | Content |
| --- | --- |
| [Getting started](docs/GETTING-STARTED.md) | The profile `volume`, from zero to the first Check. |
| [Configuration](docs/CONFIGURATION.md) and [reference](docs/configuration-reference.md) | The rules, the blocks, the keys. The reference comes from the code. |
| [Architecture](docs/ARCHITECTURE.md) | The folder, the two profiles, the runner, the broker and the page. |
| [Access](docs/ACCESS.md) | The modes `open` and `authzen`. |
| [Security model](docs/SECURITY-MODEL.md) | What Pupitre protects, and how. |
| [Operations](docs/OPERATIONS.md) | Start, logs, metrics, the stores, the runner node, upgrade and troubleshooting. |
| [Specification](docs/SPECIFICATION.md) | The twelve parts of the specification. |
| [Development](docs/DEVELOPMENT.md) | The checks, the tests, the dependencies and the release. |
| [Changelog](CHANGELOG.md) | The changes of each version. |

The same pages are on the [website](https://procurauth.github.io/pupitre/). The Markdown files are the source.

## Build and test

The scripts use Docker. Nothing is installed on the host. The toolchain is fixed in `rust-toolchain.toml`.

```sh
scripts/cargo.sh fmt --all -- --check
scripts/cargo.sh clippy --workspace --all-targets --all-features --locked -- -D warnings
scripts/cargo.sh test --workspace --all-features --locked
scripts/static.sh
python3 -I scripts/check-docs.py
```

The script `scripts/check.sh` runs the checks of the CI. The workflows in `.github/workflows` run the same scripts on GitHub. The script `tools/release-local.sh` makes a release from a local machine.

## Security

Do not open a public issue for a vulnerability. Use the [private report](https://github.com/ProcurAuth/pupitre/security/advisories/new). [SECURITY.md](SECURITY.md) tells the supported versions and the response times. The [security model](docs/SECURITY-MODEL.md) tells what Pupitre protects.

## Contribute

Read [`CONTRIBUTING.md`](CONTRIBUTING.md). Open an issue to ask a question or to report a defect. This project follows the [code of conduct](CODE_OF_CONDUCT.md).

## Licence

Pupitre is under the licence `MIT OR Apache-2.0`. You can use it under the terms of either licence. The files [`LICENSE-MIT`](LICENSE-MIT) and [`LICENSE-APACHE`](LICENSE-APACHE) hold the two texts. The third-party code keeps its own licence: see [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
