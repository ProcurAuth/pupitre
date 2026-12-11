# Pupitre specification, part 8: delivery

This part uses ASD-STE100 Simplified Technical English. Part 1 gives the rules of the document.

## 8. Delivery

### 8.1 The toolchain

- The file `rust-toolchain.toml` fixes the Rust version, the components `rustfmt` and `clippy`, and the targets `x86_64-unknown-linux-gnu` and `aarch64-unknown-linux-gnu`.
- Each crate uses the edition 2024, except `hclconf`. `hclconf` uses the edition 2021, because its one reader of the environment calls `std::env::remove_var`. This function is `unsafe` from the edition 2024.
- Each crate forbids `unsafe` code. Clippy runs with `-D warnings`. The workspace denies `dbg!`, `todo!` and `unimplemented!`.
- The code of the program has no `panic!`, `unwrap` or `expect` on data of a request, a file, a store row or a child. A test can use them.

### 8.2 The build in Docker

Each build and each test runs in Docker. Nothing is installed on the host.

| Script | Role |
|---|---|
| `scripts/cargo.sh <args>` | Run `cargo <args>` in the development image, as the user of the host. The cargo registry and the target folder are named Docker volumes. |
| `scripts/check.sh` | The checks of the CI jobs `rust` and `docs`: format, lint, tests, the ASD-STE100 check, `scripts/check-docs.py` and the tests of `tests/docs` |
| `scripts/static.sh` | The static build of 8.3 |
| `scripts/check-docs.py` | The checks of the documents and of the site: links, site, ste, hygiene, versions and examples |
| `scripts/build-site.py` | The build of the static website in `docs/` from the Markdown files. With `--check`, it changes nothing. |
| `tools/check-examples.sh` | The check that each complete configuration of the documents and of `examples/` passes `check-config` and `print-config` |
| `tools/third-party.sh` | The generation of `THIRD-PARTY-NOTICES.md` from the resolved crates |
| `tools/release-local.sh` | The release from a local machine (8.10) |
| `scripts/docker-env.sh` | The shared settings of the scripts |

The development image comes from `scripts/Dockerfile.dev`. Its base image is pinned by digest. The tag of the image is the start of the SHA-256 of the recipe, so a changed recipe gives a new image. The image is local, and no script pushes it.

The development image also holds the C compiler that builds the SQLite code (8.3).

### 8.3 The static binary

`scripts/static.sh` builds `pupitre` for the gnu target of the architecture of the host, in the image of `scripts/Dockerfile.static`. The target is `x86_64-unknown-linux-gnu` on an amd64 host and `aarch64-unknown-linux-gnu` on an arm64 host. The build uses the flag `-C target-feature=+crt-static`. It never crosses an architecture: an amd64 runner builds amd64, and an arm64 runner builds arm64.

The build compiles the C source of SQLite with the glibc C compiler `gcc` of the build image. The source is vendored in the repository, pinned, and built with fixed options (8.9). The binary holds the SQLite code, so the host needs no SQLite library.

The binary has no dynamic loader and needs no shared library to start. The name lookup of glibc can still load an NSS module and the libc of the host (4.20). The glibc version of the build image sets the minimum kernel. The binary needs no glibc on the host.

The script checks the result. The program headers of the file have no `PT_INTERP` header, `ldd` finds no library, and `pupitre --version` runs. A failure stops the script with a status that is not zero.

`scripts/static.sh --out <dir>` builds the binary in the same way, then copies it to `<dir>/pupitre`. The acceptance tests use this option (8.12).

### 8.4 The archive

`scripts/static.sh --archive <version>` writes `dist/pupitre_<version>_linux_<arch>.tar.gz` and its `.sha256` file. The archive holds one folder `pupitre_<version>_linux_<arch>/` with:

| File | Content |
|---|---|
| `pupitre` | The static binary, mode 0755 |
| `LICENSE-MIT`, `LICENSE-APACHE` | The two licence texts |
| `THIRD-PARTY-NOTICES.md` | The notices of the copied code, of the crates, of the C code of SQLite and of the JavaScript file of the page |
| `README.md` | The README of the repository |

### 8.5 Reproducible builds

Two builds of one commit give the same bytes.

