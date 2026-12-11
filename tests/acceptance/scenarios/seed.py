# SPDX-License-Identifier: MIT OR Apache-2.0
"""The scenarios of the seed (2.29), of `check-files` (6.33) and of the read-only store (2.32).

The seed scenarios use their own databases on the PostgreSQL of the lab, so each one starts from an empty store. Each
instance mounts a seed folder with the flag `ro` at `SEED_MOUNT`. The folder is a copy of the Ansible fixture of the lab.
The read-only scenario of the profile `volume` mounts its own copy of the fixture with the flag `ro`.
"""
import json
import os
import shutil
import urllib.parse

from harness import config as cfg
from harness import scan
from harness.lab import SEED_MOUNT, Lab

from .common import Failure, api_code, expect, expect_equal, scenario, wait_for
from .postgres import instances, log_events
from .volume import pb

GROUP = "seed"
CHECK_GROUP = "check-files"
READ_ONLY_GROUP = "readonly"
EDITED = "inventories/lab/group_vars/lab.yml"
HOSTS = "inventories/lab/hosts.yml"
ROOT = "/var/lib/pupitre"
PG_ACCOUNT = "pupitre_owner"
# The fixture has a playbook that calls the lookup `pipe` (the sandbox probe). The seed refuses a file that breaks a rule
# of part 9, so the instances of the seed scenarios list this lookup.
LOOKUPS = {"lookups": ["ansible.builtin.pipe"]}
COUNTS = ("files", "created", "unchanged", "kept", "deleted")


# -- the folders and the databases ----------------------------------------------------------------------------------


def listing(folder: str) -> list:
    """The paths of the regular files of a folder, in the byte order, with no name that starts with a dot."""
    found = []
    for base, dirs, files in os.walk(folder):
        dirs[:] = sorted(d for d in dirs if not d.startswith("."))
        for name in files:
            if not name.startswith("."):
                found.append(os.path.relpath(os.path.join(base, name), folder))
    return sorted(found)


def copy_fixture(ctx, *parts: str) -> str:
    """A copy of the Ansible fixture of the lab, with the modes of the fixture (2.29)."""
    target = ctx.lab.path(*parts)
    shutil.copytree(ctx.lab.path("volume"), target, symlinks=True)
    return target


def make_db(ctx, name: str) -> str:
    """Make an empty database on the PostgreSQL of the lab. The instances of a scenario use it."""
    lab = ctx.lab
    lab.docker.exec(lab.postgres_container, ["psql", "-v", "ON_ERROR_STOP=1", "-U", PG_ACCOUNT, "-d", "pupitre", "-c", "CREATE DATABASE %s" % name])
    return name


def sql(ctx, db: str, statement: str) -> str:
    lab = ctx.lab
    return lab.docker.exec(
        lab.postgres_container,
        ["env", "PGOPTIONS=-c search_path=pg_catalog,pupitre", "psql", "-v", "ON_ERROR_STOP=1", "-U", PG_ACCOUNT, "-d", db, "-At", "-c", statement],
    ).out.strip()


def require_postgres(ctx) -> None:
    """Start PostgreSQL and the two shared instances when they are not up. The scenario skips when no image is local."""
    instances(ctx)


# -- the instances --------------------------------------------------------------------------------------------------


def seed_instance(ctx, name: str, db: str, folder: str, seed_path: str = SEED_MOUNT, **more):
    """An instance of the profile `postgres` that seeds from `folder`. It never runs a child."""
    storage = {"database": db}
    if seed_path:
        storage["seed_path"] = seed_path
    storage.update(more.pop("storage", {}))
    more.setdefault("playbooks", LOOKUPS)
    return ctx.lab.make_instance(name, "postgres", execute=False, storage=storage, seed_dir=folder, **more)


