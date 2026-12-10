# SPDX-License-Identifier: MIT OR Apache-2.0
"""The search of one lab for the secrets that must never leave the page (8.12, 11.16).

The places are the store (the SQLite file and a dump of PostgreSQL), the run folders, the logs, the private folder of the
runner, the environment and the command line of each process of an instance, and the log of each container.
"""

RAW_RUN_FILES = ("output.log", "events.jsonl")


def scan_instance(lab, inst, raw_runs=()) -> list:
    """The findings in one instance. The two raw files of a run in `raw_runs` are skipped (7.13 item 13)."""
    found = []

    def skip(relative: str) -> bool:
        parts = relative.split("/")
        return parts[-1] in RAW_RUN_FILES and any(run in parts for run in raw_runs)

    found += [("%s %s" % (inst.name, f)) for f in lab.secrets.find_in_tree(inst.folder, skip=skip)]
    for label, command in (
        ("private folder", ["sh", "-c", "cat $(find /run/pupitre -type f 2>/dev/null) 2>/dev/null; true"]),
        ("process environments", ["sh", "-c", "cat /proc/[0-9]*/environ 2>/dev/null; true"]),
        ("process command lines", ["sh", "-c", "cat /proc/[0-9]*/cmdline 2>/dev/null; true"]),
    ):
        result = lab.docker.cmd(["exec", inst.container] + command, check=False, text=False)
        found += ["%s %s" % (inst.name, f) for f in lab.secrets.find(label, result.out_bytes)]
    logs = lab.docker.cmd(["logs", inst.container], check=False, text=False)
    found += ["%s %s" % (inst.name, f) for f in lab.secrets.find("container log", logs.out_bytes + logs.err.encode())]
    return found


def scan_postgres(lab) -> list:
    if not lab.pg_ready:
        return []
    return ["postgres %s" % f for f in lab.secrets.find("store dump", lab.pg_dump_data())]


def scan_lab(lab, instances=None, raw_runs=()) -> list:
    """Search each instance of the lab (or the list `instances`) and the database. An empty list is a clean lab."""
    found = []
    for inst in (instances if instances is not None else list(lab.instances.values())):
        found += scan_instance(lab, inst, raw_runs)
    found += scan_postgres(lab)
    return found