- The script sets `SOURCE_DATE_EPOCH` to the time of the last commit.
- `RUSTFLAGS` holds `-C target-feature=+crt-static`. It also maps the paths of the build machine to fixed paths with two `--remap-path-prefix` flags.
- The C compiler gets fixed options for the SQLite code, with the same map of the paths. The SQLite code takes no date and no time from the build machine.
- The release profile uses one codegen unit, `lto = "fat"`, no debug data and stripped symbols.
- The archive has the files in name order, the time of the last commit, the owner 0 and no gzip time.
- `--archive` builds two times, in two target folders, and compares the two binaries. The SQLite code is in both binaries. A difference stops the script.

### 8.6 Checksums

The release has the file `SHA256SUMS`, with one line for each archive in the form of `sha256sum`. The release workflow makes a release that the public cannot see. It gets its own files again and checks each line before it makes the release public (8.10).

### 8.7 No container image

The project never pushes a container image to a registry. The CI job `no-image` and the first step of the release check the files of `.github` and `scripts`. They fail on a registry login, a push of an image, or the permission `packages: write`. The Dockerfiles of `scripts/` make local build images only.

### 8.8 The CI

Each job is short: seconds to tens of seconds, and rarely more than one minute. The heavy checks run in the nightly workflow or in a local script.

| Workflow | Job | Content |
|---|---|---|
| `ci.yaml` | `no-image` | The check of 8.7, with no Docker |
| `ci.yaml` | `rust` | `scripts/check.sh --rust` |
| `docs.yml` | `docs` | `scripts/check.sh --docs` |
| `nightly.yaml` | `static` | `scripts/static.sh --archive` on amd64 and arm64 |
| `nightly.yaml` | `vendored` | The rebuild of the Argon2id file of the page (8.9) |
| `release.yaml` | `check`, `ci`, `build`, `release` | 8.10 |

Each action is pinned to a full commit SHA with its version in a comment. Each checkout has `persist-credentials: false`. Each workflow has `contents: read`. Only the job `release` has `contents: write`.

### 8.9 Dependencies

The workspace `Cargo.toml` lists each direct dependency with an exact version, `default-features = false` where the crate permits it, and one line with its reason. A new dependency needs a written reason in the same commit. Code of the project is the first choice.

The page loads no file from another origin. The binary fetches nothing at run time, except the connections that the configuration names (1.2).

The ProcurAuth crates `procurauth-pep` and `procurauth-core` are git dependencies of `https://github.com/ProcurAuth/procurauth` at the commit `058563cfbc3536b9b850255d953568ef0a5cabbe`. This is the commit of Hune 0.1.1. A move of the commit needs a decision and a run of the conformance series U.

The other direct dependencies are the dependencies of Hune 0.1.1 at the same versions, except `ring`, `ml-kem`, `curve25519-dalek`, `zeroize`, `rusqlite` and `libsqlite3-sys`. `Cargo.toml` pins `rusqlite` and `libsqlite3-sys` with an exact version.

`ring` is already in the graph through `rustls`. Pupitre uses it directly for HKDF, HMAC and AES-256-GCM (2.22, 2.27, 11.11). `ml-kem` is the ML-KEM-768 code of RustCrypto, in pure Rust, with the licence `Apache-2.0 OR MIT`. The broker uses it only for the method `mlkem768x25519-sha256`: key generation and decapsulation (4.22). `ring` has no ML-KEM, and `deny.toml` forbids `aws-lc` (7.14).

`curve25519-dalek` gives the X25519 of the seal key (11.11) and of the SSH key exchange (4.22), with the licence `BSD-3-Clause`. An X25519 key of `ring` makes one agreement only, and `ring` does not overwrite its secrets. The crate is already in the graph through `procurauth-core`.

`zeroize` 1.9.1 overwrites the secrets of Pupitre when the program frees them (7.13 item 17), with the licence `Apache-2.0 OR MIT`. The crate is already in the graph through `ml-kem` and `curve25519-dalek`.

**SQLite.** The profile `volume` keeps the run state in SQLite. The repository holds the C source of SQLite, with its patch and its compile options. The version of the source is pinned. The build compiles it (8.3). The reproducible-build check covers it (8.5). Its reason is the store of the profile `volume` (2.18).

**The Argon2id file of the page.** The page has one third-party JavaScript file. It is a vendored, pinned build of the Argon2id code of `@noble/hashes`. WebCrypto has no Argon2id, so the page needs this file (11.5). The repository holds a provenance record for it. The record gives:

- the package version;
- the commit of the source;
- the build command, which runs in Docker;
- the SHA-256 of the output.

The CI job `rust` (8.8) compares the SHA-256 of the file in the repository with the record. The nightly job `vendored` builds the file again in Docker and compares its hash with the record. A difference fails the job.

The page uses no other third-party code. The code of `bcrypt_pbkdf` in the page is an own port, with test vectors (11.15).

The broker of 4.22 needs the client side of SSH. These are the transport, the key exchange with the strict mode of OpenSSH, the method `publickey` and the session channels. The code MUST give the exchange hash and the signature of the host to the signer, and take the signature of the signer (4.23).

The client side of SSH is code of the project, with the cryptography of `ring`, and of `ml-kem` for the post-quantum method. The SSH crate `russh` 0.54.5 takes a signature from outside, but it does not give the exchange hash or the signature of the host. The side of the master of `PROTOCOL.mux` is code of the project too. The code runs only in the process of the broker, in the sandbox of the phase `ssh`. The crate `nix` 0.31.3, with the feature `socket` only, gives the option `SO_PEERPIDFD` (4.22), because the workspace has no unsafe code.

The sandbox of 4.20 needs the calls of Landlock and seccomp. The YAML reader of 2.5 uses a crate that gives YAML events, at an exact version, under the strict layer of 2.5. The test `tests/ci/yaml-parity.sh` compares it with the parser of Ansible. Each of these parts is a crate with a written reason in `Cargo.toml`, or code of the project. No crate of these parts has a default feature that reads the environment or the network.

### 8.10 The release

A person starts the workflow `release.yaml` by hand on `main`, with the input `version`.

1. The job `check` checks that `version` has the form `x.y.z`, that `Cargo.toml` has this version, and that `CHANGELOG.md` has a non-empty section `## x.y.z - YYYY-MM-DD`. It checks that the tag `vx.y.z` does not exist, and it runs the check of 8.7.
2. The job `ci` runs `ci.yaml` on the commit.
3. The job `build` runs `scripts/static.sh --archive` on an amd64 runner. With the input `arm64 = true`, it also runs on an arm64 runner. The default of `arm64` is `false`.
4. The job `release` makes `SHA256SUMS` and makes a release that the public cannot see. The notes are the section of the changelog (`tools/changelog-section.sh`). The job gets the files again, checks `SHA256SUMS`, and makes the release public.

A tag moves forward only. After a failed release, the next release uses the next patch version. When the hosted CI cannot run, the same scripts make the archives on a local machine. The notes of such a release tell which checks did not run.

### 8.11 Versions and the changelog

- The versions follow Semantic Versioning. The first release is 0.1.0. Before 1.0, a minor version or a patch version can change a key, a route or a format. The changelog gives each such change on a line that starts with `BREAKING:`.
- From 1.0, a change that breaks compatibility is a major version. A change that a user can see is a minor version. A fix is a patch.
- `CHANGELOG.md` has one section for each version. The section `## Unreleased`, or the section `## x.y.z - Unreleased` for a planned version, holds the changes that wait for a release. The release replaces the word `Unreleased` in the heading with the date (8.10). The groups are Added, Changed, Removed, Fixed, Security and Known limits. A change of a contract adds its line and its test in the same commit.
- `pupitre --version` prints `pupitre <version>` and the licence `MIT OR Apache-2.0`.

### 8.12 Tests