def discard(ctx, inst) -> list:
    """Remove the container of an instance. Return what the search for secrets found in it."""
    lab = ctx.lab
    found = []
    try:
        if inst.alive():
            inst.kill("TERM")
        found = scan.scan_instance(lab, inst)
    finally:
        lab.docker.cmd(["rm", "--force", "--volumes", inst.container], check=False)
        lab.instances.pop(inst.name, None)
    return found


class Seeded:
    """The context manager of an instance that a scenario makes. It removes the container at the end."""

    def __init__(self, ctx, name: str, db: str, folder: str, **more) -> None:
        self.ctx = ctx
        self.inst = seed_instance(ctx, name, db, folder, **more)

    def __enter__(self):
        return self.inst

    def __exit__(self, kind, _value, _trace) -> bool:
        found = discard(self.ctx, self.inst)
        if kind is None and found:
            raise Failure("secrets found in %s: %s" % (self.inst.name, found))
        return False


def start_ready(inst) -> None:
    inst.start()
    inst.wait_ready()


def restart_ready(inst) -> None:
    inst.kill("TERM")
    start_ready(inst)


def seed_events(inst) -> list:
    return log_events(inst, "store.seed.done")


def counts(event: dict) -> dict:
    return {key: event.get(key) for key in COUNTS}


def read_text(inst, path: str) -> str:
    return inst.client().call("GET", "/api/files?path=" + urllib.parse.quote(path, safe="/")).json()["text"]


def stopped_with(inst, offset: int, timeout: float = 60.0) -> str:
    """Wait until the process ends. Return what it wrote to the log after `offset`."""
    wait_for(lambda: not inst.alive(), timeout, "the end of the process of %s" % inst.name)
    return inst.log_text()[offset:]


# -- the seed -------------------------------------------------------------------------------------------------------


@scenario("seed.first_start", GROUP)
def first_start(ctx):
    """The first start on an empty database creates each file once and writes `store.seed.done` (2.29, 6.30)."""
    require_postgres(ctx)
    folder = copy_fixture(ctx, "seed", "first")
    names = listing(folder)
    db = make_db(ctx, "seed_first")
    with Seeded(ctx, "sd1", db, folder) as inst:
        start_ready(inst)
        events = seed_events(inst)
        expect_equal(len(events), 1, "the events store.seed.done")
        event = events[0]
        expect_equal(counts(event), {"files": len(names), "created": len(names), "unchanged": 0, "kept": 0, "deleted": 0}, "the counts of the first start")
        expect_equal((event["path"], event["kept_paths"]), (SEED_MOUNT, []), "the path and the kept paths")
        expect(isinstance(event["duration_ms"], int) and event["duration_ms"] >= 0, "duration_ms is a number")
        expect_equal(sql(ctx, db, "SELECT count(*) FROM files WHERE bytes IS NOT NULL"), str(len(names)), "the files of the store")
        expect_equal(sql(ctx, db, "SELECT count(*) FROM file_versions"), str(len(names)), "one version for each file")
        with open(os.path.join(folder, HOSTS), encoding="utf-8") as handle:
            expect_equal(read_text(inst, HOSTS), handle.read(), "the text that the API gives is the text of the folder")


@scenario("seed.restart_no_change", GROUP)
def restart_no_change(ctx):
    """A restart with the same folder writes nothing: each file is `unchanged` and no version is added (2.29)."""
    require_postgres(ctx)
    folder = copy_fixture(ctx, "seed", "restart")
    names = listing(folder)
    db = make_db(ctx, "seed_restart")
    with Seeded(ctx, "sd2", db, folder) as inst:
        start_ready(inst)
        before = sql(ctx, db, "SELECT count(*), max(change_seq) FROM files")
        restart_ready(inst)
        events = seed_events(inst)
        expect_equal(len(events), 2, "one event for each start")
        expect_equal(counts(events[1]), {"files": len(names), "created": 0, "unchanged": len(names), "kept": 0, "deleted": 0}, "the counts of the restart")
        expect_equal(sql(ctx, db, "SELECT count(*), max(change_seq) FROM files"), before, "the files table does not change")
        expect_equal(sql(ctx, db, "SELECT count(*) FROM file_versions"), str(len(names)), "no version is added")


