# Specification

The specification of Pupitre has twelve parts. Each part is a Markdown file in `docs/`. The specification and the code MUST agree. A difference is a defect. A fix changes the part or the code.

Each part uses ASD-STE100 Simplified Technical English. Before 1.0, a version can change the numbers of the paragraphs. The code and the tests cite the paragraph numbers, so a change of a number changes them in the same version.

## The parts

| Part | File | Content |
| --- | --- | --- |
| [Part 1: Overview](01-overview.md) | `01-overview.md` | What Pupitre is, the storage profiles and the access modes, architecture, crates, terms and fixed decisions |
| [Part 2: The Ansible folder and the storage](02-folder-and-storage.md) | `02-folder-and-storage.md` | Names, the layout of the folder, the files, the YAML reader, the etag, the two store contracts, the two profiles and the run state |
| [Part 3: Access](03-access.md) | `03-access.md` | The modes `open` and `authzen`, the resource tree, the actions, the node of a request, the action document and the options route |
| [Part 4: Runs](04-runs.md) | `04-runs.md` | Check and Apply, host locks, the run copy, the sandbox, the broker, the signer, the relay, output, the end of a run and the run record |
| [Part 5: API](05-api.md) | `05-api.md` | The listeners, the common rules, the errors, the route table and the body of each route |
| [Part 6: Configuration](06-configuration.md) | `06-configuration.md` | The file, the blocks, the checks, the contradictions, the command line, the logs, the metrics and the spans |
| [Part 7: Security and limits](07-security-and-limits.md) | `07-security-and-limits.md` | Assets, threats, controls, headers, the limits and what Pupitre does not protect |
| [Part 8: Delivery](08-delivery.md) | `08-delivery.md` | The build, the archive, the CI, the dependencies, the release, the versions and the tests |
| [Part 9: The safe subset of Ansible](09-safe-subset.md) | `09-safe-subset.md` | The analysis of the files, its rules, the forbidden keywords, the refused variables and the refused files |
| [Part 10: The plan and the sources of a variable](10-plan-and-sources.md) | `10-plan-and-sources.md` | The helper, the outline, the used files, the Run variables and the source of each value |
| [Part 11: The SSH key in the page](11-page-key.md) | `11-page-key.md` | The page key, the stored key, the relay loop of the page, the sealed inputs and the checks of the page |
| [Part 12: The page](12-page.md) | `12-page.md` | The tabs, the Run tab, the live run, the terminal, History, Hosts, Details, the Rules page and the rules of the page |

The [configuration reference](configuration-reference.md) is part of 6.7. The command `pupitre print-reference --format markdown` generates it from the table of keys in the code.

## Key words

The key words MUST, MUST NOT, SHOULD and MAY are as RFC 2119 and RFC 8174 define them, when they are in capital letters.

## Where to start

- To run Pupitre, read the [first guide](GETTING-STARTED.md) and [Operations](OPERATIONS.md).
- To write a configuration file, read [Configuration](CONFIGURATION.md) and part 6.
- To understand the Ansible folder and the storage, read [Architecture](ARCHITECTURE.md) and part 2.
- To understand a run, read part 4.
- To see what a run reads and where each value comes from, read part 10.
- To set the access, read [Access](ACCESS.md) and part 3.
- To review the security, read the [security model](SECURITY-MODEL.md) and part 7.
- To understand how the page signs the SSH connections, read part 11.
- To understand the page, read part 12.
