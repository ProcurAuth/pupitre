# Development

This page tells how to build, test and release Pupitre. Part 8 of the [specification](08-delivery.md) is the authority. Each build and each test runs in Docker. Nothing is installed on the host, except Docker, `git` and `python3` for the scripts of the documents.

## The repository

| Folder | Content |
| --- | --- |
| `crates/hclconf` | The strict HCL engine, a copy of the engine of Hune |
| `crates/pupitre-core` | The folder model and its readers, the safe-subset analysis, the edit of one value, the Ansible options, the plan, the command line of a run, the manifest and the run record. It does no I/O. |
| `crates/pupitre-store` | The traits `FileStore` and `RunStore`, the profile `volume` (a folder and SQLite), the profile `postgres` and the conformance suites |
| `crates/pupitre-runner` | The run copy, the sandbox, the process control, the events, the scrubber, the SSH broker, the signer, the relay and the seal |
| `crates/pupitre` | The command line, the configuration, the access layer, the HTTP server and the embedded page |
| `web` | The page: plain JavaScript modules, CSS and icons, with no framework and no build step |
| `vendor` | The local copy of the SQLite binding `libsqlite3-sys`, with its lock and its patch |
| `docs` | The specification, the guides and the site |
| `examples` | An example deployment for each profile |
| `scripts` | The build, the checks, the static build, the page tests, the site builder and the documents check |
| `tools` | The lint of ASD-STE100, the third-party notices, the catalog of options, the vendored page code and the local release |
| `tests` | The page tests, the acceptance suite, the CI scripts, the fixtures, the vectors and the tests of the documents |

## Build and test

The script `scripts/cargo.sh` runs `cargo` in the development image. The image comes from `scripts/Dockerfile.dev`, and its base image is pinned by digest. The cargo registry and the target folder are named Docker volumes. A worktree has its own target volume, named from its path. A cold build can take 10 to 50 GB in this volume. Check the free disk space before a full build.

```sh
scripts/cargo.sh fmt --all -- --check
scripts/cargo.sh clippy --workspace --all-targets --all-features --locked -- -D warnings
scripts/cargo.sh test -p pupitre-core --locked
scripts/cargo.sh test --workspace --all-features --locked
```

The test with `--all-features` runs the store conformance suite of the profile `volume`. Remove the target volume of a worktree that you do not use again with `docker volume rm`. Never remove a volume of another worktree.

## The checks

| Script | Content |
| --- | --- |
| `scripts/check.sh` | The Rust checks and the checks of the documents |
| `scripts/check.sh --rust` | Format, lint and tests only |
| `scripts/check.sh --docs` | The checks of the documents, the page rules and the generated asset list |
| `python3 -I scripts/check-docs.py` | The links, the site, ASD-STE100, the hygiene and the versions |
| `python3 -I tools/ste_lint.py <file>` | The ASD-STE100 rules on a Markdown file |
| `python3 -I -m unittest discover -s tests/docs` | The tests of the check script and of the local release script |
| `python3 -I tests/page/check_page.py` | The page has no `innerHTML`, no other origin, and lists each file |
| `python3 -I tests/page/gen_assets.py --check` | The list of the page files in `crates/pupitre/src/web_assets.rs` is current |
| `tools/check-examples.sh` | `pupitre check-config` on each complete configuration of the documents and of `examples` |
| `tools/third-party.sh --check` | The file `THIRD-PARTY-NOTICES.md` agrees with the crate graph |
| `tools/check-vendor-lock.sh` | The copy of the SQLite binding agrees with its lock |
| `tests/ci/env-readers.sh` | No code of Pupitre reads the environment, except the engine `hclconf`, `OUT_DIR` in a build script and `PUPITRE_TEST_PG_*` in the store test helper |

Run `python3 -I scripts/check-docs.py links` to run one check of the script. The option `--online` also asks each public URL with an HTTP request. Without it, the script makes no request.

## The tests

The hosted CI runs only short jobs. The scripts below need Docker, run long, or need a local checkout. A maintainer runs them before a release. Most scripts of `tests/ci` that need Docker print `SKIPPED` and exit with 0 when Docker is absent. The scripts `cfg-parity.sh` and `plugin-dirs-parity.sh` exit with 1 instead. Give them `--allow-skip` to get `SKIPPED`.