@scenario("seed.edited_file_kept", GROUP)
def edited_file_kept(ctx):
    """A file that a person edited is `kept` at the next start: the seed never overwrites it (2.29)."""
    require_postgres(ctx)
    folder = copy_fixture(ctx, "seed", "edited")
    names = listing(folder)
    db = make_db(ctx, "seed_edited")
    with Seeded(ctx, "sd3", db, folder) as inst:
        start_ready(inst)
        client = inst.client()
        query = "/api/files?path=" + urllib.parse.quote(EDITED, safe="/")
        document = client.call("GET", query).json()
        edited = document["text"] + "seed_acceptance_note: edited\n"
        client.call("PUT", query, body={"text": edited}, headers={"If-Match": '"%s"' % document["etag"]})
        restart_ready(inst)
        event = seed_events(inst)[-1]
        expect_equal(counts(event), {"files": len(names), "created": 0, "unchanged": len(names) - 1, "kept": 1, "deleted": 0}, "the counts after an edit")
        expect_equal(event["kept_paths"], [EDITED], "kept_paths names the edited file")
        expect_equal(read_text(inst, EDITED), edited, "the edit is still in the store")


@scenario("seed.deleted_not_recreated", GROUP)
def deleted_not_recreated(ctx):
    """A path whose head version is `delete` is counted as `deleted` and the seed does not create it again (2.29)."""
    require_postgres(ctx)
    folder = copy_fixture(ctx, "seed", "deleted")
    names = listing(folder)
    db = make_db(ctx, "seed_deleted")
    with Seeded(ctx, "sd4", db, folder) as inst:
        start_ready(inst)
        inst.kill("TERM")
        # No route of the API deletes a file. The statement makes the head version that a delete writes (2.15).
        sql(
            ctx, db,
            "UPDATE files SET bytes = NULL, etag = NULL, version = version + 1, change_seq = nextval('pupitre_change_seq'), updated_at = now() "
            "WHERE volume = 'lab' AND path = '%s'; "
            "INSERT INTO file_versions (volume, path, version, kind, bytes, etag, saved_at) "
            "SELECT volume, path, version, 'delete', NULL, NULL, now() FROM files WHERE volume = 'lab' AND path = '%s'" % (EDITED, EDITED),
        )
        start_ready(inst)
        event = seed_events(inst)[-1]
        expect_equal(counts(event), {"files": len(names), "created": 0, "unchanged": len(names) - 1, "kept": 0, "deleted": 1}, "the counts after a delete")
        expect_equal(sql(ctx, db, "SELECT count(*) FROM files WHERE bytes IS NULL"), "1", "the deleted file has no bytes")
        status, code, _ = api_code(lambda: read_text(inst, EDITED))
        expect_equal(status, 404, "a read of the deleted file")


@scenario("seed.two_instances", GROUP)
def two_instances(ctx):
    """Two instances start at once on an empty database: each file is created one time and each start succeeds (2.29)."""
    require_postgres(ctx)
    folder = copy_fixture(ctx, "seed", "two")
    names = listing(folder)
    db = make_db(ctx, "seed_two")
    with Seeded(ctx, "sd5", db, folder) as first, Seeded(ctx, "sd6", db, folder) as second:
        first.start()
        second.start()
        first.wait_ready()
        second.wait_ready()
        found = [seed_events(first)[-1], seed_events(second)[-1]]
        expect_equal(sum(e["created"] for e in found), len(names), "each file is created by one instance only: %r" % [counts(e) for e in found])
        for event in found:
            expect_equal((event["files"], event["kept"], event["deleted"]), (len(names), 0, 0), "the counts of an instance")
            expect_equal(event["created"] + event["unchanged"], len(names), "created and unchanged make the files")
        expect_equal(sql(ctx, db, "SELECT count(*) FROM files"), str(len(names)), "the files of the store")
        expect_equal(sql(ctx, db, "SELECT count(*) FROM file_versions"), str(len(names)), "one version for each file")


