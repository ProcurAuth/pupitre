# SPDX-License-Identifier: MIT OR Apache-2.0
"""The Real tests of the helper of the plan (8.12 row "Facts of ansible-core").

Use: python3 -I real_test.py <results file>

Each test takes a fact from ansible-core that the specification relies on (10.5, 10.9, 2.1) and
fails when the fact is false. The tests need a real ansible-core, so `run.sh` starts this file in a
container for each supported version. A failed test means that the specification needs a change.
"""

import inspect
import json
import keyword
import os
import re
import shutil
import subprocess
import sys
import textwrap
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import harness  # noqa: E402
from harness import Sandbox  # noqa: E402

# The folder of the counts (the first argument): the test of the Rust reader writes the outline of the
# fixture `full` there, and the Rust test `plan` reads it.
RESULTS = os.path.dirname(os.path.abspath(sys.argv[1])) if len(sys.argv) > 1 else "."

LOADER_PLAYBOOK = textwrap.dedent(
    """\
    ---
    - name: "Deploy {{ play_name_var }}"
      hosts: g
      gather_facts: false
      roles:
        - role: r1
          param_one: 1
          vars:
            var_two: 2
      tasks:
        - name: Task one
          ansible.builtin.debug:
            msg: x
        - name: Import by name
          ansible.builtin.import_role:
            name: "{{ role_name_var }}"
        - name: Import with tasks_from
          ansible.builtin.import_role:
            name: r1
            tasks_from: "{{ tasks_from_var }}"
        - name: Import a file
          ansible.builtin.import_tasks: "{{ file_var }}"
    """
)


