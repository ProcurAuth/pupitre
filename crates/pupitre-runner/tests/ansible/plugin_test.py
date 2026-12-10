# SPDX-License-Identifier: MIT OR Apache-2.0
"""The Real tests of the callback plugin pupitre_events (4.25, 8.12).

Use: python3 -I plugin_test.py <results file>

Each test runs a real `ansible-playbook` with the built plugin (the bytes of
`pupitre_runner::plan::EVENTS_PLUGIN`) in a run folder of the form of 4.11, and checks the lines
that the plugin writes. Each test also keeps its file of events in the folder of the results file.
The Rust test `real_ansible_events` reads these files with the strict reader of the runner node.

The tests need a real ansible-core, so `run.sh` starts this file in a container for each version.
"""

import json
import os
import shutil
import subprocess
import sys
import tempfile
import textwrap
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
BIN = os.environ.get("PUPITRE_PLUGIN_BIN", os.path.join(HERE, "out", "bin"))
PLUGIN = os.path.join(BIN, "pupitre_events.py")
RESULTS = os.path.dirname(os.path.abspath(sys.argv[1])) if len(sys.argv) > 1 else "."

PRODUCTION = "inventories/production/hosts.yml"
HOSTS = "all:\n  hosts:\n    web-01: {}\n    db-01: {}\n"
LOCAL = {"ansible_connection": "local", "ansible_python_interpreter": sys.executable}


def dedent(text):
    return textwrap.dedent(text).lstrip("\n")


class Run:
    """The result of one run: the folder, the exit code, the output and the events."""

    def __init__(self, folder, code, output, events, raw):
        self.folder = folder
        self.code = code
        self.output = output
        self.events = events
        self.raw = raw

    def kinds(self):
        return [e["kind"] for e in self.events]

    def of(self, kind):
        return [e for e in self.events if e["kind"] == kind]

    def results(self, task):
        return [e for e in self.events if e["kind"] == "host_result" and e["task"] == task]

    def started(self, task):
        found = [e for e in self.events if e["kind"] == "task_start" and e["task"] == task]
        assert len(found) == 1, (task, found)
        return found[0]