# -- the folders that the seed refuses ------------------------------------------------------------------------------


def make_cases(ctx) -> dict:
    """The seed folders of the refusals. Each case has a folder below one parent. The parent is mounted at `SEED_MOUNT`."""
    parent = ctx.lab.path("seed", "cases")
    os.makedirs(parent)

    def fresh(name: str) -> str:
        return copy_fixture(ctx, "seed", "cases", name)

    def write(base: str, path: str, text: str) -> None:
        target = os.path.join(base, path)
        os.makedirs(os.path.dirname(target), exist_ok=True)
        with open(target, "w", encoding="utf-8") as handle:
            handle.write(text)

    fresh("good")
    with open(os.path.join(parent, "plainfile"), "w", encoding="utf-8") as handle:
        handle.write("x\n")
    os.symlink("good", os.path.join(parent, "linkroot"))
    os.makedirs(os.path.join(parent, "empty", "inventories"))
    os.symlink("hosts.yml", os.path.join(fresh("symlink"), "inventories", "lab", "link.yml"))
    base = fresh("hardlink")
    os.link(os.path.join(base, HOSTS), os.path.join(base, "copy.yml"))
    mode = fresh("mode")
    write(fresh("badname"), "a\nb.yml", "a: 1\n")
    write(fresh("badyaml"), "inventories/lab/group_vars/bad.yml", "a: [\n")
    fresh("toolarge")
    fresh("toomany")
    multi = fresh("multi")
    os.symlink("hosts.yml", os.path.join(multi, "inventories", "lab", "link.yml"))
    os.link(os.path.join(multi, HOSTS), os.path.join(multi, "copy.yml"))
    write(multi, "inventories/lab/group_vars/bad.yml", "a: [\n")
    write(
        fresh("arule"), "playbooks/env.yml",
        "---\n- hosts: all\n  gather_facts: false\n  tasks:\n    - name: Read a variable\n      ansible.builtin.debug:\n"
        "        msg: \"{{ lookup('ansible.builtin.env', 'HOME') }}\"\n",
    )
    # The umask of the host user can give the mode 0775. The seed refuses it, so remove it, then make the two refusals.
    Lab._remove_group_other_write(parent)
    os.chmod(os.path.join(mode, "inventories"), 0o775)
    os.chmod(os.path.join(multi, "playbooks"), 0o775)
    # The name of each case, the limits that the file sets, and the text that the fault holds.
    return {
        "absent": ({}, 'expected a folder, found nothing (path "%s/absent")' % SEED_MOUNT),
        "plainfile": ({}, "expected a folder, found a file"),
        "linkroot": ({}, "expected a folder, found a symbolic link"),
        "empty": ({}, "expected at least one regular file, found none"),
        "symlink": ({}, 'expected a regular file, found a symbolic link (F1) (path "inventories/lab/link.yml")'),
        "hardlink": ({}, "found a file with 2 links (F1)"),
        "mode": ({}, "the mode 0775"),
        "badname": ({}, '(F4) (path "a\\nb.yml")'),
        "badyaml": ({}, "rule F5"),
        "arule": ({}, "rule A6"),
        "toolarge": ({"max_file_bytes": 1024}, "limits.max_file_bytes"),
        "toomany": ({"max_volume_files": 3}, "limits.max_volume_files"),
    }