| Area | What the tests prove | Where |
|---|---|---|
| Crate tests | The rules of each paragraph, with the number of the paragraph in the name or the comment of the test | The modules and the `tests/` folder of each crate |
| Configuration | Each rule of part 6 with a small file: each key, each contradiction, `print-config`, `print-reference`. A test compares each row of 6.8 to 6.14 with the table of keys (6.7). | `crates/pupitre/src/config/tests.rs` and `tests/fixtures/config/` |
| Folder reader | The reader of the folder: each refused file, each limit, the path rules (2.7, 2.30) | `crates/pupitre-core/tests/` |
| YAML reader | Each YAML fixture through the reader of 2.5 and through the parser of Ansible in a container. The two trees MUST be equal. | `tests/ci/yaml-parity.sh` |
| Plugin folders | The folder names of rule F6 against the plugin loaders of each supported ansible-core, in a container. The two lists MUST be equal. It also checks that a local task runs in the folder of its playbook. | `tests/ci/plugin-dirs-parity.sh` |
| Value edit | A round trip of one value edit on YAML, INI and `ansible.cfg`, with the re-parse check and each refusal (2.13) | `crates/pupitre-core/tests/` |
| Store contract | The suites of 2.31 on both profiles. The suite of `volume` runs with `cargo test --all-features`. `tests/ci/store-pg.sh` runs the suite of `postgres` on PostgreSQL 15 and 18 in a throwaway container on `127.0.0.1`. | `crates/pupitre-store/tests/`, feature `conformance` |
| Store profiles | The rules of each profile: the layout, the rescan, the external change, the lease, the limits (2.16 to 2.21) | `crates/pupitre-store/tests/` |
| Seed | The cases of the table in 2.31: the first start, the second start, a kept file, a deleted path, two instances, a crash, each stop with its message, the limits, the ignored names and the key with `storage.read_only = true`. The cases of `check-files` | `crates/pupitre-store/tests/`, `crates/pupitre/tests/` and `tests/acceptance/` |
| Read-only store | The cases of the second table of 2.31: each write route in both modes, the action document, the session, the open of a volume, the empty store, the commands and the configuration errors of 6.10 and 6.16. The page cases are in the row Page. | `crates/pupitre-store/tests/`, `crates/pupitre/tests/`, `tests/page/` and `tests/acceptance/` |
| Run records | The MAC of a record, the transitions of 4.36, the pruning, and a record with no valid MAC (2.22, 4.28) | `crates/pupitre-store/tests/` |
| Access | The rules of part 3 with a fake PDP. `tests/conformance/run.sh` runs the series U of the ProcurAuth conformance suite at the commit of 8.9. | `crates/pupitre/tests/access_*.rs` and `tests/conformance/` |
| Server | The routes, the errors, the limits, the start and the ops listener. `server_docs.rs` compares the tables of 3.9, 3.12, 5.4, 5.7 and 7.5 with the code. With `runner.server_key_store = false`, the routes of 5.25 give `404 not_found`, and the action document has no key action. | `crates/pupitre/tests/server_*.rs` |
| Host locks and the cap | The two lock keys, the shared Check, the Check that holds, the refusal at the start and the cap of live runs. The tests also run on two instances that share one database (4.5, 4.6). | `crates/pupitre-store/tests/` and `tests/acceptance/` |
| Run copy and manifest | The bytes and the hash of the run copy and of the manifest, with golden files (4.10, 4.17) | `crates/pupitre-runner/tests/` |
| Command display | The grammar of the command. The Rust code and the page code read the same file of test vectors (4.16). | `crates/pupitre-core/tests/` and `tests/page/` |
| Runner | The scrubber, the events reader, the stop and the adoption with a fake `ProcessControl`. A real Ansible runs in Docker with ansible-core 2.19, 2.20 and 2.21, and checks the callback plugin (4.25, 4.26, 4.31). | `crates/pupitre-runner/tests/` and `crates/pupitre-runner/tests/ansible/run.sh` |
| Facts of ansible-core | Each fact that this specification takes from ansible-core: the workers that call `setsid`, the need of `/dev/shm`, the names of the variables of the connection, the messages of `PROTOCOL.mux`, and the line ends of YAML 1.1. A test fails when a fact changes. | `tests/acceptance/` |
| Sandbox | A real `ansible-playbook` in the sandbox tries to read a file outside the run, to open a TCP connection, to make a socket of MPTCP, SCTP or SMC, and to use the socket of the broker of another run. Each try fails (4.20). | `crates/pupitre-runner/tests/`, `tests/ci/sandbox-real.sh` and `tests/acceptance/` |
| Broker and signer | A real OpenSSH server and client. A session reaches each host of the run and no other host. A process of another run gets no answer. A host key that is not pinned stops the connection (4.22). The runner node gets `KEX` for each key exchange, and the record gets `kex` (4.35). | `crates/pupitre-runner/tests/`, `tests/ci/broker-real.sh` and `tests/ci/cgroup-real.sh` |
| Signer and relay | Each check of the signer refuses its case (4.23). The cases are a host key that is not pinned, a wrong signature of the host and data of another user. They also include a second request for one exchange hash and a page signature that is not valid. The relay messages, and the loss of the page (4.24). The tests measure the time of one sign round trip (7.12). | `crates/pupitre-runner/tests/` |
| Post-quantum key exchange | ML-KEM-768 with the vectors of the NIST ACVP project for FIPS 203: key generation, encapsulation and decapsulation, with a cipher text that is not valid. The vector files have a provenance record: the source, the commit and the SHA-256. An `sshd` of OpenSSH 10.0 in Docker with its default configuration: the record gets `mlkem768x25519-sha256`. An `sshd` with only `curve25519-sha256`: `prefer` records `curve25519-sha256`, and `require` gives the reason `kex` and no sign request. An `sshd` of OpenSSH 9.x: `prefer` records a classical method. A proxy removes `mlkem768x25519-sha256` from the lists of both sides. Then the signature of the host does not verify, and the reason is `host_key`. The signer gets no request (4.22). A proxy that removes it from the list of the host only gives the reason `connect`. | `crates/pupitre-runner/tests/`, `tests/vectors/ml-kem/` and `tests/ci/broker-real.sh` |
| Sealed inputs | The seal round trip from the page to the runner, a wrong AAD, a wrong key id, a swapped blob, a blob that a run opens a second time, and the TTL (4.9, 11.11) | `crates/pupitre-runner/tests/` and `tests/page/` |
| Relay on two instances | The page on one instance and the runner on another. The takeover of the lease during a sign wait, a runner node that pauses before the start of a run (4.8), the end of the TTL, a flood of rows, and a sign request row or a seal key row with a wrong MAC (2.21, 2.25, 7.12). | `tests/acceptance/` |
| Page crypto | Argon2id (RFC 9106), HKDF (RFC 5869), `bcrypt_pbkdf`, the encoding of an SSH signature, the round trip and the tamper of the stored-key format, and the seal round trip from JavaScript to Rust (11.16). A key with the cipher `none` and `runner.key_require_passphrase = true`, and a key with fewer rounds than `runner.key_min_kdf_rounds`, are refused with their messages (11.2). The hash check of the vendored Argon2id file (8.9). | `tests/page/` and `crates/pupitre-core/tests/` |
| Page attacks | A server that asks for a signature for a host that is not approved, or above the caps. Data that is not a user authentication. A replay, a wrong `n` and a reply with no channel. A garbage signature. A downgrade of a stored-key header. Two pollers for one run. A probe of the page for a reference to the key. The headers of 7.5. A key with a huge KDF cost. A vault password that 4.9 refuses as too short. A host that sends a second authentication flow. | `tests/page/` and `tests/acceptance/` |
| Analysis | Each rule of 9.3 on files that it must refuse and files that it must accept, and the parity with ansible-core (9.16) | `crates/pupitre-core/tests/` |
| Plan helper | The helper on fixture playbooks in the sandbox with ansible-core 2.19, 2.20 and 2.21, the step key, the sources of a value and the SSH user (10.25) | `crates/pupitre-runner/tests/plan/run.sh` and `crates/pupitre-core/tests/` |
| Acceptance | A real `ansible-playbook` in a container against a throwaway host container with systemd and SSH. The page is a client with WebCrypto. A Check, an Apply, a stop, a refusal for a busy host, the loss of the page and a restart of Pupitre during a run. The tests search the store, the run folder, the logs and the process variables for the private key and the passphrase, and find none. Both profiles run. | `tests/acceptance/`, started by `tests/ci/acceptance.sh` |
| Page | The behaviour of the page with the fake API: the tabs, the Run tab, the live run, History with its line of the key exchange, Hosts, Details, the Rules page and the keys dialog. The four values of the key stores and key rules of the session (5.8), each value and each pair of the two stores. The layout rules of 12.22 (12.27). The session with `read_only = true` and with `false`: the tag, the New menu, each `Edit` switch, the cells and the toast of `read_only_store`. | `tests/page/` |
| Documents | The rules of ASD-STE100 on each Markdown file, the links, the site, the hygiene, the versions and the examples | `tools/ste_lint.py`, `scripts/check-docs.py` and `tests/docs/` |

The hosted CI runs only the jobs of 8.8. The tests of `postgres`, the acceptance tests and the series U need Docker or a local checkout. The scripts of the sandbox, of the broker and of the YAML parity need Docker too. So do the real scripts of `crates/`.

These scripts run long. A maintainer runs them with the scripts of the table.

The fixtures are synthetic. A test makes a large fixture with a seeded generator, so no large file is in the repository.

Each defect gets a test that fails before the fix. A test is never made weaker to pass.
