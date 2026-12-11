# Acceptance tests

These tests start the real binary of Pupitre. They run a real `ansible-playbook` in a container against throwaway host containers. Each host container has systemd and `sshd`. The page is a test client that uses the real modules of the page for the key, the seal and the relay. Section 8.12 of the specification describes them.

Both profiles run. The profile `volume` has one instance and SQLite. The profile `postgres` has two equal instances on one PostgreSQL, and a third instance that never runs a child.

## Use

Build the static binary. Then run the script:

```sh
scripts/static.sh --out /tmp/pupitre-bin
tests/ci/acceptance.sh --bin /tmp/pupitre-bin/pupitre --require-server
```

The script runs the unit tests of the harness first. Then it runs the stages. At the end, it checks that no container, network or volume of the run is left. It prints `SKIPPED` when Docker is not available.

| Option | Effect |
|---|---|
| `--bin PATH` | Use this binary. Without it, the script builds one with `scripts/static.sh`. |
| `--require-server` | Fail when `pupitre serve` of the binary is a stub. Without it, the stage `scenarios` is skipped. |
| `--stage STAGE` | Run one stage. The stages are `images`, `configs`, `smoke` and `scenarios`. |
| `--scenario NAME` | Run one scenario, a glob such as `volume.*`, or a group. The groups are `volume`, `postgres`, `seed`, `check-files`, `readonly`, `facts`, `sandbox` and `scan`. |
| `--remove-images` | Remove the local images `pupitre-acc-*` at the end. |

`python3 -I tests/acceptance/run.py --list` lists the scenarios. `run.py --cleanup RUN` removes what a killed run left.

## The stages

1. `images` builds the host image and the runner image. A build never pulls an image when a local copy of the base exists.
2. `configs` runs `check-config` and `print-config` of the binary on both profiles. It also shows that a file with a defect stops the start.
3. `smoke` starts the host containers. It checks that each host key is the pinned key.
4. `scenarios` runs the scenarios. After each scenario, the harness searches for the private key, the passphrase and the vault password. It reads the store, the run folder, the logs and the environment of each process. A secret that it finds fails the scenario.

## The scenarios

| Group | What it proves |
|---|---|
| `volume` | Check, Apply, Stop, a busy host, the cap, the loss of the page, a reload of the page, a restart of Pupitre during a run, each key type, the vault password, a short `LoginGraceTime`, the method of the key exchange, and the page behind a proxy that removes a path prefix. |
| `postgres` | The page on one instance and the runner on another. A takeover during a sign wait. A node that pauses before a start. The end of the TTL. A flood of rows. A wrong MAC. Two Applies on one host. |
| `seed` | The seed of the profile `postgres` from `storage.postgres.seed_path` (2.29). The first start, a restart with no change, an edited file that stays, a deleted file that the seed does not create again, two instances that start at once, and each stop rule. Each scenario has its own database. |
| `check-files` | The command `check-files` (6.33): `ok: N files`, one line for each fault, the byte order, a limit as the last line, the owner rule, the exit codes, and the profile `volume`. |
| `readonly` | `storage.read_only = true` (2.32). A volume that the container mounts with the flag `ro` starts, refuses each edit with `read_only_store`, writes nothing and runs a Check. A read-only store of PostgreSQL stops when it is empty, refuses `import-volume` and allows `export-volume`. |
| `facts` | Each fact of ansible-core and OpenSSH that the specification uses. A test fails when the fact changes. |
| `sandbox` | A real `ansible-playbook` tries the calls that the sandbox refuses. A control run without the sandbox shows that the probes work. |
| `scan` | A control of the search for secrets. It plants a secret in a file, an environment and a command line, and the search finds each one. |

## What is here

| Part | Where |
|---|---|
| The runner script | `run.py` |
| The harness: Docker, the lab, the clients, the search for secrets | `harness/` |
| The scenarios | `scenarios/` |
| The Ansible folder that the instances serve | `ansible/` |
| The images and the probes that run in them | `images/`, `container/` |
| The unit tests of the harness | `unit/` |

The harness uses only the Python standard library. The page client is `harness/page_client.mjs`. It runs in the page image with Node.

## Rules of the harness

- Each resource has the name prefix `pupitre-acc-<run>-` and the label `pupitre-acc.run=<run>`.
- The harness removes only what it made. It never prunes and it never pulls an image.
- The network of a run is internal. The hosts and the instances have no route to the Internet.
- The secrets of the lab are random for each run. The test keys exist only in the temporary folder of the run.
- The harness never pushes an image.