def case_instance(ctx):
    """The instance that the refusal scenarios share. It is made one time, with the seed folders and a database that stays empty."""
    found = getattr(ctx, "seed_cases", None)
    if found is None:
        require_postgres(ctx)
        cases = make_cases(ctx)
        db = make_db(ctx, "seed_cases")
        inst = seed_instance(ctx, "sdc", db, ctx.lab.path("seed", "cases"))
        found = ctx.seed_cases = (inst, cases, db)
    return found


def use_case(inst, name: str, limits: dict) -> None:
    inst.write_config(storage={"database": inst.options["storage"]["database"], "seed_path": "%s/%s" % (SEED_MOUNT, name)}, limits=limits or None)


@scenario("seed.stop_rules", GROUP)
def stop_rules(ctx):
    """Each stop rule of the seed ends the start with `storage.postgres.seed_path`, the cause and the path, and opens no store (2.29, 6.15)."""
    inst, cases, db = case_instance(ctx)
    for name, (limits, text) in cases.items():
        use_case(inst, name, limits)
        offset = len(inst.log_text())
        inst.start()
        written = stopped_with(inst, offset)
        lines = [line for line in written.splitlines() if "storage.postgres.seed_path" in line]
        expect(lines, "%s: the log has no line with storage.postgres.seed_path:\n%s" % (name, written[-1500:]))
        expect(text in lines[-1], "%s: expected %r in %r" % (name, text, lines[-1]))
        expect(not any(e.get("event") == "store.seed.done" for e in log_events_after(inst, offset)), "%s: no seed result" % name)
    expect_equal(sql(ctx, db, "SELECT coalesce(to_regclass('pupitre.files')::text, '')"), "", "a stop of the folder comes before the first store")


def log_events_after(inst, offset: int) -> list:
    found = []
    for line in inst.log_text()[offset:].splitlines():
        try:
            found.append(json.loads(line))
        except ValueError:
            continue
    return found


# -- check-files ----------------------------------------------------------------------------------------------------


def check_files(inst, user: str = None):
    """Run `check-files` in the container of an instance. The result has `code`, `out` and `err`."""
    command = ["/opt/pupitre/pupitre", "check-files", "--config", cfg.CONFIG_PATH]
    return inst.exec(command, check=False, user=user) if user else inst.exec(command, check=False)


def fault_lines(result) -> list:
    return [line for line in result.err.splitlines() if not line.startswith("warning: ")]


@scenario("check-files.seed_folders", CHECK_GROUP)
def check_files_seed(ctx):
    """`check-files` prints `ok: N files` for a good seed folder and one line for each fault of a bad one, with exit code 1 (6.33)."""
    inst, cases, _db = case_instance(ctx)
    count = len(listing(ctx.lab.path("seed", "cases", "good")))
    use_case(inst, "good", {})
    good = check_files(inst)
    expect_equal((good.code, good.out.strip()), (0, "ok: %d files" % count), "a good folder: %s" % good.err)
    for name, (limits, text) in cases.items():
        use_case(inst, name, limits)
        result = check_files(inst)
        expect_equal(result.code, 1, "%s: the exit code (%s)" % (name, result.err))
        expect(any(text in line for line in fault_lines(result)), "%s: expected %r in %r" % (name, text, fault_lines(result)))
        expect(all(line.startswith("storage.postgres.seed_path: ") for line in fault_lines(result)), "%s: each line names the key: %r" % (name, fault_lines(result)))
    use_case(inst, "good", {})


@scenario("check-files.collects_faults", CHECK_GROUP)
def check_files_collects(ctx):
    """`check-files` goes on after a fault: a folder with four faults gives four lines in the byte order of the paths (6.33)."""
    inst, _cases, _db = case_instance(ctx)
    use_case(inst, "multi", {})
    lines = fault_lines(check_files(inst))
    paths = [line.rsplit('(path "', 1)[1] for line in lines]
    expect(len(lines) >= 4, "four faults at least: %r" % lines)
    expect_equal(paths, sorted(paths), "the lines are in the byte order of the paths")
    for needle in ("link.yml", "copy.yml", "bad.yml", "playbooks"):
        expect(any(needle in line for line in lines), "a line for %s: %r" % (needle, lines))
    use_case(inst, "toomany", {"max_volume_files": 3})
    limit = fault_lines(check_files(inst))
    expect("limits.max_volume_files" in limit[-1], "a limit fault is the last line: %r" % limit)
    use_case(inst, "good", {})