class Real(unittest.TestCase):
    def setUp(self):
        self.sandbox = Sandbox()
        self.addCleanup(self.sandbox.close)

    def snapshot(self, tree, name=None):
        """Make a run folder, and give it."""
        self.sandbox.count += 1
        return harness.make_run(self.sandbox.parent, tree, name=name or "run%d" % self.sandbox.count)

    def run_config(self, run, extra=""):
        """Write the ansible.cfg of a real run at the root of the copy (4.12), with the config of the plan and `extra`.

        The plugin of the events takes the root of its paths from this file (the step key, 10.9). Give its path.
        """
        with open(os.path.join(run, "plan", "ansible.cfg"), encoding="utf-8") as handle:
            base = handle.read()
        config = os.path.join(run, "copy", "ansible.cfg")
        with open(config, "w", encoding="utf-8") as handle:
            handle.write(base.replace("[defaults]\n", "[defaults]\n" + extra, 1))
        return config

    # -- the loader functions

    def test_the_loader_functions_exist(self):
        """10.5: the loader functions that the helper calls exist with the arguments that it gives."""
        from ansible._internal._datatag._tags import Origin
        from ansible._internal._templating._engine import TemplateEngine
        from ansible.parsing.dataloader import DataLoader
        from ansible.playbook.block import Block
        from ansible.playbook.helpers import load_list_of_blocks
        from ansible.playbook.play import Play
        from ansible.playbook.role_include import IncludeRole
        from ansible.playbook.task import Task
        from ansible.playbook.task_include import TaskInclude
        from ansible.plugins.loader import filter_loader, init_plugin_loader, lookup_loader, test_loader
        from ansible.template import Templar
        from ansible.vars.manager import VariableManager

        def parameters(function):
            return list(inspect.signature(function).parameters)

        self.assertEqual(parameters(DataLoader.load_from_file)[:2], ["self", "file_name"])
        self.assertIn("path_dwim_relative_stack", dir(DataLoader))
        self.assertEqual(parameters(DataLoader.find_vars_files)[:3], ["self", "path", "name"])
        self.assertIn("path_dwim_relative", dir(DataLoader))
        self.assertIn("set_basedir", dir(DataLoader))
        self.assertEqual(parameters(Play.load)[:2], ["data", "variable_manager"])
        self.assertIn("loader", parameters(Play.load))
        for name in ("ds", "play", "parent_block", "role", "use_handlers", "loader", "variable_manager"):
            self.assertIn(name, parameters(load_list_of_blocks))
        self.assertEqual(parameters(IncludeRole.get_block_list), ["self", "play", "variable_manager", "loader"])
        for function in (Task.get_path, Task.get_play, Task.get_search_path, Task.copy, TaskInclude.build_parent_block):
            self.assertTrue(callable(function))
        self.assertTrue(callable(Origin.get_tag))
        self.assertTrue(callable(init_plugin_loader))
        self.assertIn("compile", dir(Play))
        self.assertIn("compile_roles_handlers", dir(Play))
        self.assertIn("template", dir(TemplateEngine))
        self.assertIn("template", dir(Templar))
        for loader in (lookup_loader, filter_loader, test_loader):
            self.assertTrue(callable(loader.get))
        self.assertTrue(callable(VariableManager))
        self.assertTrue(callable(Block))

    # -- get_path

    PROBE = textwrap.dedent(
        """\
        import json, os, sys
        from ansible.plugins.loader import init_plugin_loader
        init_plugin_loader()
        from ansible.parsing.dataloader import DataLoader
        from ansible.playbook.play import Play
        from ansible.vars.manager import VariableManager
        path = sys.argv[1]
        loader = DataLoader()
        loader.set_basedir(os.path.dirname(path))
        data = loader.load_from_file(path)
        manager = VariableManager(loader=loader)
        """
    )

    def probe(self, run, body):
        """Run a script with the loader of ansible-core in a new process, as the helper does. Give its stdout."""
        env = dict(os.environ, ANSIBLE_CONFIG=os.path.join(run, "plan", "ansible.cfg"), HOME=os.path.join(run, "plan"))
        path = os.path.join(run, "copy", "playbooks", "site.yml")
        done = subprocess.run(
            [sys.executable, "-I", "-c", self.PROBE + textwrap.dedent(body), path],
            env=env, capture_output=True, text=True, cwd=os.path.join(run, "plan"),
        )
        self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
        return done.stdout

    def test_get_path_gives_the_file_and_the_line(self):
        """10.9: task.get_path() gives "<absolute path>:<line>" for a task of a playbook and of a role."""
        tree = {
            "playbooks/site.yml": "---\n- hosts: g\n  gather_facts: false\n  roles: [r1]\n  tasks:\n    - name: A\n      ansible.builtin.debug: {msg: x}\n",
            "roles/r1/tasks/main.yml": "---\n- name: R\n  ansible.builtin.debug: {msg: x}\n",
        }
        run = self.snapshot(tree)
        out = self.probe(
            run,
            """
            play = Play.load(data[0], variable_manager=manager, loader=loader)
            found = {}
            for block in play.compile():
                for task in block.block:
                    if not getattr(task, "implicit", False):
                        found[task.get_name()] = task.get_path()
            print(json.dumps(found))
            """,
        )
        found = json.loads(out)
        snapshot = os.path.join(run, "copy")
        self.assertEqual(found["A"], os.path.join(snapshot, "playbooks/site.yml") + ":6")
        self.assertEqual(found["r1 : R"], os.path.join(snapshot, "roles/r1/tasks/main.yml") + ":2")

    # -- the variable origins

    def test_the_origins_of_the_variables_of_a_role(self):
        """10.8: the key of each variable of a role file, of vars and of a role entry has its line."""
        from ansible._internal._datatag._tags import Origin
        from ansible.parsing.dataloader import DataLoader

        tree = {
            "playbooks/site.yml": LOADER_PLAYBOOK,
            "roles/r1/defaults/main.yml": "---\n# comment\nfirst: 1\nsecond:\n  inner: 2\nthird: 3\n",
            "roles/r1/tasks/main.yml": "- {ansible.builtin.debug: {msg: x}}\n",
        }
        run = self.snapshot(tree)
        loader = DataLoader()
        data = loader.load_from_file(os.path.join(run, "copy/roles/r1/defaults/main.yml"))
        lines = {str(name): Origin.get_tag(name).line_num for name in data}
        self.assertEqual(lines, {"first": 3, "second": 4, "third": 6})
        origin = Origin.get_tag(next(iter(data)))
        self.assertTrue(origin.path.endswith("roles/r1/defaults/main.yml"))
        # The parameters and the vars of an entry of the list roles.
        data = loader.load_from_file(os.path.join(run, "copy/playbooks/site.yml"))
        entry = data[0]["roles"][0]
        self.assertEqual({str(k): Origin.get_tag(k).line_num for k in entry}, {"role": 6, "param_one": 7, "vars": 8})
        self.assertEqual({str(k): Origin.get_tag(k).line_num for k in entry["vars"]}, {"var_two": 9})

    # -- the templates that the loader evaluates

    def test_the_templates_that_the_loader_evaluates(self):
        """10.5: the loader evaluates the name of a role, tasks_from and the file of an import; not the name of a play."""
        tree = {
            "playbooks/site.yml": LOADER_PLAYBOOK,
            "roles/r1/tasks/main.yml": "- {ansible.builtin.debug: {msg: x}}\n",
            "playbooks/plain.yml": "- {ansible.builtin.debug: {msg: x}}\n",
        }
        run = self.snapshot(tree)
        out = self.probe(
            run,
            """
            from ansible._internal._templating._engine import TemplateEngine
            from ansible.template import Templar
            seen = []
            for cls in (TemplateEngine, Templar):
                values = {"{{ role_name_var }}": "r1", "{{ tasks_from_var }}": "main", "{{ file_var }}": "plain.yml"}
                def walk(item):
                    if isinstance(item, str):
                        if "{{" in item or "{%" in item:
                            seen.append(str(item))
                        return values.get(str(item), item)
                    if isinstance(item, dict):
                        return {k: walk(v) for k, v in item.items()}
                    return item
                def spy(self, variable, *args, **kwargs):
                    return walk(variable)
                cls.template = spy
            play = Play.load(data[0], variable_manager=manager, loader=loader)
            print(json.dumps(seen))
            """,
        )
        seen = json.loads(out)
        self.assertNotIn("Deploy {{ play_name_var }}", seen)  # the name of a play is not evaluated at load
        for template in ("{{ role_name_var }}", "{{ tasks_from_var }}", "{{ file_var }}"):
            self.assertIn(template, seen)

    def test_each_template_of_the_loader_is_stopped_by_the_guard(self):
        """10.5: the guard turns each such template into template_at_load (name, tasks_from, import file)."""
        tree = {
            "playbooks/site.yml": LOADER_PLAYBOOK,
            "roles/r1/tasks/main.yml": "- {ansible.builtin.debug: {msg: x}}\n",
        }
        result = self.sandbox.run(tree)
        self.assertEqual(result.code, 0, result.stderr)
        self.assertEqual(result.play()["unknown"], [{"class": "template_at_load", "reason": "load_error"}])
        marker = os.path.join(self.sandbox.parent, "pwned")
        text = LOADER_PLAYBOOK.replace('"{{ tasks_from_var }}"', "\"{{ lookup('pipe', 'touch " + marker + "') }}\"")
        text = text.replace('name: "{{ role_name_var }}"', "name: r1")
        tree["playbooks/site.yml"] = text
        result = self.sandbox.run(tree)
        self.assertEqual(result.code, 0, result.stderr)
        self.assertFalse(os.path.exists(marker))
        self.assertEqual(result.play()["unknown"], [{"class": "template_at_load", "reason": "load_error"}])

    # -- the reserved names

    def reserved_of_ansible_core(self):
        """The reserved names, as a second reader gets them from ansible-core (10.8): the keywords of Python, the globals of
        the template engine, and the fixed names."""
        script = (
            "import json, keyword\n"
            "from ansible.plugins.loader import init_plugin_loader\n"
            "init_plugin_loader()\n"
            "from ansible._internal._templating._engine import TemplateEngine\n"
            "print(json.dumps(sorted(set(keyword.kwlist) | set(TemplateEngine().environment.globals))))\n"
        )
        done = subprocess.run([sys.executable, "-I", "-c", script], capture_output=True, text=True)
        self.assertEqual(done.returncode, 0, done.stderr)
        return set(json.loads(done.stdout))

    def test_the_list_reserved_comes_from_ansible_core(self):
        """10.8: the member reserved of the outline is sorted, and it holds what ansible-core reserves for this version."""
        run_tree = {
            "playbooks/site.yml": "---\n- hosts: g\n  gather_facts: false\n  tasks: []\n",
        }
        result = self.sandbox.run(run_tree)
        self.assertEqual(result.code, 0, result.stderr)
        reserved = result.one()["reserved"]
        self.assertEqual(reserved, sorted(reserved))
        self.assertTrue(self.reserved_of_ansible_core() <= set(reserved))
        for name in ("group_names", "groups", "hostvars", "inventory_hostname", "omit"):
            self.assertIn(name, reserved)

    def test_the_magic_variables_are_in_the_list_reserved(self):
        """10.8: a real run has no variable without the prefix ansible_ that the member reserved lacks."""
        inventory = "all:\n  children:\n    relay_hosts:\n      hosts:\n        localhost:\n          ansible_connection: local\n"
        playbook = (
            "---\n- hosts: relay_hosts\n  gather_facts: false\n  roles: [r1]\n  tasks:\n"
            "    - name: Names\n      ansible.builtin.copy:\n        content: \"{{ vars.keys() | list | to_json }}\"\n"
            "        dest: OUT/play.json\n"
        )
        role = (
            "- name: Role names\n  ansible.builtin.copy:\n    content: \"{{ vars.keys() | list | to_json }}\"\n"
            "    dest: OUT/role.json\n"
        )
        tree = {"playbooks/site.yml": playbook.replace("OUT", self.sandbox.parent), "roles/r1/tasks/main.yml": role.replace("OUT", self.sandbox.parent), "inv.yml": inventory}
        run = self.snapshot(tree)
        config = os.path.join(run, "plan", "ansible.cfg")
        env = dict(os.environ, ANSIBLE_CONFIG=config, HOME=os.path.join(run, "plan"))
        done = subprocess.run(
            ["ansible-playbook", "-i", os.path.join(run, "copy/inv.yml"), os.path.join(run, "copy/playbooks/site.yml")],
            env=env, capture_output=True, text=True, cwd=run,
        )
        self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
        names = set()
        for name in ("play.json", "role.json"):
            with open(os.path.join(self.sandbox.parent, name), encoding="utf-8") as handle:
                names |= {n for n in json.load(handle) if not n.startswith("ansible_")}
        reserved = set(self.sandbox.run(tree).one()["reserved"])
        self.assertEqual(sorted(names - reserved), [])
        # The names that the real run shows are also in the list that the helper reads from ansible-core.
        self.assertTrue({"inventory_hostname", "group_names", "groups", "playbook_dir", "role_name", "role_path"} <= names)

    # -- the key of the step

    CALLBACK = textwrap.dedent(
        '''\
        import importlib.util, json, os
        from ansible.plugins.callback import CallbackBase

        DOCUMENTATION = """
            name: keydump
            type: notification
            short_description: write the step key of each task
            description: write the step key of each task
        """
        spec = importlib.util.spec_from_file_location("built_events", os.environ["BUILT_EVENTS"])
        events = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(events)


        class CallbackModule(CallbackBase):
            CALLBACK_VERSION = 2.0
            CALLBACK_TYPE = "notification"
            CALLBACK_NAME = "keydump"
            CALLBACK_NEEDS_ENABLED = True

            def __init__(self, *args, **kwargs):
                super().__init__(*args, **kwargs)
                self.number = 0
                self.out = open(os.environ["KEYDUMP"], "a")

            def v2_playbook_on_play_start(self, play):
                self.number += 1
                events.pupitre_note_play(play, self.number)

            def _task(self, task, handler):
                line = {"key": events.pupitre_step_key(task), "path": task.get_path(), "handler": handler}
                self.out.write(json.dumps(line) + "\\n")
                self.out.flush()

            def v2_playbook_on_task_start(self, task, is_conditional):
                self._task(task, False)

            def v2_playbook_on_handler_task_start(self, task):
                self._task(task, True)
        '''
    )

    def test_the_key_of_the_events_is_the_key_of_the_outline(self):
        """10.9: the step key of the plugin (built bytes) equals the key of the helper for each task that runs."""
        run = self.snapshot(harness.FIXTURES + "/full")
        snapshot = os.path.join(run, "copy")
        os.makedirs(os.path.join(run, "callbacks"))
        with open(os.path.join(run, "callbacks", "keydump.py"), "w", encoding="utf-8") as handle:
            handle.write(self.CALLBACK)
        with open(os.path.join(run, "inv.yml"), "w", encoding="utf-8") as handle:
            handle.write("all:\n  children:\n    relay_hosts:\n      hosts:\n        localhost:\n          ansible_connection: local\n")
        config = self.run_config(run, "callback_plugins = %s\ncallbacks_enabled = keydump\n" % os.path.join(run, "callbacks"))
        dump = os.path.join(run, "keys.jsonl")
        env = dict(os.environ, ANSIBLE_CONFIG=config, HOME=os.path.join(run, "plan"), BUILT_EVENTS=harness.PLUGIN, KEYDUMP=dump)
        done = subprocess.run(
            ["ansible-playbook", "-i", os.path.join(run, "inv.yml"), os.path.join(snapshot, "playbooks/site.yml")],
            env=env, capture_output=True, text=True, cwd=run,
        )
        self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
        # The plan: the helper reads the same code. The config of the plan has no plugin of the events.
        result = harness.run_program(run)
        self.assertEqual(result.code, 0, result.stderr)
        outline_keys = {s["key"]: s for s in result.steps()}
        with open(dump, encoding="utf-8") as handle:
            events = [json.loads(line) for line in handle]
        self.assertGreaterEqual(len(events), 15)
        for event in events:
            self.assertIsNotNone(event["key"], event)
            self.assertIn(event["key"], outline_keys, event["path"])
        # The steps of an include in a loop give the same key at each item (10.9).
        looped = [e["key"] for e in events if e["path"].endswith("roles/base/tasks/more.yml:2")]
        self.assertEqual(len(looped), 2)
        self.assertEqual(looped[0], looped[1])
        # A role that a play names two times gives two keys (10.9).
        mains = [e["key"] for e in events if e["path"].endswith("roles/relay/tasks/main.yml:2")]
        self.assertEqual(len(mains), 2)
        self.assertNotEqual(mains[0], mains[1])
        # The task that is a handler and the tasks of an include link to steps with the right place.
        for event in events:
            step = outline_keys[event["key"]]
            file, _, line = event["path"].rpartition(":")
            expected = step["file"].replace("roles/", "roles/", 1) if step["file"].startswith("roles/") else step["file"]
            self.assertTrue(file.endswith("/" + expected), (file, expected))
            self.assertEqual(int(line), step["line"])

    def test_the_plugin_writes_the_step_of_each_event(self):
        """10.9, 4.20: the plugin of the binary (built bytes) writes the member step in each event
        task_start and host_result, and each key is the key of a step of the outline of the helper. The steps
        of an include in a loop share one key, and a role that a play names two times gives two keys."""
        run = self.snapshot(harness.FIXTURES + "/full")
        snapshot = os.path.join(run, "copy")
        plugins = os.path.join(run, "callbacks")
        os.makedirs(plugins)
        shutil.copyfile(harness.PLUGIN, os.path.join(plugins, "pupitre_events.py"))
        with open(os.path.join(run, "inv.yml"), "w", encoding="utf-8") as handle:
            handle.write("all:\n  children:\n    relay_hosts:\n      hosts:\n        localhost:\n          ansible_connection: local\n")
        config = self.run_config(run, "callback_plugins = %s\ncallbacks_enabled = pupitre_events\n" % plugins)
        events_file = os.path.join(run, "events.jsonl")
        env = dict(os.environ, ANSIBLE_CONFIG=config, HOME=os.path.join(run, "plan"), PUPITRE_EVENTS_FILE=events_file)
        done = subprocess.run(
            ["ansible-playbook", "-i", os.path.join(run, "inv.yml"), os.path.join(snapshot, "playbooks/site.yml")],
            env=env, capture_output=True, text=True, cwd=run,
        )
        self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
        result = harness.run_program(run)
        self.assertEqual(result.code, 0, result.stderr)
        steps = {s["key"]: s for s in result.steps()}
        with open(events_file, encoding="utf-8") as handle:
            events = [json.loads(line) for line in handle]
        starts = [e for e in events if e["kind"] == "task_start"]
        results = [e for e in events if e["kind"] == "host_result"]
        self.assertGreaterEqual(len(starts), 15)
        self.assertGreaterEqual(len(results), 15)
        for event in starts + results:
            self.assertIn("step", event, event)
            self.assertRegex(event["step"], "^[0-9a-f]{64}$")
            self.assertIn(event["step"], steps, event)
        for event in events:
            if event["kind"] not in ("task_start", "host_result"):
                self.assertNotIn("step", event, event)
        # A host_result has the key of the task_start before it.
        last = None
        for event in events:
            if event["kind"] == "task_start":
                last = event["step"]
            elif event["kind"] == "host_result":
                self.assertEqual(event["step"], last, event)
        # The include in a loop: one key at each item. A role named two times: two keys.
        looped = [e["step"] for e in starts if steps[e["step"]]["file"] == "roles/base/tasks/more.yml"]
        self.assertGreaterEqual(len(looped), 2)
        self.assertEqual(len(set(looped)), 1)
        twice = {e["step"] for e in starts if steps[e["step"]]["file"] == "roles/relay/tasks/main.yml" and steps[e["step"]]["line"] == 2}
        self.assertEqual(len(twice), 2)

    def test_the_argument_check_of_a_role_is_no_step(self):
        """10.5, 10.9, 4.20: ansible-core adds a task of validate_argument_spec before the tasks of a role with an
        argument specification. No file of the code holds that task, so the outline of the helper has no step for it,
        and its event has the mark argument_check and links to no step. A task of the code with the same module, name
        and arguments is a step, and its event has no mark."""
        check_name = "Validating arguments against arg spec 'main'"
        tree = {
            "playbooks/site.yml": (
                "---\n- name: Deploy\n  hosts: relay_hosts\n  gather_facts: false\n  roles:\n    - role: built\n"
                "  tasks:\n    - name: Step role\n      ansible.builtin.include_role:\n        name: \"built\"\n"
                "      vars:\n        port: 1\n    - name: Raw role\n      ansible.builtin.include_role:\n        name: mimic\n"
            ),
            "roles/built/meta/argument_specs.yml": (
                "argument_specs:\n  main:\n    options:\n      port:\n        default: 2\n"
                "        description: \"The port.\"\n        required: false\n        type: \"int\"\n"
            ),
            "roles/built/defaults/main.yml": "port: 2\n",
            "roles/built/tasks/main.yml": "- name: \"Show\"\n  ansible.builtin.debug:\n    msg: \"port={{ port }}\"\n",
            "roles/mimic/tasks/main.yml": (
                "- name: \"%s\"\n  ansible.builtin.validate_argument_spec:\n    argument_spec: {}\n    provided_arguments: {}\n"
                "    validate_args_context: {type: role, name: mimic, argument_spec_name: main, path: PATH}\n" % check_name
            ),
        }
        run = self.snapshot(tree)
        snapshot = os.path.join(run, "copy")
        mimic = os.path.join(snapshot, "roles/mimic/tasks/main.yml")
        with open(mimic, encoding="utf-8") as handle:
            text = handle.read().replace("PATH", os.path.join(snapshot, "roles/mimic"))
        with open(mimic, "w", encoding="utf-8") as handle:
            handle.write(text)
        plugins = os.path.join(run, "callbacks")
        os.makedirs(plugins)
        shutil.copyfile(harness.PLUGIN, os.path.join(plugins, "pupitre_events.py"))
        with open(os.path.join(run, "inv.yml"), "w", encoding="utf-8") as handle:
            handle.write("all:\n  children:\n    relay_hosts:\n      hosts:\n        localhost:\n          ansible_connection: local\n")
        config = self.run_config(run, "callback_plugins = %s\ncallbacks_enabled = pupitre_events\n" % plugins)
        events_file = os.path.join(run, "events.jsonl")
        env = dict(os.environ, ANSIBLE_CONFIG=config, HOME=os.path.join(run, "plan"), PUPITRE_EVENTS_FILE=events_file)
        done = subprocess.run(
            ["ansible-playbook", "-i", os.path.join(run, "inv.yml"), os.path.join(snapshot, "playbooks/site.yml")],
            env=env, capture_output=True, text=True, cwd=run,
        )
        self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
        result = harness.run_program(run)
        self.assertEqual(result.code, 0, result.stderr)
        steps = {s["key"]: s for s in result.steps()}
        checks = [s for s in steps.values() if s["action"] == "ansible.builtin.validate_argument_spec"]
        self.assertEqual([(s["file"], s["line"], s["name"]) for s in checks], [("roles/mimic/tasks/main.yml", 1, check_name)])
        with open(events_file, encoding="utf-8") as handle:
            starts = [e for e in map(json.loads, handle) if e["kind"] == "task_start"]
        added = [e for e in starts if e.get("argument_check")]
        self.assertEqual([e["task"] for e in added], ["built : " + check_name] * 2, starts)
        for event in added:
            self.assertIs(event["argument_check"], True)
            self.assertEqual(event["action"], "ansible.builtin.validate_argument_spec")
            self.assertNotIn(event.get("step"), steps, event)
        for event in starts:
            if not event.get("argument_check"):
                self.assertIn(event.get("step"), steps, event)
        own = [e for e in starts if e["task"] == "mimic : " + check_name]
        self.assertEqual(len(own), 1, starts)
        self.assertNotIn("argument_check", own[0])
        self.assertEqual(steps[own[0]["step"]]["action"], "ansible.builtin.validate_argument_spec")

    def test_the_key_does_not_depend_on_the_folder(self):
        """10.9: the same code in another folder gives the same keys."""
        first = self.sandbox.run(harness.FIXTURES + "/full")
        second = self.sandbox.run(harness.FIXTURES + "/full", name="elsewhere")
        self.assertEqual([s["key"] for s in first.steps()], [s["key"] for s in second.steps()])

    def keys_of_a_real_run(self, tree):
        """Run ansible-playbook on a tree with the callback of the keys, then the helper. Give the events (the key and
        the place of each task that ran) and the result of the helper."""
        run = self.snapshot(tree)
        snapshot = os.path.join(run, "copy")
        os.makedirs(os.path.join(run, "callbacks"))
        with open(os.path.join(run, "callbacks", "keydump.py"), "w", encoding="utf-8") as handle:
            handle.write(self.CALLBACK)
        with open(os.path.join(run, "inv.yml"), "w", encoding="utf-8") as handle:
            handle.write("all:\n  children:\n    relay_hosts:\n      hosts:\n        localhost:\n          ansible_connection: local\n")
        run_config = self.run_config(run, "callback_plugins = %s\ncallbacks_enabled = keydump\n" % os.path.join(run, "callbacks"))
        dump = os.path.join(run, "keys.jsonl")
        env = dict(os.environ, ANSIBLE_CONFIG=run_config, HOME=os.path.join(run, "plan"), BUILT_EVENTS=harness.PLUGIN, KEYDUMP=dump)
        done = subprocess.run(
            ["ansible-playbook", "-i", os.path.join(run, "inv.yml"), os.path.join(snapshot, "playbooks/site.yml")],
            env=env, capture_output=True, text=True, cwd=run,
        )
        self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
        with open(dump, encoding="utf-8") as handle:
            events = [json.loads(line) for line in handle]
        result = harness.run_program(run)
        self.assertEqual(result.code, 0, result.stderr)
        return events, result

    def test_a_nested_include_runs_the_file_of_the_outline(self):
        """10.5 step 4: a nested include_tasks in files/more.yml names files/x.yml. ansible-core runs
        files/files/x.yml when it exists, and the outline of the helper has the step of that file, with the key of
        the events. The analysis of 9.17 refuses this form (A8); the helper still gives the file that runs."""
        play = "---\n- name: Deploy\n  hosts: relay_hosts\n  gather_facts: false\n  tasks:\n    - name: Outer\n      ansible.builtin.{parent}: files/more.yml\n"
        for parent in ("include_tasks", "import_tasks"):
            tree = {
                "playbooks/site.yml": play.format(parent=parent),
                "playbooks/files/more.yml": "- name: Inner include\n  ansible.builtin.include_tasks: files/x.yml\n",
                "playbooks/files/x.yml": "- name: Shown\n  ansible.builtin.debug: {msg: shown}\n",
                "playbooks/files/files/x.yml": "- name: Runs\n  ansible.builtin.debug: {msg: runs}\n",
            }
            events, result = self.keys_of_a_real_run(tree)
            ran = [e for e in events if e["path"].endswith("/files/files/x.yml:1")]
            self.assertEqual(len(ran), 1, (parent, events))
            self.assertFalse([e for e in events if e["path"].endswith("/files/x.yml:1") and e not in ran], parent)
            steps = {s["key"]: s for s in result.steps()}
            for event in events:
                self.assertIn(event["key"], steps, (parent, event))
            self.assertEqual(steps[ran[0]["key"]]["file"], "playbooks/files/files/x.yml", parent)
            # With no file there, ansible-core runs files/x.yml, as the analysis reads it.
            del tree["playbooks/files/files/x.yml"]
            events, result = self.keys_of_a_real_run(tree)
            ran = [e for e in events if e["path"].endswith("/playbooks/files/x.yml:1")]
            self.assertEqual(len(ran), 1, (parent, events))
            self.assertEqual({s["key"]: s for s in result.steps()}[ran[0]["key"]]["file"], "playbooks/files/x.yml", parent)

    def test_a_name_that_starts_with_its_folder_reads_the_file_of_a_real_run(self):
        """10.5 step 6, 9.17 A8: in files/a.yml, `src: templates/t.j2` and `include_vars: vars/v.yml`. ansible-core
        2.19 and 2.20 try files/templates/templates/t.j2 and files/vars/vars/v.yml first, and 2.21 does not try these
        places. The helper calls the search function of the version that runs. So the outline reads the file that a
        real run reads, or gives load_error where the real run finds no file. The analysis reads each file in these
        places, and refuses a name with two files (the layout "both")."""
        import ansible.release

        nested_first = ansible.release.__version__.startswith(("2.19.", "2.20."))
        out = os.path.join(self.sandbox.parent, "folder-out")
        os.makedirs(out)
        play = (
            "---\n- name: Deploy\n  hosts: relay_hosts\n  gather_facts: false\n  tasks:\n"
            "    - name: Outer\n      ansible.builtin.include_tasks: files/a.yml\n"
        )
        included = (
            "- name: Render\n  ansible.builtin.template:\n    src: templates/t.j2\n    dest: OUT/template\n"
            "  ignore_errors: true\n"
            "- name: Read\n  ansible.builtin.include_vars: vars/v.yml\n  ignore_errors: true\n"
            "- name: Write\n  ansible.builtin.copy:\n    dest: OUT/vars\n    content: \"{{ v | default('') }}\"\n"
        ).replace("OUT", out)
        base = "playbooks/"
        nested = {
            base + "files/templates/templates/t.j2": "{{ nested_name | default('nested') }}",
            base + "files/vars/vars/v.yml": "v: nested\n",
        }
        root = {base + "templates/t.j2": "{{ root_name | default('root') }}", base + "vars/v.yml": "v: root\n"}
        for layout, files in (("both", dict(root, **nested)), ("nested", nested)):
            for name in ("template", "vars"):
                if os.path.exists(os.path.join(out, name)):
                    os.remove(os.path.join(out, name))
            tree = dict({base + "site.yml": play, base + "files/a.yml": included}, **files)
            _, result = self.keys_of_a_real_run(tree)
            ran = {}
            for name in ("template", "vars"):
                path = os.path.join(out, name)
                ran[name] = ""
                if os.path.exists(path):
                    with open(path, encoding="utf-8") as handle:
                        ran[name] = handle.read()
            if nested_first:
                self.assertEqual(ran, {"template": "nested", "vars": "nested"}, layout)
            elif layout == "both":
                self.assertEqual(ran, {"template": "root", "vars": "root"}, layout)
            else:
                self.assertEqual(ran, {"template": "", "vars": ""}, layout)
            read = set(result.one()["files"])
            places = {
                "nested": ("playbooks/files/templates/templates/t.j2", "playbooks/files/vars/vars/v.yml", "nested_name"),
                "root": ("playbooks/templates/t.j2", "playbooks/vars/v.yml", "root_name"),
            }
            for kind, (template, variables, used) in places.items():
                self.assertEqual(template in read, ran["template"] == kind, (layout, kind, read))
                self.assertEqual(variables in read, ran["vars"] == kind, (layout, kind, read))
                uses = [u["name"] for u in result.step("Render")["uses"]]
                self.assertEqual(used in uses, ran["template"] == kind, (layout, kind, uses))
            for step, name in (("Render", "template"), ("Read", "vars")):
                reasons = [u["reason"] for u in result.step(step)["unknown"]]
                self.assertEqual("load_error" in reasons, ran[name] == "", (layout, step, reasons))

    def test_two_tasks_on_one_line_have_one_key(self):
        """10.9: two tasks on one line of one file run with one key, so the plan cannot tell their events
        apart. The helper keeps one step for the key, with the reason load_error of the class same_place."""
        text = (
            "---\n- name: Deploy\n  hosts: relay_hosts\n  gather_facts: false\n"
            "  tasks: [{name: A, ansible.builtin.debug: {msg: a}}, {name: B, ansible.builtin.debug: {msg: b}}]\n"
        )
        events, result = self.keys_of_a_real_run({"playbooks/site.yml": text})
        self.assertEqual(len(events), 2, events)
        self.assertEqual(events[0]["key"], events[1]["key"])
        self.assertEqual([s["key"] for s in result.steps()], [events[0]["key"]])
        self.assertEqual(result.steps()[0]["unknown"], [{"class": "same_place", "reason": "load_error"}])
        self.assertEqual(result.one()["status"], "partial")

    def test_the_outline_of_the_full_fixture_goes_to_the_rust_reader(self):
        """10.4, 10.8: the helper writes the outline of the fixture `full` for this version of ansible-core.
        The Rust test `plan` reads it with the strict reader, checks it against the files of the fixture, and
        writes it back. The bytes must be the same (2.4)."""
        result = self.sandbox.run(harness.FIXTURES + "/full")
        self.assertEqual(result.code, 0, result.stderr)
        self.assertEqual(result.one()["status"], "complete")
        with open(os.path.join(RESULTS, "full.json"), "wb") as handle:
            handle.write(result.raw)


if __name__ == "__main__":
    sys.exit(harness.main(sys.argv, "real"))