| Script | Content |
| --- | --- |
| `scripts/page.sh check` | The Node unit tests: the fake API, `tests/page/unit` and `tests/page/keybox` |
| `scripts/page.sh beh <sections>` | The behaviour tests of the page on the fake API. `all` runs each section. |
| `tests/ci/store-pg.sh` | The PostgreSQL tests of the store, the runner and the server, on PostgreSQL 15 and 18 in a throwaway container on `127.0.0.1` |
| `tests/ci/yaml-parity.sh` | The YAML fixtures through the reader of the folder and through the parser of ansible-core, in a container with no network |
| `tests/ci/inventory-parity.sh` | The inventories through the folder model and through `ansible-inventory --list` |
| `tests/ci/cfg-parity.sh` | The forced and permitted options of `ansible.cfg` against ansible-core 2.19, 2.20 and 2.21, in a container with no network |
| `tests/ci/plugin-dirs-parity.sh` | The plugin folder names of rule F6 against the plugin loaders of ansible-core 2.19, 2.20 and 2.21, in a container with no network. It also checks that a local task runs in the folder of its playbook. |
| `tests/ci/sandbox-real.sh` | The sandbox with a real ansible-core, in a container with no seccomp profile of Docker |
| `tests/ci/broker-real.sh` | The SSH broker and the signer against a real OpenSSH server and client |
| `tests/ci/cgroup-real.sh` | The delegated cgroup, in a container with systemd |
| `tests/ci/acceptance.sh` | A real `ansible-playbook` against throwaway host containers, on both profiles |
| `tests/conformance/run.sh` | The series U of the ProcurAuth conformance suite. It needs a local checkout of `ProcurAuth/procurauth` in `PROCURAUTH_DIR`. |
| `crates/pupitre-runner/tests/ansible/run.sh` | The callback plugin of the events with a real ansible-core |
| `crates/pupitre-runner/tests/plan/run.sh` | The plan helper with a real ansible-core |

The scripts `sandbox-real.sh`, `ansible/run.sh` and `plan/run.sh` use the local images `pupitre-plugin-test:core-<version>-<hash>`. The script `yaml-parity.sh` builds them. No script pulls or pushes an image of its own.

The acceptance script builds a static binary with `scripts/static.sh`, unless you give a binary with `--bin`. It makes only local images with the prefix `pupitre-acc-`. The option `--remove-images` removes them at the end.

Each spec rule that a test covers has the number of the paragraph in the name or in the first comment of the test. Never make a test weaker to pass it. Each defect gets a test that fails before the fix.

## Before a release

Run each script of `tests/ci` on the final tree. A script that prints `SKIPPED` tested nothing. Count it as a failure.

```sh
tests/ci/env-readers.sh
tests/ci/yaml-parity.sh
tests/ci/inventory-parity.sh
tests/ci/cfg-parity.sh
tests/ci/plugin-dirs-parity.sh
tests/ci/store-pg.sh --versions "15 18"
tests/ci/sandbox-real.sh
tests/ci/broker-real.sh
tests/ci/cgroup-real.sh
tests/ci/acceptance.sh --require-server --remove-images
```

The plain `cargo test` run ignores the PostgreSQL tests. Only `tests/ci/store-pg.sh` runs them, so its result is part of the gate. The acceptance groups `seed`, `check-files` and `readonly` are also part of the gate. Record the result of each one.

Also run `scripts/check.sh`, `scripts/page.sh check` and `scripts/page.sh beh all`. Build the static binary with `scripts/static.sh`. Make sure that it has no `PT_INTERP` header.

## The page tests

The script `scripts/page.sh image` builds the page image one time. The image holds Node, Chromium and the OpenSSH client. It is local, and no script pushes it. The fake API and its seed are in `tests/page/fake` and `tests/page/seed`. A behaviour section is a file in `tests/page/beh`, and `tests/page/beh/sections.json` lists them.

The command `scripts/page.sh shots` takes screenshots of the page at three widths and two themes. It writes them to `private/page-shots/`. The folder is not in the repository. Use `--base <url>` to test a binary that is already started, instead of the fake API.

A change of a file in `web/` changes the list block of `crates/pupitre/src/web_assets.rs`. Run `python3 -I tests/page/gen_assets.py` and commit the block.

## The documents and the site

The Markdown files in `docs/` and the file `CHANGELOG.md` are the source of the website. The script `scripts/build-site.py` makes the HTML pages from them. The pages use no external request, and they work from `file://`. After you change a Markdown file, make the pages again:

```sh
python3 -I scripts/build-site.py
python3 -I scripts/build-site.py --check
```

The second command changes nothing. It exits with the code 1 when a page differs from its source. The check of the documents runs it.

Write all documents in ASD-STE100 Simplified Technical English. A procedural sentence has 20 words at most. A descriptive sentence has 25 words at most. A paragraph has six sentences at most. The rules are in the guide for contributors: [`CONTRIBUTING.md`](../CONTRIBUTING.md).

The pictures of the site are in `docs/assets`. `scripts/check-docs.py` limits each picture to 250 KB and all pictures of `docs/` to 3 MB.