@scenario("check-files.owner_rule", CHECK_GROUP)
def check_files_owner(ctx):
    """A user who does not own the folder gets the owner fault: only the user of the command and root may own it (2.29, 6.33)."""
    inst, _cases, _db = case_instance(ctx)
    use_case(inst, "good", {})
    result = check_files(inst, user="4242:4242")
    expect_equal(result.code, 1, "the exit code of another user (%s)" % result.err)
    expect(any("found the owner %d" % ctx.lab.uid in line for line in fault_lines(result)), "the owner is in the fault: %r" % fault_lines(result))


@scenario("check-files.usage", CHECK_GROUP)
def check_files_usage(ctx):
    """`check-files` with no `--config` gives the usage text and exit code 2 (6.26, 6.33)."""
    inst, _cases, _db = case_instance(ctx)
    result = inst.exec(["/opt/pupitre/pupitre", "check-files"], check=False)
    expect_equal(result.code, 2, "the exit code")
    expect("check-files --config" in result.err, "the usage names the command: %r" % result.err[:200])


@scenario("check-files.volume_profile", CHECK_GROUP)
def check_files_volume(ctx):
    """With the profile `volume`, `check-files` reads the folder while `serve` holds it, reports a refused file, and writes nothing (6.33)."""
    inst = ctx.volume()
    folder = ctx.lab.path("volume")
    before = tree_state(folder)
    # The probe playbook of the sandbox calls a lookup that `playbooks.lookups` does not list: `serve` refuses the file
    # and goes on, and the command reports it as a fault.
    refused = check_files(inst)
    expect_equal(refused.code, 1, "the exit code with a refused file (%s)" % refused.err)
    lines = fault_lines(refused)
    expect_equal(len(lines), 1, "one line for the one refused file: %r" % lines)
    expect(lines[0].startswith("storage.volume.path: ") and "(rule A6, line 50)" in lines[0] and lines[0].endswith('(path "playbooks/sandbox/probe.yml")'), "the line of the refused file: %r" % lines)
    expect_equal(refused.out, "", "no ok line")
    prior = inst.options.get("playbooks")
    try:
        inst.write_config(playbooks=LOOKUPS)
        good = check_files(inst)
    finally:
        inst.write_config(playbooks=prior)
    expect_equal((good.code, good.out.strip()), (0, "ok: %d files" % len(listing(folder))), "the exit code and the count with the lookup listed (%s)" % good.err)
    expect_equal(tree_state(folder), before, "the folder does not change")


# -- the read-only store --------------------------------------------------------------------------------------------


def tree_state(folder: str) -> list:
    """The names, sizes and times of each entry of a folder: a write of any kind changes the list."""
    state = []
    for base, dirs, files in os.walk(folder):
        dirs.sort()
        for name in sorted(dirs + files):
            info = os.lstat(os.path.join(base, name))
            state.append((os.path.relpath(os.path.join(base, name), folder), info.st_size, info.st_mtime_ns, info.st_mode))
    return state


