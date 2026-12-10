# SPDX-License-Identifier: MIT OR Apache-2.0
"""The facts of ansible-core that the sources of a value, the targeted hosts, the connection and the rollout take (10.10 to 10.16, 10.25).

For each fixture folder of `tests/fixtures/plan/<case>/` (a `volume/` tree and a `case.json`), this suite
runs the built helper (the outline of the Rust side) and a real ansible-core. It writes for each case:

- `<case>.outline.json`: the outline that the helper made for the case;
- `<case>.truth.json`: what ansible-core says: the hosts of each play (`--list-hosts`), the value of each
  probe task on each host, the connection, the user and the port, and the batches of each play.

A probe task is a task `debug` with the name `probe <variable>`. Its `msg` is the JSON text of the variable,
or `__UNDEF__`. The Rust test `plan` compares these facts with the functions of `pupitre_core::plan`.
"""

import json
import os
import re
import subprocess
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import harness  # noqa: E402
from harness import Sandbox, main  # noqa: E402

ROOT = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "..", ".."))
CASES = os.environ.get("PUPITRE_PLAN_CASES", os.path.join(ROOT, "tests", "fixtures", "plan"))
RESULTS = os.path.dirname(os.path.abspath(sys.argv[1])) if len(sys.argv) > 1 else "."

import unittest  # noqa: E402


def case_names():
    return sorted(
        name for name in os.listdir(CASES) if os.path.isfile(os.path.join(CASES, name, "case.json"))
    )


def real_env(run):
    env = dict(os.environ)
    env.update(
        {
            "HOME": os.path.join(run, "plan", "home"),
            "ANSIBLE_CONFIG": os.path.join(run, "copy", "ansible.cfg"),
            "ANSIBLE_CALLBACK_RESULT_FORMAT": "json",
            "ANSIBLE_STDOUT_CALLBACK": "default",
            "ANSIBLE_NOCOLOR": "1",
            "ANSIBLE_FORCE_COLOR": "0",
            "ANSIBLE_HOST_KEY_CHECKING": "False",
            "LC_ALL": "C.UTF-8",
        }
    )
    return env


def write_cfg(run, extra_cfg):
    """The ansible.cfg of the real run: the file of the case, with the roles path of the copy."""
    path = os.path.join(run, "copy", "ansible.cfg")
    text = ""
    if os.path.exists(path):
        with open(path, encoding="utf-8") as handle:
            text = handle.read()
    if "[defaults]" not in text:
        text = "[defaults]\n" + text
    text = text.replace("[defaults]\n", "[defaults]\nroles_path = %s\nretry_files_enabled = False\n" % os.path.join(run, "copy", "roles"), 1)
    with open(path, "w", encoding="utf-8") as handle:
        handle.write(text)


def ansible(run, args, case):
    """Run ansible-playbook on the copy of a case. Give the output."""
    extra = []
    if case.get("extra"):
        extra = ["-e", json.dumps(case["extra"])]
    done = subprocess.run(
        ["ansible-playbook", "-i", os.path.join(run, "copy", case["inventory"])]
        + extra
        + list(case.get("args", []))
        + args
        + [os.path.join(run, "copy", case["playbook"])],
        capture_output=True,
        text=True,
        env=real_env(run),
        cwd=os.path.join(run, "copy"),
        timeout=300,
    )
    return done


LIST_PLAY = re.compile(r"^\s+play #(\d+) \(([^)]*)\): (.*)\s+TAGS: ")


def list_hosts(done):
    """Parse the output of --list-hosts: the hosts of each play, in order."""
    plays = []
    current = None
    for line in done.stdout.splitlines():
        if re.match(r"^\s+play #\d+", line):
            current = []
            plays.append(current)
        elif current is not None and line.startswith("      ") and "pattern:" not in line and "hosts (" not in line:
            current.append(line.strip())
    return plays


TASK = re.compile(r"^TASK \[(.*)\] \*+$")
RESULT = re.compile(r"^(ok|changed|failed|fatal): \[([^\]]+)\](?: \(item=.*?\))? => (\{.*)$")


def parse_run(stdout):
    """Parse the default callback with the JSON result format: {task: {host: result}}."""
    results = {}
    task = None
    lines = stdout.splitlines()
    i = 0
    while i < len(lines):
        line = lines[i]
        m = TASK.match(line)
        if m:
            task = m.group(1)
        m = RESULT.match(line)
        if m and task is not None:
            # The JSON can span several lines: read to the closing line.
            text = m.group(3)
            depth = 0
            buffer = [text]
            try:
                json.loads(text)
            except ValueError:
                while i + 1 < len(lines):
                    i += 1
                    buffer.append(lines[i])
                    try:
                        json.loads("\n".join(buffer))
                        break
                    except ValueError:
                        continue
            try:
                results.setdefault(task, {})[m.group(2)] = json.loads("\n".join(buffer))
            except ValueError:
                pass
        i += 1
    return results


class Sources(unittest.TestCase):
    """One test for each case, for the version of ansible-core of this container."""

    def setUp(self):
        self.sandbox = Sandbox()
        self.addCleanup(self.sandbox.close)


def make_case_test(name):
    def test(self):
        folder = os.path.join(CASES, name)
        with open(os.path.join(folder, "case.json"), encoding="utf-8") as handle:
            case = json.load(handle)
        tree = os.path.join(folder, "volume")
        self.sandbox.count += 1
        run = harness.make_run(
            self.sandbox.parent,
            tree,
            name="run%d" % self.sandbox.count,
            playbook=case["playbook"],
            inventory=case["inventory"],
            hosts=[],
            values={},
        )
        outline = harness.run_program(run)
        self.assertEqual(outline.code, 0, outline.stderr)
        with open(os.path.join(RESULTS, name + ".outline.json"), "wb") as handle:
            handle.write(outline.raw)
        write_cfg(run, case)
        truth = {"hosts": [], "probes": {}, "connection": {}, "batches": {}, "orders": {}, "ran": False}
        listed = ansible(run, ["--list-hosts"], case)
        self.assertEqual(listed.returncode, 0, listed.stdout + listed.stderr)
        truth["hosts"] = list_hosts(listed)
        if case.get("run", True):
            done = ansible(run, [], case)
            truth["ran"] = True
            truth["returncode"] = done.returncode
            parsed = parse_run(done.stdout)
            for task, hosts in parsed.items():
                for host, result in hosts.items():
                    if task.startswith("probe ") and "msg" in result:
                        truth["probes"].setdefault(task, {})[host] = result["msg"]
                    if task.startswith("connection") and "msg" in result:
                        truth["connection"].setdefault(host, []).append(result["msg"])
                    if task.startswith("order ") and "msg" in result:
                        truth.setdefault("orders", {})[task] = json.loads(result["msg"])
                    if task.startswith("batch ") and "msg" in result:
                        seen = truth.setdefault("batches", {}).setdefault(task, [])
                        batch = json.loads(result["msg"])
                        if batch not in seen:
                            seen.append(batch)
            truth["stdout"] = done.stdout[-4000:] if done.returncode else ""
            truth["stderr"] = done.stderr[-2000:] if done.returncode else ""
        with open(os.path.join(RESULTS, name + ".truth.json"), "w", encoding="utf-8") as handle:
            json.dump(truth, handle, indent=1, sort_keys=True)

    return test


for _name in case_names():
    setattr(Sources, "test_case_" + _name, make_case_test(_name))


if __name__ == "__main__":
    sys.exit(main(sys.argv, "sources"))