## The configuration reference

The table of keys in `crates/pupitre/src/config/keys.rs` is the source of the reference. The command `pupitre print-reference --format markdown` generates `docs/configuration-reference.md`. A test compares the file with the output. Do not edit the file by hand.

## Dependencies and vendored code

Each direct dependency has an exact version, `default-features = false` where the crate permits it, and one line with its reason in the workspace `Cargo.toml`. A new dependency needs a written reason in the same commit. Code of the project is the first choice. `deny.toml` lists the permitted licences, the permitted sources and the forbidden crates.

The workspace holds this third-party code:

| Code | Place | How to check it |
| --- | --- | --- |
| The ProcurAuth crates `procurauth-pep` and `procurauth-core` | A git dependency at one full commit | The series U of the conformance suite (`tests/conformance/run.sh`) |
| The SQLite binding `libsqlite3-sys` and the SQLite source | `vendor/libsqlite3-sys`, with `vendor/libsqlite3-sys.patch` and the lock `vendor/libsqlite3-sys.lock.json` | `tools/check-vendor-lock.sh` |
| The Argon2id code of the page | `web/js/vendor/argon2id.js`, with its provenance record | `tools/vendor-argon2/build.sh --check` (needs the network for `npm ci`) |
| The catalog of the Ansible options | `crates/pupitre-core/data/options` | `tools/options/gen.sh --check` |

The file `THIRD-PARTY-NOTICES.md` lists each crate of the graph with its licence text. Make it again with `tools/third-party.sh` after a change of `Cargo.lock`. The script runs `cargo metadata` in Docker, with no network.

## The CI

Each job is short. The heavy checks run in the nightly workflow or in a local script. The workflows are in `.github/workflows`: `ci.yaml`, `docs.yml`, `nightly.yaml` and `release.yaml`. Section 8.8 of the specification lists the jobs. The workflow `ci.yaml` also has the job `no-image`, which fails when a script pushes an image.

## Release

The project publishes static Linux binaries only: one archive for amd64, with a file `SHA256SUMS`. The input `arm64` of the release workflow adds an arm64 archive. Its default is `false`. It never publishes a container image, and no script pushes one. Two builds of one commit give the same bytes.

The binary is a static glibc binary. `scripts/static.sh` builds it for the gnu target of the architecture of the host, with the flag `-C target-feature=+crt-static`. It does not use musl. The binary has no dynamic loader and needs no glibc on the host. The script checks that the file has no `PT_INTERP` header, that `ldd` finds no library, and that `pupitre --version` runs. It never crosses an architecture.

```sh
scripts/static.sh
scripts/static.sh --out <dir>
scripts/static.sh --archive <version>
```

The option `--out` copies the binary to `<dir>/pupitre`. The option `--archive` builds two times in two target folders and compares the two binaries. It then writes `dist/pupitre_<version>_linux_<arch>.tar.gz` and its `.sha256` file. Sections 8.3 to 8.5 of the specification give the details.

A release has these steps:

1. Set the version in `Cargo.toml`, and add the section `## x.y.z - YYYY-MM-DD` to `CHANGELOG.md`.
2. Run `scripts/check.sh` on the commit.
3. Start the workflow `release.yaml` by hand on `main` with the input `version`.

The workflow checks the version and the changelog, then runs `ci.yaml`. It builds the amd64 archive, and the arm64 archive when the input `arm64` is `true`. It makes `SHA256SUMS`. It makes a release that the public cannot see, checks it, and publishes it. A tag moves forward only. After a failed release, the next release uses the next patch version.

When the hosted CI cannot run, the script `tools/release-local.sh` makes the same release from a local machine. It runs `scripts/check.sh`, builds the archive of its architecture with `scripts/static.sh --archive`, and checks the content and the checksum of each archive. It then makes the draft with `gh`, checks it and publishes it. The notes of such a release say that the hosted CI did not run.

```sh
tools/release-local.sh <version> --dry-run
tools/release-local.sh <version>
```

The option `--dry-run` makes each step that needs no network and prints the commands that follow. The option `--arm64` adds the arm64 archive. The default is the amd64 archive only. The option `--partial-gate TEXT` skips `scripts/check.sh`. The text then goes in the notes, and it must say which checks ran and which did not. The script pushes no commit, no tag and no image.

## Versions

The versions follow Semantic Versioning. Before 1.0, a minor version or a patch version can change a key, a route or a format. The changelog gives each such change on a line that starts with `BREAKING:`. A fix is a patch. `CHANGELOG.md` has the section `## Unreleased` and one section for each version, with the groups Added, Changed, Removed, Fixed, Security and Known limits. A change of a contract adds its line and its test in the same commit.