@scenario("readonly.volume", READ_ONLY_GROUP)
def read_only_volume(ctx):
    """A volume that the container mounts with the flag `ro` starts, refuses each edit, writes nothing and runs a Check (2.32)."""
    lab = ctx.lab
    ctx.hosts()
    folder = copy_fixture(ctx, "volume-ro")
    before = tree_state(folder)
    inst = lab.make_instance("vro", "volume", execute=True, read_only=True, volume_dir=folder, volume_ro=True)
    inst.start()
    inst.wait_ready()
    client = inst.client()
    session = client.session()
    expect_equal(session.get("read_only"), True, "the session says read_only")
    document = client.call("GET", "/api/files?path=" + urllib.parse.quote(HOSTS, safe="/")).json()
    for method, path, body, headers in (
        ("PUT", "/api/files?path=" + urllib.parse.quote(HOSTS, safe="/"), {"text": document["text"] + "# edit\n"}, {"If-Match": '"%s"' % document["etag"]}),
        ("PATCH", "/api/files?path=" + urllib.parse.quote(HOSTS, safe="/"), {"target": {"yaml": ["all", "children", "lab", "hosts", "host-a", "ansible_host"]}, "value": "other.hosts.example.invalid", "expected": "host-a.hosts.example.invalid"}, {}),
        ("POST", "/api/files", {"files": [{"path": "inventories/lab/new.yml", "text": "a: 1\n"}]}, {}),
    ):
        status, code, _ = api_code(lambda: client.call(method, path, body=body, headers=headers))
        expect_equal((status, code), (403, "read_only_store"), "%s /api/files with a read-only store" % method)
    started = ctx.page().start(inst, pb("status"), "check", ["host-a"])
    record = inst.client().wait_run(started.id, timeout=150)
    expect_equal((record["status"], record.get("reason")), ("passed", None), "a Check with a read-only store")
    inst.kill("TERM")
    expect_equal(tree_state(folder), before, "the read-only folder is as it was")
    found = discard(ctx, inst)
    expect(not found, "secrets found: %s" % found)


@scenario("readonly.postgres", READ_ONLY_GROUP)
def read_only_postgres(ctx):
    """A read-only store stops on an empty database, then serves a seeded one. `import-volume` refuses it and `export-volume` works (2.32, 6.27)."""
    require_postgres(ctx)
    folder = copy_fixture(ctx, "seed", "readonly")
    names = listing(folder)
    db = make_db(ctx, "seed_readonly")
    with Seeded(ctx, "sd7", db, folder, seed_path=None, read_only=True) as inst:
        offset = len(inst.log_text())
        inst.start()
        written = stopped_with(inst, offset)
        expect("storage.postgres is a read-only store and holds no file" in written, "the stop of an empty read-only store:\n%s" % written[-1000:])
        # Fill the store with a writable instance. It stays below, and the read-only one reads the same database.
        with Seeded(ctx, "sd8", db, folder) as writer:
            start_ready(writer)
            writer.kill("TERM")
        inst.start()
        inst.wait_ready()
        expect_equal(read_text(inst, HOSTS) != "", True, "a read-only store reads a file")
        client = inst.client()
        status, code, _ = api_code(lambda: client.call("PUT", "/api/files?path=" + urllib.parse.quote(HOSTS, safe="/"), body={"text": "a: 1\n"}, headers={"If-None-Match": "*"}))
        expect_equal((status, code), (403, "read_only_store"), "a write with a read-only store")
        refused = inst.exec(["/opt/pupitre/pupitre", "import-volume", "--config", cfg.CONFIG_PATH, "--from", SEED_MOUNT], check=False)
        expect_equal(refused.code, 1, "the exit code of import-volume")
        expect("storage.read_only: expected false for a command that writes to the store, found true" in refused.err + refused.out, "the message of the refusal: %r" % refused.err)
        inst.exec(["mkdir", "-p", ROOT + "/export"])
        exported = inst.exec(["/opt/pupitre/pupitre", "export-volume", "--config", cfg.CONFIG_PATH, "--to", ROOT + "/export"], check=False)
        expect_equal(exported.code, 0, "the exit code of export-volume (%s)" % exported.err)
        expect(os.path.isfile(os.path.join(inst.folder, "export", HOSTS)), "export-volume wrote the files of the store")
        expect_equal(len(listing(os.path.join(inst.folder, "export"))), len(names), "the exported files")
