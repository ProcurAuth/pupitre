# Security policy

This document tells how to report a vulnerability in Pupitre. It also tells what the project covers and what it does not cover. For the design of the protections, read the [security model](docs/SECURITY-MODEL.md) and [section 7](docs/07-security-and-limits.md) of the specification.

## Report a vulnerability

Do not open a public issue for a vulnerability. Use the private reports of GitHub.

1. Open [the page to report a vulnerability](https://github.com/ProcurAuth/pupitre/security/advisories/new).
2. Describe the problem. Name the version, the configuration that you used, and the steps to repeat it.
3. Add a test or a proof of concept if you have one. Remove each real secret and each real host name from it.

Only the maintainers of the repository can read your report. We never ask for an e-mail address or for a secret. If the page is not available, open a public issue with the title "Security contact needed". Write no detail in it. A maintainer then starts a private channel.

## Response times

These times are targets for a project that has no paid staff.

| Step | Target |
| --- | --- |
| We acknowledge your report. | 5 business days |
| We tell you if we accept it as a vulnerability. | 15 business days |
| We publish a fix and an advisory. | 90 days after the report, or sooner |

## Supported versions

| Version | Supported |
| --- | --- |
| The latest release (0.1.x) | Yes |
| The branch `main` | Yes |
| Older releases | No. Update to the latest release. |

## What the project covers

Section 7.3 of the specification lists the threats and the controls. A failure of a control in this list is a vulnerability.

- **The runner.** Pupitre starts only `runner.ansible_playbook`, the helper of the plan and its own commands of 4.36. A way to make it start another program is a vulnerability. So is a value of a file or of a parameter that reaches a command line or a shell. So is a run that reaches a machine with the host key of another host name (4.22).
- **The sandbox.** With `runner.sandbox = "landlock"`, a child that reads a file outside the paths of 4.20 is a vulnerability. So is a TCP connection of the child. So is a read of the configuration file, of the key of the store or of a file of the store (7.8).
- **The broker and the signer.** A session of the broker for a process of another run is a vulnerability. So is a connection to a host that is not a host of the run, and a forward of the broker. So is a signature for an exchange hash that no pinned host key of the run signed (4.22, 4.23).
- **The SSH key.** The server never holds a private SSH key in clear text. A private key in a file of a run, in an argument, in the log or in the stored output is a vulnerability. So is a private key in the environment of the child. So is an answer of the API that gives a passphrase (7.1, 11.5).
- **The access policy.** A bypass of the check of the identity token is a vulnerability. So is a route that skips the question to the PDP, and a decision that Pupitre applies in the wrong way (3.9). So is a plan that shows a value that the subject cannot read (10.24). So is a list cursor that the server accepts after a person forged it or took it from another subject (5.6).
- **The secrets.** A secret value in an answer of the API, in the log, in a metric or in `print-config` is a vulnerability. So is the vault password in the stored output of a run, except the limits of 7.13 item 4.
- **The browser.** A script that runs from a file, a value or a log is a vulnerability. So is a write route that a page of another site can use (7.4, 7.5).
- **The stores.** A read or a write outside the folder of the volume is a vulnerability. So is a path traversal (7.7). So is a run record with no valid MAC that the runner uses (2.22). On `postgres`, so is a change of the column `status` of a run that ended, by the account of `serve` (2.20).
- **The bounded resources.** A managed host that makes the memory of the broker grow with no bound is a vulnerability. So is a host that writes log lines with no bound. So is an entry of `/dev/shm` that stays after each run of its time ended (4.33).
- **The release.** An archive that does not match its checksum, or a binary that is not static, is a defect (7.14).

## What the project does not cover

Section 7.13 of the specification lists these limits. They are part of the design.

- A deployment that does not follow 7.2 of the specification. Examples are the mode `open` with no proxy, and an ops listener that the edge reaches.
- In the mode `open`, a person who reaches the page and writes a file. The mode asks no question, so this person can change the code of a Check. With `runner.allow_apply_in_open_mode = true`, this person has the power of root on the hosts (7.13 items 1 and 9).
- A weakness of a role, a playbook, Ansible, an edge or a PDP. Report it to that project.
- A person with `file.write` and `run.apply`. This pair gives the power of root on the hosts, and the code does what it says inside the limits of the sandbox (7.1, 7.15).
- A form that the analysis of part 9 does not find. The analysis is incomplete. It finds mistakes and slows an attacker, but it does not stop one (7.13 item 29).
- A person who writes the store, or who has the account of `serve` on PostgreSQL (7.13 item 33).
- Data that leaves the sandbox with UDP, and a Unix socket with a path (7.13 items 14 and 25).
- A page that a compromised server serves. The page can steal a key when a person types it (7.11).

## Known limits

Section 7.13 of the specification gives the full list of the limits. Read it before you report a weakness.

## Ignored advisory

The advisory RUSTSEC-2026-0387 concerns the crate `procurauth-core`. It uses `p256` 0.13 on `crypto-bigint` 0.5. Some operations of `crypto-bigint` 0.5 on secret values do not run in constant time. Pupitre uses `p256` only to check ES256 signatures with public keys, and it never signs. `deny.toml` ignores the advisory for this reason, until `procurauth-core` moves to `p256` 0.14.

## Test values

The repository holds test values that protect nothing. They are the self-signed certificates of `tests/fixtures/config/`, with no private key, and the fixed keys of the unit tests. The tests of the access layer also hold throwaway keys: `crates/pupitre/tests/access_data/server.pk8`, the two files of `tests/conformance/keys/` and `tests/conformance/pdp-credential.txt`. No service uses them.
