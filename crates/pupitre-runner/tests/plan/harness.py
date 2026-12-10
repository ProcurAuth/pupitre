# SPDX-License-Identifier: MIT OR Apache-2.0
"""The harness of the tests of the helper of the plan (10.3 to 10.9).

The tests run the built helper (the bytes of the program that build.rs makes, written by the Rust
test `plan` into the folder named by PUPITRE_PLAN_BIN) on trees of files that look like the copy of
a volume (2.2, 4.10): `playbooks/...`, `roles/<role>/...`, `inventories/<name>/...`. A tree is a
mapping from a path to a text, or the path of a folder of fixtures.

The helper starts as the runner starts it (10.3): the interpreter with -I -B, no standard input,
the environment of 8 variables, the file ansible.cfg of the plan folder with the path keys of the
plugins set to an empty folder. The run folder is `<parent>/<name>` with the folders `copy`, `empty`
and `plan`.
"""

import json
import os
import shutil
import subprocess
import sys
import tempfile

BIN = os.environ.get("PUPITRE_PLAN_BIN", os.path.join(os.path.dirname(os.path.abspath(__file__)), "out", "bin"))
HELPER = os.path.join(BIN, "pupitre_plan.py")
PLUGIN = os.path.join(BIN, "pupitre_events.py")
FIXTURES = os.path.join(os.path.dirname(os.path.abspath(__file__)), "fixtures")

DEFAULT_LIMITS = {
    "max_bytes": 8388608,
    "max_files": 2000,
    "max_memory": 1073741824,
    "max_steps": 5000,
    "max_uses_per_step": 256,
}

PLAYBOOK = "playbooks/site.yml"
INVENTORY = "inventories/production/hosts.yml"
HOSTS_FILE = (
    "all:\n  hosts:\n    web-01: {}\n    web-02: {}\n    db-01: {}\n  children:\n"
    "    web:\n      hosts:\n        web-01: {}\n        web-02: {}\n"
    "    relay_hosts:\n      hosts:\n        web-01: {}\n"
    "    g:\n      hosts:\n        db-01: {}\n"
)

# The path keys of the plugins that the file ansible.cfg of a run sets to the empty folder (4.12).
EMPTY_KEYS = (
    "action_plugins become_plugins cache_plugins cliconf_plugins connection_plugins doc_fragment_plugins "
    "filter_plugins httpapi_plugins inventory_plugins library lookup_plugins module_utils netconf_plugins "
    "strategy_plugins terminal_plugins test_plugins vars_plugins"
).split()


class Result:
    """The result of one run of the helper."""

    def __init__(self, code, stderr, out, run):
        self.code = code
        self.stderr = stderr
        self.run = run
        self.entries = sorted(os.listdir(out)) if os.path.isdir(out) else []
        self.raw = None
        self.outline = None
        path = os.path.join(out, "plan.json")
        if os.path.isfile(path):
            with open(path, "rb") as handle:
                self.raw = handle.read()
            self.outline = json.loads(self.raw)

    def one(self):
        """Give the outline."""
        assert self.outline is not None, (self.code, self.stderr)
        return self.outline

    def play(self, number=1):
        return self.one()["plays"][number - 1]

    def steps(self, number=1):
        """Give the steps and then the handlers of a play, in this order."""
        play = self.play(number)
        return play["steps"] + play["handlers"]

    def step(self, name, number=1):
        """Give the only step with this name."""
        found = [s for s in self.steps(number) if s["name"] == name]
        assert len(found) == 1, (name, [s["name"] for s in self.steps(number)])
        return found[0]


def write_tree(root, tree):
    """Write a tree. `tree` is a mapping from a path to a text, or the path of a folder to copy."""
    if isinstance(tree, str):
        shutil.copytree(tree, root, dirs_exist_ok=True)
        return
    for path, text in tree.items():
        full = os.path.join(root, path)
        os.makedirs(os.path.dirname(full), exist_ok=True)
        mode = "wb" if isinstance(text, bytes) else "w"
        with open(full, mode, **({} if mode == "wb" else {"encoding": "utf-8"})) as handle:
            handle.write(text)


def playbook_tree(playbook, **extra):
    """Make the tree of one playbook `playbooks/site.yml` from its text, with the hosts file of an inventory.

    A keyword argument names a file: `__` stands for `/`, so `roles__app__tasks__main_yml` is not possible;
    give the path as a key of a mapping instead (see `tree`).
    """
    tree = {PLAYBOOK: playbook, INVENTORY: HOSTS_FILE}
    for path, text in extra.items():
        tree[path.replace("__", "/")] = text
    return tree