class Plugin(unittest.TestCase):
    def setUp(self):
        self.parent = tempfile.mkdtemp(prefix="pupitre-events-test-")
        self.count = 0

    def tearDown(self):
        shutil.rmtree(self.parent, ignore_errors=True)

    def run_play(self, files, playbook="playbooks/site.yml", args=(), env=None, inventory=HOSTS, keep=None):
        """Make a run folder, run ansible-playbook as the runner node runs it and read the events."""
        self.count += 1
        run = os.path.join(self.parent, "run%d" % self.count)
        copy = os.path.join(run, "copy")
        plugins = os.path.join(run, "callback_plugins")
        for folder in (copy, plugins, os.path.join(run, "empty"), os.path.join(run, "home"), os.path.join(run, "tmp")):
            os.makedirs(folder, exist_ok=True)
        shutil.copyfile(PLUGIN, os.path.join(plugins, "pupitre_events.py"))
        tree = dict(files)
        tree[PRODUCTION] = inventory
        tree["inventories/production/group_vars/all.yml"] = json.dumps(LOCAL) + "\n"
        for path, text in tree.items():
            full = os.path.join(copy, path)
            os.makedirs(os.path.dirname(full), exist_ok=True)
            with open(full, "w", encoding="utf-8") as handle:
                handle.write(text)
        config = os.path.join(copy, "ansible.cfg")
        with open(config, "w", encoding="utf-8") as handle:
            handle.write(
                "[defaults]\n"
                "inventory = %s\n" % os.path.join(copy, PRODUCTION)
                + "callbacks_enabled = pupitre_events\n"
                "callback_plugins = %s\n" % plugins
                + "roles_path = %s\n" % os.path.join(copy, "roles")
                + "collections_scan_sys_path = False\n"
                "retry_files_enabled = False\n"
                "host_key_checking = False\n"
                "local_tmp = %s\n" % os.path.join(run, "tmp")
                + "remote_tmp = %s\n" % os.path.join(run, "tmp")
                + "forks = 2\n"
            )
        events = os.path.join(run, "events.jsonl")
        open(events, "w", encoding="utf-8").close()
        environment = {
            "PATH": os.environ.get("PATH", "/usr/local/bin:/usr/bin:/bin"),
            "HOME": os.path.join(run, "home"),
            "TMPDIR": os.path.join(run, "tmp"),
            "LANG": "C.UTF-8",
            "LC_ALL": "C.UTF-8",
            "ANSIBLE_CONFIG": config,
            "ANSIBLE_LOCAL_TEMP": os.path.join(run, "tmp"),
            "PYTHONDONTWRITEBYTECODE": "1",
            "PYTHONSAFEPATH": "1",
            "PUPITRE_EVENTS_FILE": events,
        }
        environment.update(env or {})
        done = subprocess.run(
            ["ansible-playbook", *args, playbook],
            cwd=copy,
            env=environment,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            check=False,
            timeout=300,
        )
        with open(events, "rb") as handle:
            raw = handle.read()
        lines = [line for line in raw.decode("utf-8").split("\n") if line]
        parsed = [json.loads(line) for line in lines]
        if keep:
            with open(os.path.join(RESULTS, keep + ".jsonl"), "wb") as handle:
                handle.write(raw)
        return Run(run, done.returncode, done.stdout.decode("utf-8", "replace"), parsed, raw)

    # 4.25: the order and the members of the events.

    def test_a_play_gives_its_events_in_order(self):
        """4.25: playbook_start, play_start, one task_start and one host_result for each host of a task, then stats."""
        run = self.run_play(
            {
                "playbooks/site.yml": dedent(
                    """\
                    - name: Web
                      hosts: all
                      gather_facts: false
                      tasks:
                        - name: Show
                          ansible.builtin.debug:
                            msg: hello
                    """
                )
            },
            keep="order",
        )
        self.assertEqual(run.code, 0, run.output)
        self.assertEqual(run.kinds()[:3], ["playbook_start", "play_start", "task_start"])
        self.assertEqual(run.kinds()[-1], "stats")
        self.assertEqual(run.kinds().count("host_result"), 2)
        self.assertTrue(all(e["v"] == 1 for e in run.events))
        start = run.of("playbook_start")[0]
        self.assertEqual((start["playbook"], start["check"]), ("site.yml", False))
        self.assertEqual(run.of("play_start")[0]["play"], "Web")
        task = run.started("Show")
        self.assertEqual(task["action"], "ansible.builtin.debug")
        self.assertRegex(task["step"], "^[0-9a-f]{64}$")
        self.assertNotIn("argument_check", task)
        hosts = sorted(e["host"] for e in run.results("Show"))
        self.assertEqual(hosts, ["db-01", "web-01"])
        for result in run.results("Show"):
            self.assertEqual(result["status"], "ok")
            self.assertEqual(result["step"], task["step"])
        stats = run.of("stats")[0]["hosts"]
        self.assertEqual(sorted(stats), ["db-01", "web-01"])
        self.assertEqual(stats["web-01"]["ok"], 1)
        self.assertEqual(
            sorted(stats["web-01"]),
            ["changed", "failed", "ignored", "ok", "rescued", "skipped", "unreachable"],
        )

    def test_the_check_flag(self):
        """4.25: playbook_start has check equal to true in the mode check."""
        run = self.run_play(
            {
                "playbooks/site.yml": dedent(
                    """\
                    - hosts: all
                      gather_facts: false
                      tasks:
                        - ansible.builtin.debug:
                            msg: x
                    """
                )
            },
            args=("--check",),
            keep="check",
        )
        self.assertEqual(run.code, 0, run.output)
        self.assertTrue(run.of("playbook_start")[0]["check"])

    def test_the_action_is_the_full_name(self):
        """4.25: action is the full name of the module as Ansible resolves it, for a short name too."""
        run = self.run_play(
            {
                "playbooks/site.yml": dedent(
                    """\
                    - hosts: web-01
                      gather_facts: false
                      tasks:
                        - name: Short
                          copy:
                            content: a
                            dest: "{{ lookup('env', 'TMPDIR') }}/a"
                        - name: Legacy
                          ansible.legacy.copy:
                            content: b
                            dest: "{{ lookup('env', 'TMPDIR') }}/b"
                        - name: Command
                          command: "true"
                        - name: Ping
                          ping:
                    """
                )
            },
            keep="actions",
        )
        self.assertEqual(run.code, 0, run.output)
        self.assertEqual(run.started("Short")["action"], "ansible.builtin.copy")
        self.assertEqual(run.started("Legacy")["action"], "ansible.builtin.copy")
        self.assertEqual(run.started("Command")["action"], "ansible.builtin.command")
        self.assertEqual(run.started("Ping")["action"], "ansible.builtin.ping")

    def test_meta_include_tasks_and_a_handler_send_task_start(self):
        """4.25: ansible-core 2.19 and later send task_start for meta, include_tasks and a handler."""
        run = self.run_play(
            {
                "playbooks/site.yml": dedent(
                    """\
                    - hosts: web-01
                      gather_facts: false
                      tasks:
                        - name: Change
                          ansible.builtin.command: "true"
                          changed_when: true
                          notify: Handle
                        - name: Flush
                          ansible.builtin.meta: flush_handlers
                        - name: Include
                          ansible.builtin.include_tasks: more.yml
                      handlers:
                        - name: Handle
                          ansible.builtin.debug:
                            msg: handled
                    """
                ),
                "playbooks/more.yml": dedent(
                    """\
                    - name: Inside
                      ansible.builtin.debug:
                        msg: inside
                    """
                ),
            },
            keep="meta",
        )
        self.assertEqual(run.code, 0, run.output)
        actions = {e["task"]: e["action"] for e in run.of("task_start")}
        self.assertEqual(actions["Flush"], "ansible.builtin.meta")
        self.assertEqual(actions["Include"], "ansible.builtin.include_tasks")
        self.assertEqual(actions["Handle"], "ansible.builtin.debug")
        self.assertEqual(actions["Inside"], "ansible.builtin.debug")

    # 4.25: the argument check.

    ROLE_PLAY = dedent(
        """\
        - hosts: web-01
          gather_facts: false
          roles:
            - role: app
        """
    )
    ROLE_FILES = {
        "roles/app/tasks/main.yml": dedent(
            """\
            - name: Work
              ansible.builtin.debug:
                msg: work
            """
        ),
        "roles/app/meta/argument_specs.yml": dedent(
            """\
            argument_specs:
              main:
                options:
                  port:
                    type: int
                    default: 8080
            """
        ),
    }

    def test_the_argument_check_has_the_mark_and_no_other_task_has_it(self):
        """4.25: the task that ansible-core adds for the argument specification of a role has argument_check."""
        files = dict(self.ROLE_FILES)
        files["playbooks/site.yml"] = self.ROLE_PLAY
        run = self.run_play(files, keep="argument_check")
        self.assertEqual(run.code, 0, run.output)
        marked = [e for e in run.of("task_start") if e.get("argument_check")]
        self.assertEqual(len(marked), 1, run.of("task_start"))
        self.assertEqual(marked[0]["action"], "ansible.builtin.validate_argument_spec")
        # The name of a task of a role has the prefix `<role> : `.
        self.assertIn("Validating arguments against arg spec 'main'", marked[0]["task"])
        self.assertNotIn("argument_check", run.started("app : Work"))

    def test_a_task_of_the_code_with_the_same_module_has_no_mark(self):
        """4.25: a task of a file of the code has an origin, so it has no mark, also with the same name and module."""
        run = self.run_play(
            {
                "playbooks/site.yml": dedent(
                    """\
                    - hosts: web-01
                      gather_facts: false
                      tasks:
                        - name: "Validating arguments against arg spec 'main'"
                          ansible.builtin.validate_argument_spec:
                            argument_spec:
                              port: {type: int}
                            provided_arguments:
                              port: 80
                    """
                )
            },
            keep="argument_check_forged",
        )
        self.assertEqual(run.code, 0, run.output)
        task = run.of("task_start")[0]
        self.assertEqual(task["action"], "ansible.builtin.validate_argument_spec")
        self.assertNotIn("argument_check", task)

    # 4.25: the results.

    def test_failed_skipped_and_changed_results(self):
        run = self.run_play(
            {
                "playbooks/site.yml": dedent(
                    """\
                    - hosts: web-01
                      gather_facts: false
                      tasks:
                        - name: Skipped
                          ansible.builtin.debug:
                            msg: x
                          when: false
                        - name: Changed
                          ansible.builtin.command: "true"
                          changed_when: true
                        - name: Ignored
                          ansible.builtin.fail:
                            msg: expected failure
                          ignore_errors: true
                        - name: Failed
                          ansible.builtin.fail:
                            msg: the real failure
                    """
                )
            },
            keep="results",
        )
        self.assertEqual(run.code, 2, run.output)
        self.assertEqual(run.results("Skipped")[0]["status"], "skipped")
        self.assertEqual(run.results("Changed")[0]["status"], "changed")
        ignored = run.results("Ignored")[0]
        self.assertEqual((ignored["status"], ignored["message"]), ("failed", "expected failure"))
        failed = run.results("Failed")[0]
        self.assertEqual((failed["status"], failed["message"]), ("failed", "the real failure"))
        stats = run.of("stats")[0]["hosts"]["web-01"]
        self.assertEqual((stats["failed"], stats["ignored"], stats["changed"], stats["skipped"]), (1, 1, 1, 1))

    def test_a_diff_is_a_text(self):
        """4.25: a changed task with a diff gives the text of the diff."""
        run = self.run_play(
            {
                "playbooks/site.yml": dedent(
                    """\
                    - hosts: web-01
                      gather_facts: false
                      tasks:
                        - name: Write
                          ansible.builtin.copy:
                            content: "new line\\n"
                            dest: "{{ lookup('env', 'TMPDIR') }}/target"
                          diff: true
                    """
                )
            },
            keep="diff",
        )
        self.assertEqual(run.code, 0, run.output)
        result = run.results("Write")[0]
        self.assertEqual(result["status"], "changed")
        self.assertIn("+new line", result["diff"])

    def test_no_log_gives_no_diff_and_no_message(self):
        run = self.run_play(
            {
                "playbooks/site.yml": dedent(
                    """\
                    - hosts: web-01
                      gather_facts: false
                      tasks:
                        - name: Hidden
                          ansible.builtin.fail:
                            msg: secret-value-1234
                          no_log: true
                    """
                )
            },
            keep="no_log",
        )
        self.assertEqual(run.code, 2, run.output)
        result = run.results("Hidden")[0]
        self.assertEqual(result["status"], "failed")
        self.assertNotIn("message", result)
        self.assertNotIn("diff", result)
        self.assertNotIn("secret-value-1234", run.raw.decode("utf-8"))

    def test_a_text_above_the_limit_is_omitted(self):
        """4.25: a text above 16,384 bytes is absent and the line has omitted equal to true."""
        run = self.run_play(
            {
                "playbooks/site.yml": dedent(
                    """\
                    - hosts: web-01
                      gather_facts: false
                      tasks:
                        - name: Long
                          ansible.builtin.fail:
                            msg: "{{ 'x' * 20000 }}"
                          ignore_errors: true
                        - name: Edge
                          ansible.builtin.fail:
                            msg: "{{ 'y' * 16384 }}"
                          ignore_errors: true
                    """
                )
            },
            keep="omitted",
        )
        long = run.results("Long")[0]
        self.assertNotIn("message", long)
        self.assertTrue(long["omitted"])
        edge = run.results("Edge")[0]
        self.assertEqual(len(edge["message"]), 16384)
        self.assertNotIn("omitted", edge)

    def test_a_text_keeps_its_characters(self):
        """4.26: the plugin does not escape the non-ASCII characters, so the scrubber finds a secret with them."""
        run = self.run_play(
            {
                "playbooks/site.yml": dedent(
                    """\
                    - hosts: web-01
                      gather_facts: false
                      tasks:
                        - name: Unicode
                          ansible.builtin.fail:
                            msg: "café über"
                          ignore_errors: true
                    """
                )
            },
            keep="unicode",
        )
        self.assertIn("café über".encode("utf-8"), run.raw)
        self.assertEqual(run.results("Unicode")[0]["message"], "café über")

    def test_an_unreachable_host(self):
        """4.25: an unreachable host gives the status unreachable with a message."""
        inventory = "all:\n  hosts:\n    web-01:\n      ansible_connection: ssh\n      ansible_host: 192.0.2.1\n      ansible_ssh_common_args: -o ConnectTimeout=3 -o BatchMode=yes\n      ansible_user: pupitre\n"
        # The group variable of the lab sets the local connection: this host overrides it with its own variables.
        run = self.run_play(
            {
                "playbooks/site.yml": dedent(
                    """\
                    - hosts: web-01
                      gather_facts: false
                      tasks:
                        - name: Reach
                          ansible.builtin.ping:
                    """
                )
            },
            inventory=inventory,
            keep="unreachable",
        )
        self.assertEqual(run.code, 4, run.output)
        result = run.results("Reach")[0]
        self.assertEqual(result["status"], "unreachable")
        self.assertTrue(result.get("message"))
        self.assertEqual(run.of("stats")[0]["hosts"]["web-01"]["unreachable"], 1)

    def test_each_line_is_valid_and_flushed_before_the_end(self):
        """4.27: each line is one JSON object with a line end, and the file ends with a line end."""
        run = self.run_play(
            {
                "playbooks/site.yml": dedent(
                    """\
                    - hosts: all
                      gather_facts: false
                      tasks:
                        - ansible.builtin.debug:
                            msg: x
                    """
                )
            }
        )
        self.assertTrue(run.raw.endswith(b"\n"))
        for line in run.raw.split(b"\n")[:-1]:
            self.assertEqual(line.count(b"\n"), 0)
            self.assertIsInstance(json.loads(line), dict)

    def test_each_line_starts_with_its_kind(self):
        """4.25: each line starts with `{"kind":"<kind>"`, and the other members follow in the order of their names.

        A `stats` line of many hosts and a `host_result` line with a diff would put `hosts` or `diff` before `kind`
        with a plain sort. The runner node reads the kind of a refused line at the start of the line.
        """
        hosts = "".join("    web-%02d: {}\n" % n for n in range(1, 30))
        run = self.run_play(
            {
                "playbooks/site.yml": dedent(
                    """\
                    - hosts: all
                      gather_facts: false
                      tasks:
                        - ansible.builtin.copy:
                            content: "one\\n"
                            dest: "{{ playbook_dir }}/out-{{ inventory_hostname }}.txt"
                          diff: true
                        - ansible.builtin.debug:
                            msg: x
                    """
                )
            },
            inventory="all:\n  hosts:\n" + hosts,
            args=("--diff",),
        )
        kinds = set()
        for line in run.raw.split(b"\n")[:-1]:
            event = json.loads(line)
            kinds.add(event["kind"])
            prefix = b'{"kind":"' + event["kind"].encode("ascii") + b'",'
            self.assertTrue(line.startswith(prefix), line[:80])
            # The members after `kind` stay in the order of their names.
            rest = json.loads(b"{" + line[len(prefix):])
            self.assertEqual(list(rest), sorted(rest), line[:80])
        self.assertTrue({"stats", "host_result", "task_start", "play_start", "playbook_start"} <= kinds, kinds)
        # The line `stats` of 29 hosts holds `hosts`, which sorts before `kind` in a plain sort.
        stats = run.of("stats")[0]
        self.assertGreater(len(stats["hosts"]), 20)

    def test_the_plugin_is_off_without_the_events_file(self):
        """4.25: with no PUPITRE_EVENTS_FILE the plugin is disabled and ansible-playbook still runs."""
        run = self.run_play(
            {
                "playbooks/site.yml": dedent(
                    """\
                    - hosts: web-01
                      gather_facts: false
                      tasks:
                        - ansible.builtin.debug:
                            msg: x
                    """
                )
            },
            env={"PUPITRE_EVENTS_FILE": ""},
        )
        self.assertEqual(run.code, 0, run.output)
        self.assertEqual(run.events, [])


def main(argv, suite):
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


if __name__ == "__main__":
    sys.exit(main(sys.argv, "plugin"))