def make_run(parent, tree, limits=None, name="run", playbook=PLAYBOOK, inventory=INVENTORY, hosts=(), values=None):
    """Make the folder of a run: the copy, the plan folder, ansible.cfg and input.json. Give the folder."""
    run = os.path.join(parent, name)
    copy = os.path.join(run, "copy")
    plan = os.path.join(run, "plan")
    os.makedirs(os.path.join(run, "empty"))
    for folder in ("tmp", "home", "out"):
        os.makedirs(os.path.join(plan, folder))
    os.makedirs(os.path.join(copy, "roles"), exist_ok=True)
    write_tree(copy, tree)
    if inventory and not os.path.exists(os.path.join(copy, inventory)):
        write_tree(copy, {inventory: HOSTS_FILE})
    config = ["[defaults]", "roles_path = " + os.path.join(copy, "roles"), "collections_scan_sys_path = False"]
    config += ["retry_files_enabled = False", "local_tmp = " + os.path.join(plan, "tmp")]
    config += ["vars_plugins_enabled = host_group_vars"]
    config += [key + " = " + os.path.join(run, "empty") for key in EMPTY_KEYS]
    # One plugin for each hosts file, as 4.12 forces it: `yaml` for `hosts.yml` and `hosts.yaml`, else `ini`.
    config += ["", "[inventory]", "enable_plugins = " + ("yaml" if inventory.endswith((".yml", ".yaml")) else "ini")]
    with open(os.path.join(plan, "ansible.cfg"), "w", encoding="utf-8") as handle:
        handle.write("\n".join(config) + "\n")
    os.rmdir(os.path.join(plan, "out"))
    document = {
        "format": 1,
        "hosts": list(hosts),
        "inventory": "copy/" + inventory,
        "limits": dict(DEFAULT_LIMITS, **(limits or {})),
        "playbook": "copy/" + playbook,
        "values": values or {},
    }
    with open(os.path.join(plan, "input.json"), "w", encoding="utf-8") as handle:
        json.dump(document, handle)
    os.makedirs(os.path.join(plan, "out"))
    return run


def environment(run):
    """The environment of 10.3: HOME, TMPDIR, ANSIBLE_LOCAL_TEMP and ANSIBLE_CONFIG name the plan folder."""
    plan = os.path.join(run, "plan")
    return {
        "PATH": os.environ.get("PATH", "/usr/local/bin:/usr/bin:/bin"),
        "LANG": "C.UTF-8",
        "LC_ALL": "C.UTF-8",
        "HOME": os.path.join(plan, "home"),
        "TMPDIR": os.path.join(plan, "tmp"),
        "ANSIBLE_LOCAL_TEMP": os.path.join(plan, "tmp"),
        "ANSIBLE_CONFIG": os.path.join(plan, "ansible.cfg"),
        "PYTHONDONTWRITEBYTECODE": "1",
    }


def run_program(run, program=None, extra_env=None, timeout=120):
    """Run a helper program on the run folder. Give a Result."""
    plan = os.path.join(run, "plan")
    out = os.path.join(plan, "out")
    env = environment(run)
    env.update(extra_env or {})
    with open(os.devnull, "rb") as nothing:
        done = subprocess.run(
            [sys.executable, "-I", "-B", program or HELPER, os.path.join(plan, "input.json"), out],
            stdin=nothing,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            env=env,
            cwd=plan,
            timeout=timeout,
        )
    return Result(done.returncode, done.stderr.decode("utf-8", "replace") + done.stdout.decode("utf-8", "replace"), out, run)


class Sandbox:
    """A temporary folder for the runs of one test."""

    def __init__(self):
        self.parent = tempfile.mkdtemp(prefix="pupitre-plan-test-")
        self.count = 0

    def run(self, tree, limits=None, name=None, program=None, extra_env=None, **options):
        """Make a run folder with a new name, and run the helper on it. Give a Result."""
        self.count += 1
        run = make_run(self.parent, tree, limits, name or "run%d" % self.count, **options)
        return run_program(run, program, extra_env)

    def close(self):
        shutil.rmtree(self.parent, ignore_errors=True)


def main(argv, suite):
    """Run the tests of a file. The first argument names the file for the counts; the others go to unittest.

    The result file holds the name of the suite, the version of ansible-core and the counts. The Rust test
    `plan` reads it (tests/plan/main.rs).
    """
    import unittest

    results = argv[1]
    program = unittest.main(argv=[argv[0]] + argv[2:], exit=False, verbosity=1)
    outcome = program.result
    import ansible.release

    document = {
        "suite": suite,
        "ansible": ansible.release.__version__,
        "ran": outcome.testsRun,
        "failures": len(outcome.failures),
        "errors": len(outcome.errors),
        "skipped": len(outcome.skipped),
    }
    with open(results, "w", encoding="utf-8") as handle:
        json.dump(document, handle)
    return 0 if outcome.wasSuccessful() else 1


def helper_text():
    """The text of the built helper."""
    with open(HELPER, "r", encoding="utf-8") as handle:
        return handle.read()
