# SPDX-License-Identifier: MIT OR Apache-2.0
"""Tests of the helper of the plan on fixture published copies (10.26, level "Unit, helper").

Use: python3 -I helper_test.py <results file>

The tests run the built helper with a real ansible-core, because the helper reads the code with the
loader of Ansible. `run.sh` starts this file in a container for each supported version. Each test
cites the paragraph of the specification that it checks.
"""

import json
import os
import subprocess
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import harness  # noqa: E402
from harness import Sandbox, playbook_tree  # noqa: E402

PLAY = """\
---
- name: Deploy
  hosts: relay_hosts
  gather_facts: false
  {extra}
  tasks:
{tasks}
"""


def play(tasks, extra=""):
    """Make the text of a playbook with one play. `tasks` is the text of the tasks, with 4 spaces."""
    return PLAY.format(tasks=tasks, extra=extra)


class Base(unittest.TestCase):
    def setUp(self):
        self.sandbox = Sandbox()
        self.addCleanup(self.sandbox.close)

    def run_play(self, tasks, extra="", **files):
        result = self.sandbox.run(playbook_tree(play(tasks, extra), **files))
        self.assertEqual(result.code, 0, result.stderr)
        return result

    def run_text(self, text, **files):
        result = self.sandbox.run(playbook_tree(text, **files))
        self.assertEqual(result.code, 0, result.stderr)
        return result

    @staticmethod
    def use(step, name, path=None):
        """Give the use of a step with this name (and path)."""
        found = [u for u in step["uses"] if u["name"] == name and u.get("path") == path]
        return found[0] if found else None

    @staticmethod
    def reasons(step):
        return sorted(u["reason"] for u in step["unknown"])


class OutlineFields(Base):
    """10.8: each member of the outline, of a play and of a step."""

    def test_members_of_the_outline(self):
        """10.8: the members, the status and the canonical form."""
        result = self.run_play("    - name: One\n      ansible.builtin.debug:\n        msg: hello\n")
        outline = result.one()
        self.assertEqual(
            sorted(outline), ["ansible", "files", "format", "playbook", "plays", "reserved", "sets", "status"]
        )
        self.assertEqual(outline["format"], 1)
        self.assertEqual(outline["playbook"], "playbooks/site.yml")
        self.assertEqual(outline["status"], "complete")
        self.assertRegex(outline["ansible"], r"^2\.\d+\.\d+")
        self.assertEqual(sorted(outline["files"]), ["inventories/production/hosts.yml", "playbooks/site.yml"])
        self.assertRegex(outline["files"]["playbooks/site.yml"], "^[0-9a-f]{64}$")
        # 2.4: the bytes are the canonical form of the parsed value.
        raw = result.raw
        self.assertTrue(raw.endswith(b"}\n") and not raw.endswith(b"\n\n"))
        self.assertEqual(raw, canonical(json.loads(raw)))

    def test_the_folder_out_holds_one_file(self):
        """10.4: the folder out holds the file plan.json and no other entry."""
        result = self.run_play("    - ansible.builtin.debug:\n        msg: x\n")
        self.assertEqual(result.entries, ["plan.json"])
        self.assertEqual(result.code, 0)

    def test_the_files_are_the_files_that_the_helper_read(self):
        """10.8: the member files holds each file that the helper read, with its SHA-256, relative to the volume."""
        import hashlib

        tree = playbook_tree(
            play("    - ansible.builtin.debug:\n        msg: x\n"),
            **{"roles__unused__tasks__main.yml": "- {ansible.builtin.debug: {msg: unused}}\n"},
        )
        result = self.sandbox.run(tree)
        files = result.one()["files"]
        self.assertEqual(sorted(files), ["inventories/production/hosts.yml", "playbooks/site.yml"])
        for path, digest in files.items():
            with open(os.path.join(result.run, "copy", path), "rb") as handle:
                self.assertEqual(digest, hashlib.sha256(handle.read()).hexdigest(), path)

    def test_members_of_a_play(self):
        """10.8: play, name, hosts, facts, sets, steps, handlers and unknown."""
        text = "---\n- name: First\n  hosts: a_group\n  tasks:\n    - ansible.builtin.debug:\n        msg: x\n"
        text += "- name: Second {{ templated }}\n  hosts: b_group\n  gather_facts: false\n  tasks: []\n"
        text += "- hosts: c_group\n  gather_facts: '{{ unknown }}'\n  tasks: []\n"
        result = self.run_text(text)
        plays = result.one()["plays"]
        self.assertEqual([p["play"] for p in plays], [1, 2, 3])
        self.assertEqual([p["hosts"] for p in plays], ["a_group", "b_group", "c_group"])
        self.assertEqual([p["facts"] for p in plays], ["yes", "no", "unknown"])
        self.assertEqual(plays[1]["name"], "Second {{ templated }}")  # a name with a template stays a template
        self.assertEqual(plays[2]["name"], "")
        for member in ("sets", "steps", "handlers", "unknown"):
            self.assertIn(member, plays[0])

    def test_members_of_a_step(self):
        """10.8: key, name, action, file, line, role, flags, sets, uses, defines, unknown."""
        tasks = "    - name: Write it\n      ansible.builtin.copy:\n        content: x\n        dest: /tmp/x\n"
        tasks += "      register: written\n    - ansible.builtin.debug:\n        msg: x\n"
        result = self.run_play(tasks)
        step = result.step("Write it")
        self.assertEqual(
            sorted(step), ["action", "defines", "file", "flags", "key", "line", "name", "sets", "unknown", "uses"]
        )
        self.assertEqual(step["action"], "ansible.builtin.copy")
        self.assertEqual((step["file"], step["line"]), ("playbooks/site.yml", 7))
        self.assertEqual(step["defines"], [{"how": "register", "name": "written"}])
        self.assertRegex(step["key"], "^[0-9a-f]{64}$")
        # A task with no name has the name of its action.
        self.assertEqual(result.steps()[1]["name"], "ansible.builtin.debug")

    def test_the_flags(self):
        """10.8: the flags of a step, in byte order."""
        tasks = """\
    - name: Many
      ansible.builtin.debug:
        msg: x
      when: foo is defined
      loop: [1, 2]
      run_once: true
      delegate_to: somewhere
      ignore_errors: true
      no_log: true
      notify: a handler
      check_mode: false
      tags: never
    - name: Check on
      ansible.builtin.debug:
        msg: x
      check_mode: true
    - name: Facts
      ansible.builtin.setup:
"""
        result = self.run_play(tasks)
        self.assertEqual(
            result.step("Many")["flags"],
            ["check_mode_off", "ignore_errors", "loop", "never", "no_log", "notify", "run_once", "when"],
        )
        self.assertEqual(result.step("Check on")["flags"], ["check_mode_on"])
        self.assertEqual(result.step("Facts")["flags"], ["facts"])

    def test_handlers_and_blocks(self):
        """10.5 step 7: a block includes rescue and always; the handlers have the flag handler."""
        tasks = """\
    - name: Block
      block:
        - name: In block
          ansible.builtin.debug:
            msg: 1
      rescue:
        - name: In rescue
          ansible.builtin.debug:
            msg: 2
      always:
        - name: In always
          ansible.builtin.debug:
            msg: 3
  handlers:
    - name: A handler
      ansible.builtin.debug:
        msg: 4
"""
        result = self.run_text(play(tasks))
        names = [s["name"] for s in result.play()["steps"]]
        self.assertEqual(names, ["In block", "In rescue", "In always"])
        handlers = result.play()["handlers"]
        self.assertEqual([h["name"] for h in handlers], ["A handler"])
        self.assertIn("handler", handlers[0]["flags"])

    def test_the_order_of_ansible(self):
        """10.5 step 7: pre_tasks, roles, tasks and post_tasks in the order of Ansible."""
        text = """\
---
- name: Order
  hosts: g
  gather_facts: false
  post_tasks:
    - {name: Post, ansible.builtin.debug: {msg: 4}}
  tasks:
    - {name: Task, ansible.builtin.debug: {msg: 3}}
  roles:
    - role: r1
  pre_tasks:
    - {name: Pre, ansible.builtin.debug: {msg: 1}}
"""
        role = "- {name: Role task, ansible.builtin.debug: {msg: 2}}\n"
        result = self.sandbox.run({"playbooks/site.yml": text, "roles/r1/tasks/main.yml": role})
        self.assertEqual(result.code, 0, result.stderr)
        self.assertEqual([s["name"] for s in result.play()["steps"]], ["Pre", "Role task", "Task", "Post"])

    def test_files_and_roles(self):
        """10.8: the member files, and the path relative to the root of the volume."""
        tree = {
            "playbooks/site.yml": "---\n- hosts: g\n  gather_facts: false\n  roles: [r1]\n",
            "roles/r1/tasks/main.yml": "- {name: T, ansible.builtin.debug: {msg: '{{ v }}'}}\n",
            "roles/r1/defaults/main.yml": "v: 1\n",
        }
        result = self.sandbox.run(tree)
        self.assertEqual(result.code, 0, result.stderr)
        files = result.one()["files"]
        self.assertEqual(
            sorted(files),
            ["inventories/production/hosts.yml", "playbooks/site.yml", "roles/r1/defaults/main.yml", "roles/r1/tasks/main.yml"],
        )
        step = result.step("T")
        self.assertEqual((step["file"], step["role"]), ("roles/r1/tasks/main.yml", "r1"))

    def test_the_outline_holds_no_absolute_path(self):
        """10.8: the outline never holds an absolute path."""
        result = self.sandbox.run(harness.FIXTURES + "/full")
        self.assertEqual(result.code, 0, result.stderr)
        self.assertNotIn(result.run.encode(), result.raw)
        self.assertNotIn(b'"/', result.raw)


class Uses(Base):
    """10.6: the uses of a step."""

    def one_step(self, task_body, extra="", **files):
        """Run a play with one task named T. `task_body` holds the lines after the name, 6 spaces."""
        result = self.run_play("    - name: T\n" + task_body, extra, **files)
        return result.step("T")

    def test_each_field_of_a_task(self):
        """10.6: the fields that the helper reads, each with its own field name."""
        body = """\
      ansible.builtin.debug:
        msg: "{{ f_args }}"
      when: f_when
      changed_when: f_changed
      failed_when: f_failed
      until: f_until
      delegate_to: "{{ f_delegate }}"
      notify: "{{ f_notify }}"
      environment:
        X: "{{ f_env }}"
      vars:
        local: "{{ f_vars }}"
      become_user: "{{ f_become }}"
      loop_control:
        label: "{{ f_label }}"
      loop: "{{ f_loop }}"
"""
        step = self.one_step(body)
        fields = {u["name"]: u["fields"] for u in step["uses"]}
        expected = {
            "f_args": ["args"],
            "f_when": ["when"],
            "f_changed": ["changed_when"],
            "f_failed": ["failed_when"],
            "f_until": ["until"],
            "f_delegate": ["delegate_to"],
            "f_notify": ["notify"],
            "f_env": ["environment"],
            "f_vars": ["vars"],
            "f_become": ["become_user"],
            "f_label": ["loop_control"],
            "f_loop": ["loop"],
        }
        for name, field in expected.items():
            self.assertEqual(fields.get(name), field, name)

    def test_the_name_field(self):
        """10.6: the field name."""
        step = self.one_step("      ansible.builtin.debug:\n        msg: x\n".replace("T", "T"))
        self.assertEqual(step["uses"], [])
        result = self.run_play("    - name: 'Say {{ greeting }}'\n      ansible.builtin.debug:\n        msg: x\n")
        step = result.steps()[0]
        self.assertEqual(step["name"], "Say {{ greeting }}")
        self.assertEqual(step["uses"], [{"fields": ["name"], "name": "greeting"}])

    def test_with_lookup_is_a_field_and_a_lookup(self):
        """10.6 and 10.7: each with_<lookup> is a field and the reason lookup with the plugin name."""
        step = self.one_step("      ansible.builtin.debug:\n        msg: x\n      with_items: '{{ things }}'\n")
        self.assertEqual(self.use(step, "things")["fields"], ["with_items"])
        self.assertIn({"plugin": "items", "reason": "lookup"}, step["unknown"])
        self.assertIn("loop", step["flags"])

    def test_args_at_each_depth(self):
        """10.6: each text of the arguments of the module, at each depth."""
        body = "      ansible.builtin.debug:\n        msg:\n          a:\n            - '{{ deep.name }}'\n"
        step = self.one_step(body)
        self.assertEqual(self.use(step, "deep", ["name"])["fields"], ["args"])

    def test_keyword_args_are_args(self):
        """10.6: the keyword args is a field too."""
        body = "      ansible.builtin.debug:\n      args:\n        msg: '{{ from_args }}'\n"
        step = self.one_step(body)
        self.assertEqual(self.use(step, "from_args")["fields"], ["args"])

    def test_bare_expressions(self):
        """10.6: when, changed_when, failed_when and until are bare expressions."""
        step = self.one_step("      ansible.builtin.debug:\n        msg: x\n      when: a_var == 'x' and b_var.c\n")
        self.assertIsNotNone(self.use(step, "a_var"))
        self.assertIsNotNone(self.use(step, "b_var", ["c"]))
        self.assertIsNone(self.use(step, "x"))

    def test_a_text_without_marker_is_no_template(self):
        """10.6: a text with no {{ or {% is not a template."""
        step = self.one_step("      ansible.builtin.debug:\n        msg: plain text with a_var\n")
        self.assertEqual(step["uses"], [])

    def test_names_that_the_template_sets(self):
        """10.6: a name that {% set %}, {% for %} or {% macro %} declares is not a use."""
        text = "{% set a = 1 %}{% for i in items %}{{ i }}{{ loop.index }}{% endfor %}{% macro m(x) %}{{ x }}{% endmacro %}{{ a }}{{ b }}"
        step = self.one_step("      ansible.builtin.debug:\n        msg: " + json.dumps(text) + "\n")
        self.assertEqual(sorted(u["name"] for u in step["uses"]), ["b", "items"])

    def test_the_names_of_jinja_meta(self):
        """10.6: the rule of jinja2.meta.find_undeclared_variables."""
        import jinja2
        import jinja2.meta

        class Any(dict):
            def __contains__(self, name):
                return True

            def get(self, name, default=None):
                return lambda *a, **k: None

        samples = [
            "{{ a }}{{ b.c }}{% set d = 1 %}{{ d }}",
            "{% for i in xs %}{{ i }}{% endfor %}{{ i }}",
            "{% macro m(p) %}{{ p }}{{ q }}{% endmacro %}{{ m(1) }}",
            "{% if x is defined %}{{ x | default(y) }}{% endif %}",
            "{{ range(3) }}{{ lookup('env', w) }}",
        ]
        env = jinja2.Environment(extensions=["jinja2.ext.do", "jinja2.ext.loopcontrols"])
        env.globals = {}  # Jinja2 does not report its own globals; the plan keeps them as uses of reserved names
        env.filters = Any(env.filters)
        env.tests = Any(env.tests)
        for sample in samples:
            expected = jinja2.meta.find_undeclared_variables(env.parse(sample))
            step = self.one_step("      ansible.builtin.debug:\n        msg: " + json.dumps(sample) + "\n")
            got = {u["name"] for u in step["uses"]}
            # lookup, query and q are lookups, not uses (10.6); range is a name that the template reads.
            self.assertEqual(got, expected - {"lookup"}, sample)

    def test_access_paths(self):
        """10.6: each .<attribute>, each [<constant text>] and each [<constant integer>] after the name."""
        step = self.one_step(
            "      ansible.builtin.debug:\n        msg: \"{{ relay_config.limits['max_clients'] }} {{ items[0].name }}\"\n"
        )
        self.assertEqual(self.use(step, "relay_config", ["limits", "max_clients"])["fields"], ["args"])
        self.assertIsNotNone(self.use(step, "items", [0, "name"]))

    def test_a_subscript_that_is_not_a_constant_ends_the_path(self):
        """10.6: the use has the member open."""
        step = self.one_step(
            "      ansible.builtin.debug:\n        msg: \"{{ cfg.a[key].b }}\"\n"
        )
        use = self.use(step, "cfg", ["a"])
        self.assertTrue(use["open"])
        self.assertIsNotNone(self.use(step, "key"))  # the subscript holds a use of its own

    def test_hostvars_and_vars(self):
        """10.6: hostvars[inventory_hostname].<name>, vars["<name>"] and hostvars["<host id>"].<name>."""
        text = (
            "{{ hostvars[inventory_hostname].alpha }} {{ vars['beta'].c }} {{ hostvars['web1'].gamma }} "
            "{{ hostvars.web2.delta }}"
        )
        step = self.one_step("      ansible.builtin.debug:\n        msg: " + json.dumps(text) + "\n")
        self.assertEqual(self.use(step, "alpha"), {"fields": ["args"], "name": "alpha"})
        self.assertIsNotNone(self.use(step, "beta", ["c"]))
        self.assertEqual(self.use(step, "gamma"), {"fields": ["args"], "host": "web1", "name": "gamma"})
        self.assertEqual(self.use(step, "delta")["host"], "web2")
        self.assertEqual(step["unknown"], [])

    def test_indirect_subscripts(self):
        """10.6 and 10.7: each other subscript of hostvars or vars gives the reason indirect."""
        for text in ("{{ hostvars[other_host].x }}", "{{ vars[name_var] }}", "{{ hostvars }}", "{{ vars }}"):
            step = self.one_step("      ansible.builtin.debug:\n        msg: " + json.dumps(text) + "\n")
            self.assertEqual(self.reasons(step), ["indirect"], text)

    def test_the_secret_files_of_the_unit(self):
        """10.6: pupitre_secret_files[pupitre_unit] is a use with the unit as first step of its path."""
        text = "{{ pupitre_secret_files[pupitre_unit]['tls.key'] }}"
        step = self.one_step("      ansible.builtin.debug:\n        msg: " + json.dumps(text) + "\n")
        use = self.use(step, "pupitre_secret_files", ["$unit", "tls.key"])
        self.assertIsNotNone(use)
        self.assertNotIn("open", use)
        self.assertIsNotNone(self.use(step, "pupitre_unit"))

    def test_lookups(self):
        """10.6 and 10.7: lookup("vars") is a use; each other lookup is the reason lookup with its plugin."""
        text = "{{ lookup('vars', 'target') }} {{ query('vars', 'second') }} {{ lookup('env', arg_var) }}"
        step = self.one_step("      ansible.builtin.debug:\n        msg: " + json.dumps(text) + "\n")
        self.assertIsNotNone(self.use(step, "target"))
        self.assertIsNotNone(self.use(step, "second"))
        self.assertIsNotNone(self.use(step, "arg_var"))  # the arguments of a lookup can hold uses
        self.assertEqual(step["unknown"], [{"plugin": "env", "reason": "lookup"}])
        step = self.one_step("      ansible.builtin.debug:\n        msg: \"{{ lookup('vars', dyn_name) }}\"\n")
        self.assertEqual(self.reasons(step), ["indirect"])

    def test_guards(self):
        """10.6: default, d, is defined, is undefined and is none guard a use."""
        text = (
            "{{ a | default('x') }} {{ b | d('x') }} {{ c }} {% if e is defined %}{{ e }}{% endif %}"
            "{{ f.g | default(1) }}"
        )
        step = self.one_step("      ansible.builtin.debug:\n        msg: " + json.dumps(text) + "\n")
        guarded = {(u["name"], tuple(u.get("path", ()))): u.get("guarded", False) for u in step["uses"]}
        self.assertEqual(
            guarded,
            {("a", ()): True, ("b", ()): True, ("c", ()): False, ("e", ()): True, ("f", ("g",)): True},
        )

    def test_a_condition_guards_the_other_fields(self):
        """10.6: a use is guarded when a condition of the step tests it."""
        body = "      ansible.builtin.debug:\n        msg: '{{ t }} {{ u }} {{ v }}'\n"
        body += "      when: t is defined and u is none and v is undefined\n"
        step = self.one_step(body)
        self.assertTrue(all(self.use(step, n).get("guarded") for n in "tuv"))
        self.assertFalse(self.use(step, "t")["fields"] != ["args", "when"])

    def test_one_use_for_each_name_and_path(self):
        """10.6: one use for each name and path of a step, with the list of its fields."""
        body = "      ansible.builtin.debug:\n        msg: '{{ a.b }} {{ a.b }}'\n      when: a.b\n"
        step = self.one_step(body)
        self.assertEqual(len([u for u in step["uses"] if u["name"] == "a"]), 1)
        self.assertEqual(self.use(step, "a", ["b"])["fields"], ["args", "when"])

    def test_too_many_uses(self):
        """10.6 and 10.7: a step above max_uses_per_step has no uses and the reason too_many_uses."""
        names = " ".join("{{ v%d }}" % n for n in range(5))
        tree = playbook_tree(play("    - name: T\n      ansible.builtin.debug:\n        msg: '" + names + "'\n"))
        result = self.sandbox.run(tree, limits={"max_uses_per_step": 4})
        self.assertEqual(result.code, 0, result.stderr)
        step = result.step("T")
        self.assertEqual(step["uses"], [])
        self.assertEqual(self.reasons(step), ["too_many_uses"])
        self.assertEqual(result.one()["status"], "partial")
        # At the limit, the uses stay.
        result = self.sandbox.run(tree, limits={"max_uses_per_step": 5}, name="second")
        self.assertEqual(len(result.step("T")["uses"]), 5)


class Reasons(Base):
    """10.7: each reason of the closed list that the helper writes."""

    def test_indirect(self):
        """10.7 indirect: hostvars, vars or lookup("vars") with a name that is not a constant."""
        step = self.one_step_text("{{ hostvars[x].y }}")
        self.assertEqual(step["unknown"], [{"reason": "indirect"}])

    def one_step_text(self, text):
        result = self.run_play("    - name: T\n      ansible.builtin.debug:\n        msg: " + json.dumps(text) + "\n")
        return result.step("T")

    def test_lookup(self):
        """10.7 lookup: a lookup other than vars, with the name of its plugin."""
        step = self.one_step_text("{{ lookup('pipe', 'id') }}")
        self.assertEqual(step["unknown"], [{"plugin": "pipe", "reason": "lookup"}])
        self.assertEqual(self.run_play("    - {name: U, ansible.builtin.debug: {msg: '{{ q(\"env\", \"HOME\") }}'}}\n").step("U")["unknown"], [{"plugin": "env", "reason": "lookup"}])

    def test_templated_fact(self):
        """10.7 templated_fact: a set_fact whose names come from a template."""
        tasks = "    - name: T\n      ansible.builtin.set_fact:\n        '{{ fact_name }}': 1\n        plain: 2\n        cacheable: true\n"
        step = self.run_play(tasks).step("T")
        self.assertEqual(self.reasons(step), ["templated_fact"])
        self.assertEqual(step["defines"], [{"how": "set_fact", "name": "plain"}])

    def test_a_template_with_a_templated_src(self):
        """10.3 step 5 and 10.8: a step of the module template with a templated src has no file: load_error, class template_src."""
        for src, name in (("{{ release_dir }}/x.j2", "release_dir"), ("{{ other_dir['k'] }}", "other_dir")):
            tasks = "    - name: T\n      ansible.builtin.template:\n        src: \"" + src + "\"\n        dest: /tmp/x\n"
            step = self.run_play(tasks).step("T")
            self.assertEqual(step["unknown"], [{"class": "template_src", "reason": "load_error"}], src)
            # The uses of the fields stay; the template file is unknown.
            self.assertIsNotNone(self.use(step, name, ["k"] if "other_dir" in src else None))

    def test_a_template_with_no_file(self):
        """10.3 step 5: a step of the module template whose file does not exist gets load_error."""
        tasks = "    - name: T\n      ansible.builtin.template:\n        src: absent.j2\n        dest: /tmp/x\n"
        step = self.run_play(tasks).step("T")
        self.assertEqual(self.reasons(step), ["load_error"])

    def test_an_include_of_a_template_outside_the_item(self):
        """10.6 and 10.7: a constant name of a file outside the copy gives load_error, class template_src."""
        tree = playbook_tree(
            play("    - name: T\n      ansible.builtin.template:\n        src: main.j2\n        dest: /tmp/x\n")
        )
        tree["playbooks/templates/main.j2"] = "{% include '/etc/hostname' %}x"
        result = self.sandbox.run(tree)
        self.assertEqual(result.code, 0, result.stderr)
        self.assertEqual(result.step("T")["unknown"], [{"class": "template_src", "reason": "load_error"}])

    def test_an_indirect_include_in_a_template(self):
        """10.6 and 10.7: {% include var %} gives indirect."""
        tree = playbook_tree(
            play("    - name: T\n      ansible.builtin.template:\n        src: main.j2\n        dest: /tmp/x\n")
        )
        tree["playbooks/templates/main.j2"] = "{% include which_file %}{% import other as o %}"
        result = self.sandbox.run(tree)
        self.assertEqual(result.code, 0, result.stderr)
        self.assertEqual(self.reasons(result.step("T")), ["indirect"])

    def test_load_error_of_a_play(self):
        """10.7 load_error: the play has no step; the class, the file and the line stay; other plays load."""
        text = "---\n- name: Broken\n  hosts: g\n  tasks:\n    - name: Bad\n      no_such_module_here: {}\n"
        text += "- name: Fine\n  hosts: g\n  gather_facts: false\n  tasks:\n    - {name: OK, ansible.builtin.debug: {msg: x}}\n"
        result = self.run_text(text)
        broken, fine = result.one()["plays"]
        self.assertEqual(broken["steps"], [])
        self.assertEqual(len(broken["unknown"]), 1)
        error = broken["unknown"][0]
        self.assertEqual(error["reason"], "load_error")
        self.assertEqual(error["class"], "AnsibleParserError")
        self.assertEqual((error["file"], error["line"]), ("playbooks/site.yml", 5))
        self.assertEqual([s["name"] for s in fine["steps"]], ["OK"])
        self.assertEqual(result.one()["status"], "partial")

    def test_load_error_of_a_template_text(self):
        """10.7 load_error: a text that Jinja2 cannot parse."""
        step = self.one_step_text("{{ a b }}")
        self.assertEqual(step["unknown"], [{"class": "TemplateSyntaxError", "reason": "load_error"}])

    def test_the_status_is_complete_without_reason(self):
        """10.8: complete when no member unknown holds a reason."""
        result = self.run_play("    - {name: T, ansible.builtin.debug: {msg: x}}\n")
        self.assertEqual(result.one()["status"], "complete")

    def test_hosts_pattern_is_not_a_reason_of_the_helper(self):
        """10.7 hosts_pattern: Pupitre adds it (10.12). The helper writes the pattern as text."""
        result = self.run_text("---\n- hosts: 'a:!b'\n  gather_facts: false\n  tasks: []\n")
        self.assertEqual(result.play()["hosts"], "a:!b")
        self.assertEqual(result.play()["unknown"], [])


class Guard(Base):
    """10.5: the guard of the templates that the loader evaluates."""

    def marker_tree(self, marker, tasks_from="{{ lookup('pipe', 'touch MARKER') }}"):
        playbook = (
            "---\n- name: Guarded\n  hosts: g\n  gather_facts: false\n  tasks:\n"
            "    - name: Role\n      ansible.builtin.import_role:\n        name: r1\n        tasks_from: \""
            + tasks_from.replace("MARKER", marker)
            + "\"\n"
            "- name: Next\n  hosts: g\n  gather_facts: false\n  tasks:\n    - {name: OK, ansible.builtin.debug: {msg: x}}\n"
        )
        return {"playbooks/site.yml": playbook, "roles/r1/tasks/main.yml": "- {ansible.builtin.debug: {msg: x}}\n"}

    def test_a_lookup_in_tasks_from_is_never_run(self):
        """10.5: tasks_from with a lookup gives template_at_load and runs nothing."""
        marker = os.path.join(self.sandbox.parent, "pwned")
        result = self.sandbox.run(self.marker_tree(marker))
        self.assertEqual(result.code, 0, result.stderr)
        self.assertFalse(os.path.exists(marker), "the lookup ran")
        guarded, nxt = result.one()["plays"]
        self.assertEqual(guarded["steps"], [])
        self.assertEqual(guarded["unknown"], [{"class": "template_at_load", "reason": "load_error"}])
        self.assertEqual([s["name"] for s in nxt["steps"]], ["OK"])  # the load of the other plays continues
        self.assertEqual(result.one()["status"], "partial")

    def test_each_place_that_the_loader_evaluates(self):
        """10.5: the name of a role, tasks_from, the file of an import and a variable file."""
        places = {
            "import_role name": "      ansible.builtin.import_role:\n        name: \"{{ r }}\"\n",
            "import_role tasks_from": "      ansible.builtin.import_role:\n        name: r1\n        tasks_from: \"{{ t }}\"\n",
            "import_tasks file": "      ansible.builtin.import_tasks: \"{{ f }}\"\n",
        }
        for place, body in places.items():
            tree = {
                "playbooks/site.yml": play("    - name: T\n" + body),
                "roles/r1/tasks/main.yml": "- {ansible.builtin.debug: {msg: x}}\n",
            }
            result = self.sandbox.run(tree)
            self.assertEqual(result.code, 0, (place, result.stderr))
            self.assertEqual(
                result.play()["unknown"], [{"class": "template_at_load", "reason": "load_error"}], place
            )

    def test_a_play_name_is_no_template_at_load(self):
        """10.5: the name of a play is not evaluated by the loader, so it never gives the reason."""
        result = self.run_text("---\n- name: 'Deploy {{ name_var }}'\n  hosts: g\n  gather_facts: false\n  tasks:\n    - {name: T, ansible.builtin.debug: {msg: x}}\n")
        self.assertEqual(result.play()["unknown"], [])
        self.assertEqual(result.play()["name"], "Deploy {{ name_var }}")


class Includes(Base):
    """10.5 steps 3 and 4: the static imports and the includes."""

    def test_a_dynamic_include_of_a_file(self):
        """10.5 step 4: the file of an include_tasks is loaded; its steps have the flag dynamic."""
        tree = {
            "playbooks/site.yml": play("    - name: Inc\n      ansible.builtin.include_role:\n        name: r1\n"),
            "roles/r1/tasks/main.yml": "- name: Inc file\n  ansible.builtin.include_tasks: more.yml\n  loop: [a, b]\n",
            "roles/r1/tasks/more.yml": "- name: Inner\n  ansible.builtin.debug:\n    msg: '{{ item }}'\n",
        }
        result = self.sandbox.run(tree)
        self.assertEqual(result.code, 0, result.stderr)
        names = [s["name"] for s in result.play()["steps"]]
        self.assertEqual(names, ["Inc", "Inc file", "Inner"])
        inc, inc_file, inner = result.play()["steps"]
        self.assertEqual(inc["include"], {"kind": "include_role", "target": "r1"})
        self.assertEqual(inc_file["include"], {"kind": "include_tasks", "target": "more.yml"})
        self.assertIn("dynamic", inc["flags"])
        self.assertIn("dynamic", inner["flags"])
        self.assertEqual(inner["file"], "roles/r1/tasks/more.yml")
        self.assertIn(inc_file["key"], [s["key"] for s in result.play()["steps"]])
        self.assertEqual(len({s["key"] for s in result.play()["steps"]}), 3)

    def test_the_steps_of_an_include_in_a_loop_have_its_loop_variable(self):
        """10.10: a step that an include in a loop loads runs at each item with the loop variable of the include, so
        the variable is in its member defines. The acceptance lab found such a use with the source `undefined`."""
        tree = {
            "playbooks/site.yml": play("    - name: Inc\n      ansible.builtin.include_role:\n        name: r1\n"),
            "roles/r1/tasks/main.yml": (
                "- name: Inc file\n  ansible.builtin.include_tasks: more.yml\n  loop: [a, b]\n"
                "  loop_control:\n    loop_var: round\n"
            ),
            "roles/r1/tasks/more.yml": (
                "- name: Inner\n  ansible.builtin.debug:\n    msg: '{{ round }}'\n"
                "- name: Deeper\n  ansible.builtin.include_tasks: deeper.yml\n  loop: [1]\n"
            ),
            "roles/r1/tasks/deeper.yml": "- name: Deepest\n  ansible.builtin.debug:\n    msg: '{{ round }} {{ item }}'\n",
        }
        result = self.sandbox.run(tree)
        self.assertEqual(result.code, 0, result.stderr)
        round_ = {"how": "loop_var", "name": "round"}
        item = {"how": "loop_var", "name": "item"}
        self.assertNotIn("defines", result.step("Inc"))
        self.assertEqual(result.step("Inc file")["defines"], [round_])
        self.assertEqual(result.step("Inner")["defines"], [round_])
        self.assertEqual(result.step("Deeper")["defines"], [item, round_])
        self.assertEqual(result.step("Deepest")["defines"], [item, round_])

    def test_a_static_import(self):
        """10.5 step 3: a static import has a step with its include, with no flag dynamic, before its tasks."""
        tree = {
            "playbooks/site.yml": play("    - name: Imp\n      ansible.builtin.import_role:\n        name: r1\n"),
            "roles/r1/tasks/main.yml": "- name: Inner\n  ansible.builtin.debug:\n    msg: x\n",
        }
        result = self.sandbox.run(tree)
        self.assertEqual(result.code, 0, result.stderr)
        imp, inner = result.play()["steps"]
        self.assertEqual(imp["include"], {"kind": "import_role", "target": "r1"})
        self.assertNotIn("dynamic", imp["flags"])
        self.assertEqual(inner["name"], "Inner")

    def test_a_recursive_include(self):
        """10.5 step 4: an include of itself gives a load_error and ends."""
        tree = {
            "playbooks/site.yml": play("    - name: Imp\n      ansible.builtin.include_role:\n        name: r1\n"),
            "roles/r1/tasks/main.yml": "- name: Again\n  ansible.builtin.include_tasks: main.yml\n",
        }
        result = self.sandbox.run(tree)
        self.assertEqual(result.code, 0, result.stderr)
        steps = result.play()["steps"]
        self.assertEqual(steps[-1]["unknown"], [{"class": "include_recursion", "reason": "load_error"}])

    def test_a_template_in_the_name_of_an_include(self):
        """10.5: a name with a marker is not loaded; the step has load_error (the analysis refuses it earlier, 9.17 A8)."""
        tree = {
            "playbooks/site.yml": play("    - name: Imp\n      ansible.builtin.include_tasks: '{{ f }}'\n"),
        }
        result = self.sandbox.run(tree)
        self.assertEqual(result.code, 0, result.stderr)
        self.assertEqual(result.step("Imp")["unknown"], [{"class": "template_at_load", "reason": "load_error"}])

    def test_the_template_file_and_its_includes(self):
        """10.5 step 6 and 10.6: the uses of a template file, and of each include with a constant name."""
        tree = {
            "playbooks/site.yml": play("    - name: T\n      ansible.builtin.template:\n        src: main.j2\n        dest: /tmp/x\n"),
            "playbooks/templates/main.j2": "{{ in_main.a }}{% include 'part.j2' %}",
            "playbooks/templates/part.j2": "{{ in_part }}{% set local = 1 %}{{ local }}",
        }
        result = self.sandbox.run(tree)
        self.assertEqual(result.code, 0, result.stderr)
        step = result.step("T")
        self.assertEqual(self.use(step, "in_main", ["a"])["fields"], ["template"])
        self.assertEqual(self.use(step, "in_part")["fields"], ["template"])
        self.assertIsNone(self.use(step, "local"))
        self.assertEqual(step["unknown"], [])
        self.assertEqual(
            sorted(result.one()["files"]),
            ["inventories/production/hosts.yml", "playbooks/site.yml", "playbooks/templates/main.j2", "playbooks/templates/part.j2"],
        )

    def test_a_template_of_a_role(self):
        """10.5 step 6: the search path of the module, with the templates of the role."""
        tree = {
            "playbooks/site.yml": play("    - name: Imp\n      ansible.builtin.import_role:\n        name: r1\n"),
            "roles/r1/tasks/main.yml": "- name: T\n  ansible.builtin.template:\n    src: a.j2\n    dest: /tmp/x\n",
            "roles/r1/templates/a.j2": "{{ role_template_var }}",
        }
        result = self.sandbox.run(tree)
        self.assertEqual(result.code, 0, result.stderr)
        step = result.step("T")
        self.assertEqual(self.use(step, "role_template_var")["fields"], ["template"])
        self.assertIn("roles/r1/templates/a.j2", result.one()["files"])


class SamePlace(Base):
    """10.9: two tasks on one line of one file have one key. The helper keeps the first step, gives it
    the reason load_error with the class same_place, and the outline is partial. It never drops a step in silence."""

    SAME = [{"class": "same_place", "reason": "load_error"}]
    HEAD = "---\n- name: Deploy\n  hosts: relay_hosts\n  gather_facts: false\n"
    MORE = "- name: Read another host\n  ansible.builtin.debug:\n    msg: \"{{ hostvars['host-b'].relay_config }}\"\n"

    def outline_of(self, tasks):
        tree = {
            "playbooks/site.yml": self.HEAD + tasks,
            "playbooks/files/more.yml": self.MORE,
        }
        result = self.sandbox.run(tree)
        self.assertEqual(result.code, 0, result.stderr)
        return result

    def test_a_second_task_on_the_line_of_a_task(self):
        result = self.outline_of(
            "  tasks: [{name: Say hello, ansible.builtin.debug: {msg: hello}},"
            " {name: More, ansible.builtin.include_tasks: files/more.yml}]\n"
        )
        self.assertEqual([s["name"] for s in result.steps()], ["Say hello"])
        self.assertEqual(result.step("Say hello")["unknown"], self.SAME)
        self.assertEqual(result.one()["status"], "partial")

    def test_a_second_task_of_a_block_on_one_line(self):
        result = self.outline_of(
            "  tasks:\n    - name: Say hello\n      ansible.builtin.debug: {msg: hello}\n"
            "    - block: [{name: A, ansible.builtin.debug: {msg: a}},"
            " {name: B, ansible.builtin.debug: {msg: \"{{ hostvars['host-b'].relay_config.storage }}\"}}]\n"
        )
        self.assertEqual([s["name"] for s in result.steps()], ["Say hello", "A"])
        self.assertEqual(result.step("Say hello")["unknown"], [])
        self.assertEqual(result.step("A")["unknown"], self.SAME)
        self.assertEqual(result.one()["status"], "partial")

    def test_an_alias_of_a_task(self):
        result = self.outline_of(
            "  tasks:\n    - &t\n      name: A\n      ansible.builtin.debug: {msg: \"{{ relay_config.log.level }}\"}\n    - *t\n"
        )
        self.assertEqual(result.step("A")["unknown"], self.SAME)
        self.assertEqual(result.one()["status"], "partial")

    def test_tasks_on_their_own_lines_give_a_complete_outline(self):
        result = self.outline_of(
            "  tasks:\n    - {name: Say hello, ansible.builtin.debug: {msg: hello}}\n"
            "    - {name: More, ansible.builtin.include_tasks: files/more.yml}\n"
        )
        self.assertEqual([s["name"] for s in result.steps()], ["Say hello", "More", "Read another host"])
        self.assertEqual(result.one()["status"], "complete")


class NestedIncludes(Base):
    """10.5 step 4: ansible-core 2.19 to 2.21 looks for the file of a nested include_tasks first in the
    folder of each include above it (IncludedFile.process_include_results). The helper loads the same file."""

    PLAY = "---\n- name: Deploy\n  hosts: all\n  gather_facts: false\n  tasks:\n    - name: Outer\n      ansible.builtin.{parent}: files/more.yml\n"
    MORE = "- name: Inner include\n  ansible.builtin.include_tasks: files/x.yml\n"
    SHOWN = "- name: Shown\n  ansible.builtin.debug: {msg: shown}\n"
    RUNS = "- name: Runs\n  ansible.builtin.debug: {msg: runs}\n"

    def tree(self, parent, nested=True):
        tree = {
            "playbooks/site.yml": self.PLAY.format(parent=parent),
            "playbooks/files/more.yml": self.MORE,
            "playbooks/files/x.yml": self.SHOWN,
        }
        if nested:
            tree["playbooks/files/files/x.yml"] = self.RUNS
        return tree

    def test_the_folder_of_the_include_above_comes_first(self):
        for parent in ("include_tasks", "import_tasks"):
            result = self.sandbox.run(self.tree(parent))
            self.assertEqual(result.code, 0, result.stderr)
            self.assertEqual([s["name"] for s in result.steps()], ["Outer", "Inner include", "Runs"], parent)
            self.assertEqual(result.step("Runs")["file"], "playbooks/files/files/x.yml", parent)
            self.assertIn("playbooks/files/files/x.yml", result.one()["files"], parent)
            self.assertNotIn("playbooks/files/x.yml", result.one()["files"], parent)
            self.assertEqual(result.one()["status"], "complete", parent)

    def test_with_no_file_there_the_folder_of_the_playbook(self):
        for parent in ("include_tasks", "import_tasks"):
            result = self.sandbox.run(self.tree(parent, nested=False))
            self.assertEqual(result.code, 0, result.stderr)
            self.assertEqual([s["name"] for s in result.steps()], ["Outer", "Inner include", "Shown"], parent)
            self.assertEqual(result.step("Shown")["file"], "playbooks/files/x.yml", parent)


class Sets(Base):
    """10.8: the sets of variables, their sources and the kinds of their values."""

    FIXTURE = {
        "playbooks/site.yml": """\
---
- name: Sets
  hosts: g
  gather_facts: false
  vars:
    v_text: plain
    v_int: 7443
    v_float: 1.5
    v_bool: yes
    v_null:
    v_template: "{{ other_var.x }} text"
    v_object:
      a:
        b: 1
      c: [1, {d: 2}]
    v_list: [1, 2]
    v_vault: !vault |
      $ANSIBLE_VAULT;1.1;AES256
      3633383530
    v_long: "%s"
  vars_files:
    - vars/extra.yml
  roles:
    - role: r1
      role_param: given
      vars:
        role_var: given too
  tasks:
    - name: Load
      ansible.builtin.include_vars: vars/more.yml
    - name: Block
      vars:
        block_var: 1
      block:
        - name: Inner
          vars:
            task_var: 2
          ansible.builtin.debug:
            msg: x
    - name: Imported role
      ansible.builtin.import_role:
        name: r1
      vars:
        import_param: 3
    - name: Included file
      ansible.builtin.include_tasks: more.yml
      vars:
        include_param: 4
""" % ("x" * 300),
        "playbooks/vars/extra.yml": "extra_value: 5\n",
        "playbooks/vars/more.yml": "more_value: 6\n",
        "roles/r1/defaults/main.yml": "# comment\nr_default: 1\n",
        "roles/r1/vars/main.yml": "r_var: 2\n",
        "roles/r1/tasks/main.yml": "- {name: Role task, ansible.builtin.debug: {msg: x}}\n",
        "roles/r1/tasks/more.yml": "- {name: More task, ansible.builtin.debug: {msg: x}}\n",
    }

    def setUp(self):
        super().setUp()
        tree = dict(self.FIXTURE)
        tree["roles/r1/tasks/more.yml"] = tree["roles/r1/tasks/more.yml"]
        tree["playbooks/site.yml"] = tree["playbooks/site.yml"].replace(
            "      ansible.builtin.include_tasks: more.yml", "      ansible.builtin.include_role:\n        name: r1\n        tasks_from: more"
        )
        self.result = self.sandbox.run(tree)
        self.assertEqual(self.result.code, 0, self.result.stderr)
        self.sets = self.result.one()["sets"]

    def of(self, source, name=None):
        found = [s for s in self.sets if s["source"] == source and (name is None or any(v["name"] == name for v in s["variables"]))]
        self.assertEqual(len(found), 1, (source, name, [s["source"] for s in self.sets]))
        return found[0]

    def variable(self, source, name):
        return [v for v in self.of(source, name)["variables"] if v["name"] == name][0]

    def test_every_source(self):
        """10.8: play_vars, vars_file, include_vars, role_default, role_vars, block_vars, task_vars, role_param."""
        sources = {s["source"] for s in self.sets}
        self.assertEqual(
            sources,
            {"play_vars", "vars_file", "include_vars", "role_default", "role_vars", "block_vars", "task_vars", "role_param"},
        )
        # Each id is unique and in the order of the array, from 1.
        self.assertEqual([s["id"] for s in self.sets], list(range(1, len(self.sets) + 1)))

    def test_the_kinds_of_the_values(self):
        """10.8: text, integer, float, boolean, null, template, object, list and encrypted."""
        kinds = {v["name"]: v["value"] for v in self.of("play_vars")["variables"]}
        self.assertEqual(kinds["v_text"], {"kind": "text", "text": "plain"})
        self.assertEqual(kinds["v_int"], {"kind": "integer", "text": "7443"})
        self.assertEqual(kinds["v_float"], {"kind": "float", "text": "1.5"})
        self.assertEqual(kinds["v_bool"], {"kind": "boolean", "text": "true"})
        self.assertEqual(kinds["v_null"]["kind"], "null")
        self.assertEqual(kinds["v_vault"], {"kind": "encrypted"})
        self.assertEqual(kinds["v_list"]["kind"], "list")
        template = kinds["v_template"]
        self.assertEqual(template["kind"], "template")
        self.assertEqual(template["text"], "{{ other_var.x }} text")
        self.assertEqual(template["uses"], [{"name": "other_var", "path": ["x"]}])

    def test_paths_inside_a_value(self):
        """10.8: the paths of an object, names only, to the depth of 8."""
        value = {v["name"]: v["value"] for v in self.of("play_vars")["variables"]}["v_object"]
        self.assertEqual(value["kind"], "object")
        self.assertEqual(value["paths"], [["a"], ["a", "b"], ["c"], ["c", "d"]])

    def test_a_long_text_has_no_text_member(self):
        """10.8: the text only when it has 256 bytes or less."""
        value = {v["name"]: v["value"] for v in self.of("play_vars")["variables"]}["v_long"]
        self.assertEqual(value, {"kind": "text"})

    def test_the_depth_of_the_paths(self):
        """10.8: a path inside a value stops at the depth 8."""
        deep = "{a: {b: {c: {d: {e: {f: {g: {h: {i: {j: 1}}}}}}}}}}"
        text = "---\n- hosts: g\n  gather_facts: false\n  vars:\n    deep: " + deep + "\n  tasks: []\n"
        result = self.run_text(text)
        paths = result.one()["sets"][0]["variables"][0]["value"]["paths"]
        self.assertEqual(max(len(p) for p in paths), 8)

    def test_the_lines(self):
        """10.8 and 10.9: each variable has the line of its name in the file."""
        self.assertEqual(self.variable("role_default", "r_default")["line"], 2)
        self.assertEqual(self.variable("vars_file", "extra_value")["line"], 1)
        self.assertEqual(self.variable("play_vars", "v_int")["line"], 7)
        lines = self.FIXTURE["playbooks/site.yml"].split("\n")
        self.assertEqual(self.variable("task_vars", "task_var")["line"], lines.index("            task_var: 2") + 1)

    def test_files_and_roles_of_the_sets(self):
        """10.8: each set has its file, and its role when it is in a role."""
        default = self.of("role_default")
        self.assertEqual((default["file"], default["role"]), ("roles/r1/defaults/main.yml", "r1"))
        self.assertEqual(self.of("vars_file")["file"], "playbooks/vars/extra.yml")
        self.assertEqual(self.of("include_vars")["file"], "playbooks/vars/more.yml")
        self.assertNotIn("role", self.of("play_vars"))

    def test_the_sets_of_a_step(self):
        """10.8: the ids of the sets that a step sees, from the play to the step."""
        play = {s["source"]: s["id"] for s in self.sets if s["source"] != "role_param"}
        inner = self.result.step("Inner")
        self.assertEqual(inner["sets"][:2], [play["play_vars"], play["vars_file"]])
        for source in ("include_vars", "block_vars", "task_vars"):
            self.assertIn(play[source], inner["sets"], source)
        # The block and the task variables come in this order, the task last.
        self.assertEqual(inner["sets"][-1], play["task_vars"])
        self.assertLess(inner["sets"].index(play["block_vars"]), inner["sets"].index(play["task_vars"]))
        # A step before the include_vars step does not see it.
        self.assertNotIn(play["include_vars"], self.result.step("Load")["sets"])
        # The sets of the play are the first sets of each step.
        self.assertEqual(self.result.play()["sets"][:2], inner["sets"][:2])

    def test_each_step_of_the_play_sees_the_variables_of_a_public_role(self):
        """10.11: with private role variables off, ansible-core gives each step of the play the defaults and the
        variables of a public role ("exported vars"), also before the role runs. The acceptance lab found a step of
        the play that printed a role variable while the plan gave `undefined`."""
        role_vars = self.of("role_vars")["id"]
        role_default = self.of("role_default")["id"]
        self.assertIn(role_vars, self.result.play()["sets"])
        for name in ("Load", "Inner"):
            sets = self.result.step(name)["sets"]
            self.assertIn(role_vars, sets, name)
            self.assertIn(role_default, sets, name)
        # The variables come after the variable files, as in 10.11.
        play_sets = self.result.play()["sets"]
        self.assertLess(play_sets.index(self.of("vars_file")["id"]), play_sets.index(role_vars))

    def test_the_role_parameters(self):
        """10.10: the parameters of a role in roles are role_param; the vars of import_role too."""
        params = [s for s in self.sets if s["source"] == "role_param"]
        names = sorted(v["name"] for s in params for v in s["variables"])
        self.assertIn("role_param", names)
        self.assertIn("role_var", names)
        self.assertIn("import_param", names)
        self.assertIn("include_param", names)


class Determinism(Base):
    """10.4 and 10.9: the same bytes two times, and keys that do not depend on the folder of the run."""

    def test_the_same_bytes_two_times(self):
        """10.3: the outline depends only on the published copies and on ansible-core."""
        first = self.sandbox.run(harness.FIXTURES + "/full", name="first")
        second = self.sandbox.run(harness.FIXTURES + "/full", name="a_longer_folder_name_for_the_second_run")
        third = self.sandbox.run(harness.FIXTURES + "/full", name="third")
        for result in (first, second, third):
            self.assertEqual(result.code, 0, result.stderr)
        self.assertEqual(first.raw, second.raw)
        self.assertEqual(first.raw, third.raw)

    def test_the_keys_are_unique(self):
        """10.9: two steps of one outline never have the same key; a role named two times gives two keys."""
        result = self.sandbox.run(harness.FIXTURES + "/full")
        self.assertEqual(result.code, 0, result.stderr)
        keys = [s["key"] for s in result.steps()]
        self.assertEqual(len(keys), len(set(keys)))
        mains = [s for s in result.steps() if s["name"] == "The main task of the role"]
        self.assertEqual(len(mains), 2)
        self.assertNotEqual(mains[0]["key"], mains[1]["key"])
        shared = [s for s in result.steps() if s["name"] == "A shared task"]
        self.assertGreaterEqual(len(shared), 4)  # two imports in each of the two uses of the role

    def test_the_full_fixture(self):
        """10.8: the fixture with each construction gives a partial outline with the expected steps."""
        result = self.sandbox.run(harness.FIXTURES + "/full")
        self.assertEqual(result.code, 0, result.stderr)
        names = [s["name"] for s in result.play()["steps"]]
        for name in ("Print the name", "Write the configuration file", "Inside the block", "In the rescue part", "A task of an include"):
            self.assertIn(name, names)
        template = result.step("Write the configuration file")
        self.assertEqual(self.use(template, "relay_port")["fields"], ["template"])
        self.assertEqual(self.use(template, "relay_config", ["limits", "max_clients"])["fields"], ["template"])
        self.assertTrue(self.use(template, "ansible_env", ["HOME"])["guarded"])


class Limits(Base):
    """10.4 and 10.24: each limit, and the exit codes of the table of the helper."""

    TASKS = "".join("    - {name: T%d, ansible.builtin.debug: {msg: x}}\n" % n for n in range(4))

    def test_max_steps(self):
        """10.24: more steps than max_steps ends with the code 6; the limit itself passes."""
        tree = playbook_tree(play(self.TASKS))
        result = self.sandbox.run(tree, limits={"max_steps": 3})
        self.assertEqual(result.code, 6, result.stderr)
        self.assertEqual(result.entries, [])  # no output at all
        self.assertIn("runner.plan.max_steps", result.stderr)
        self.assertEqual(self.sandbox.run(tree, limits={"max_steps": 4}).code, 0)

    def test_max_files(self):
        """10.24: more files than max_files ends with the code 5."""
        tree = {
            "playbooks/site.yml": "---\n- hosts: g\n  gather_facts: false\n  roles: [r1]\n",
            "roles/r1/tasks/main.yml": "- {ansible.builtin.debug: {msg: x}}\n",
            "roles/r1/defaults/main.yml": "v: 1\n",
        }
        result = self.sandbox.run(tree, limits={"max_files": 3})
        self.assertEqual(result.code, 5, result.stderr)
        self.assertIn("runner.plan.max_files", result.stderr)
        self.assertEqual(self.sandbox.run(tree, limits={"max_files": 4}).code, 0)  # the hosts file counts too

    def test_max_bytes(self):
        """10.24: an outline above max_bytes ends with the code 4, and no file is above the limit."""
        tree = playbook_tree(play(self.TASKS))
        result = self.sandbox.run(tree, limits={"max_bytes": 1200})
        self.assertEqual(result.code, 4, result.stderr)
        self.assertEqual(result.entries, [])
        self.assertEqual(self.sandbox.run(tree, limits={"max_bytes": 1048576}).code, 0)

    def test_max_memory(self):
        """10.5 step 1 and 10.24: RLIMIT_AS ends the helper with the code 3 (MemoryError)."""
        tree = playbook_tree(play(self.TASKS))
        result = self.sandbox.run(tree, limits={"max_memory": 33554432})
        self.assertEqual(result.code, 3, result.stderr)

    def test_the_limits_are_set_before_ansible(self):
        """10.5 step 1: RLIMIT_AS and RLIMIT_FSIZE, soft and hard, before the import of Ansible."""
        text = harness.helper_text()
        self.assertLess(text.index("_set_limits(limits)"), text.index("api = AnsibleApi()"))
        self.assertLess(text.index("sys.addaudithook(_audit)"), text.index("api = AnsibleApi()"))
        script = (
            "import importlib.util, resource, sys\n"
            "spec = importlib.util.spec_from_file_location('pupitre_plan', sys.argv[1])\n"
            "m = importlib.util.module_from_spec(spec); spec.loader.exec_module(m)\n"
            "m._set_limits({'max_memory': 2**31, 'max_bytes': 12345})\n"
            "print(resource.getrlimit(resource.RLIMIT_AS), resource.getrlimit(resource.RLIMIT_FSIZE))\n"
        )
        done = subprocess.run([sys.executable, "-I", "-c", script, harness.HELPER], capture_output=True, text=True)
        self.assertEqual(done.stdout.strip(), "(2147483648, 2147483648) (12345, 12345)", done.stderr)

    def test_an_unsupported_version(self):
        """10.5 and 10.16: another version of ansible-core ends with the code 7."""
        text = harness.helper_text()
        self.assertIn("SUPPORTED_ANSIBLE = (", text)
        changed = text.replace('SUPPORTED_ANSIBLE = ("2.19", "2.20", "2.21")', 'SUPPORTED_ANSIBLE = ("1.0",)')
        self.assertNotEqual(changed, text)
        path = os.path.join(self.sandbox.parent, "pupitre_plan_old.py")
        with open(path, "w", encoding="utf-8") as handle:
            handle.write(changed)
        result = self.sandbox.run(playbook_tree(play(self.TASKS)), program=path)
        self.assertEqual(result.code, 7, result.stderr)
        self.assertIn("unsupported_ansible", result.stderr)

    def test_the_input_is_a_closed_schema(self):
        """10.4: an unknown member, a duplicate name or a bad id ends with the code 2."""
        run = harness.make_run(self.sandbox.parent, playbook_tree(play(self.TASKS)), name="bad")
        path = os.path.join(run, "plan", "input.json")
        with open(path, encoding="utf-8") as handle:
            good = handle.read()
        for bad in (
            good.replace('"format": 1', '"format": 1, "extra": 1'),
            good.replace('"playbook": "copy/playbooks/site.yml"', '"playbook": "copy/../x"'),
            good.replace('"playbook": "copy/playbooks/site.yml"', '"playbook": "/etc/hostname"'),
            good.replace('"inventory": "copy/', '"inventory": "other/'),
            good.replace('"hosts": []', '"hosts": [1]'),
            good.replace('"values": {}', '"values": {"a": 1.5}'),
            good.replace('"values": {}', '"values": null'),
            good.replace('"format": 1', '"format": 1, "format": 1'),
            good.replace('"max_steps"', '"max_other"'),
        ):
            with open(path, "w", encoding="utf-8") as handle:
                handle.write(bad)
            result = harness.run_program(run)
            self.assertEqual(result.code, 2, bad)
            os.system("rm -rf " + os.path.join(run, "plan", "out"))


class AuditHook(Base):
    """10.5 step 2: the audit hook refuses a socket, a name resolution, a new process, ctypes and a write outside the plan folder."""

    SCRIPT = """
import ctypes, importlib.util, os, socket, subprocess, sys
spec = importlib.util.spec_from_file_location('pupitre_plan', sys.argv[1])
m = importlib.util.module_from_spec(spec); spec.loader.exec_module(m)
plan = sys.argv[2]
m.State.plan_dir = os.path.realpath(plan)
m.State.armed = True
sys.addaudithook(m._audit)

def refused(name, action):
    try:
        action()
    except RuntimeError as error:
        assert 'audit hook' in str(error), error
        print('refused', name)
    else:
        print('PASSED', name)

refused('connect', lambda: socket.socket().connect(('127.0.0.1', 9)))
refused('resolve', lambda: socket.getaddrinfo('no-such-host.invalid', 80))
socket.getaddrinfo('127.0.0.1', 80)
print('literal address ok')
refused('process', lambda: subprocess.run(['true']))
refused('system', lambda: os.system('true'))
refused('fork', lambda: os.fork())
refused('ctypes', lambda: ctypes.CDLL(None))
refused('write', lambda: open('/tmp/pupitre-outside-write', 'w'))
refused('mkdir', lambda: os.mkdir('/tmp/pupitre-outside-dir'))
refused('rename', lambda: os.rename(os.path.join(plan, 'inside'), '/tmp/pupitre-outside-name'))
with open(os.path.join(plan, 'inside'), 'w') as handle:
    handle.write('x')
print('write inside ok')
print('violations', len(m.State.violations))
"""

    def test_the_refusals(self):
        plan = os.path.join(self.sandbox.parent, "plan")
        os.makedirs(plan)
        done = subprocess.run(
            [sys.executable, "-I", "-c", self.SCRIPT, harness.HELPER, plan], capture_output=True, text=True
        )
        self.assertEqual(done.returncode, 0, done.stderr)
        lines = done.stdout.split("\n")
        for name in ("connect", "resolve", "process", "system", "fork", "ctypes", "write", "mkdir", "rename"):
            self.assertIn("refused " + name, lines)
        self.assertNotIn("PASSED", done.stdout)
        self.assertIn("literal address ok", lines)
        self.assertIn("write inside ok", lines)
        self.assertFalse(os.path.exists("/tmp/pupitre-outside-write"))

    def test_a_refusal_that_the_code_swallows_still_fails_the_plan(self):
        """10.5: the helper ends with the code 2 when the hook refused an action, also if the error was caught."""
        text = harness.helper_text()
        self.assertIn("if State.violations:", text)
        self.assertIn("EXIT_HELPER_ERROR", text)


class PlayMembers(Base):
    """10.8: the members `controller` and `check_mode_off` of a play (9.7, 4.5)."""

    def test_a_controller_play(self):
        """9.7: a play with connection local on the play is a controller play."""
        text = "---\n- hosts: g\n  connection: local\n  gather_facts: false\n  tasks: []\n"
        text += "- hosts: g\n  gather_facts: false\n  tasks:\n    - {name: T, ansible.builtin.debug: {msg: x}, connection: local}\n"
        plays = self.run_text(text).one()["plays"]
        self.assertEqual([p["controller"] for p in plays], [True, False])

    def test_check_mode_off(self):
        """4.5: true when a step has check_mode false, or is a template. The setting can be on a block, or on the play."""
        cases = {
            "none": ("    - {name: T, ansible.builtin.debug: {msg: x}}\n", "", False),
            "task": ("    - {name: T, ansible.builtin.debug: {msg: x}, check_mode: false}\n", "", True),
            "on": ("    - {name: T, ansible.builtin.debug: {msg: x}, check_mode: true}\n", "", False),
            "block": ("    - block:\n        - {name: T, ansible.builtin.debug: {msg: x}}\n      check_mode: false\n", "", True),
            "play": ("    - {name: T, ansible.builtin.debug: {msg: x}}\n", "check_mode: false", True),
            "template": ("    - {name: T, ansible.builtin.template: {src: a.j2, dest: /tmp/x}}\n", "", True),
            "handler": (
                "    - {name: T, ansible.builtin.debug: {msg: x}}\n  handlers:\n    - {name: H, ansible.builtin.debug: {msg: y}, check_mode: false}\n",
                "",
                True,
            ),
        }
        for name, (tasks, extra, expected) in cases.items():
            result = self.run_play(tasks, extra, **{"playbooks__templates__a.j2": "x"})
            self.assertEqual(result.play()["check_mode_off"], expected, name)

    def test_a_play_that_does_not_load_fails_closed(self):
        """4.5: the plan cannot tell what a play with a load error does, so check_mode_off is true."""
        text = "---\n- hosts: g\n  tasks:\n    - name: Bad\n      no_such_module_here: {}\n"
        play = self.run_text(text).play()
        self.assertEqual(play["steps"], [])
        self.assertTrue(play["check_mode_off"])


class HostsPatterns(Base):
    """10.10: the reason hosts_pattern for a `hosts:` pattern that the helper cannot read."""

    def unknown_of(self, hosts, values=None, extra_tree=None):
        text = "---\n- name: P\n  hosts: %s\n  gather_facts: false\n  tasks: []\n" % json.dumps(hosts)
        tree = playbook_tree(text)
        tree.update(extra_tree or {})
        result = self.sandbox.run(tree, values=values or {})
        self.assertEqual(result.code, 0, result.stderr)
        self.assertEqual(result.play()["hosts"], hosts)
        return result.play()["unknown"]

    def test_the_pattern_forms_of_ansible_are_readable(self):
        """10.10: names, all, wildcards, unions, intersections, exclusions, subscripts and regular expressions."""
        for pattern in (
            "web",
            "all",
            "*",
            "web*",
            "web:db-01",
            "web,db-01",
            "web:&relay_hosts",
            "web:!db-01",
            "web[0:1]",
            "web[0]",
            "~web-0[12]",
            "no_such_group",
        ):
            self.assertEqual(self.unknown_of(pattern), [], pattern)

    def test_a_pattern_that_ansible_cannot_read(self):
        """10.10: a regular expression that does not compile, and a pattern with an empty term."""
        for pattern in ("~(a", "web:&"):
            self.assertEqual(self.unknown_of(pattern), [{"reason": "hosts_pattern"}], pattern)

    def test_a_list_of_patterns_is_one_text(self):
        """10.8: the hosts of a play is the pattern as text; a list gives the items joined with a comma."""
        text = "---\n- hosts: [web, db-01]\n  gather_facts: false\n  tasks: []\n"
        play = self.run_text(text).play()
        self.assertEqual((play["hosts"], play["unknown"]), ("web,db-01", []))

    def test_a_template_with_a_bare_name(self):
        """10.10: a bare {{ name }} is readable, with the typed value or with no value."""
        self.assertEqual(self.unknown_of("{{ target_group }}"), [])
        self.assertEqual(self.unknown_of("{{ target_group }}", {"target_group": "web"}), [])
        self.assertEqual(self.unknown_of("{{target_group}}:!db-01", {"target_group": "web"}), [])
        self.assertEqual(self.unknown_of("{{ n }}", {"n": 3}), [])

    def test_the_typed_value_gives_the_pattern(self):
        """10.10: the typed value of the name replaces {{ name }} before the pattern is read."""
        self.assertEqual(self.unknown_of("{{ target_group }}", {"target_group": "~(a"}), [{"reason": "hosts_pattern"}])
        self.assertEqual(self.unknown_of("{{ target_group }}", {"target_group": ["a", "b"]}), [{"reason": "hosts_pattern"}])

    def test_another_template_form_is_unreadable(self):
        """10.10: a template that is not a bare name gives hosts_pattern."""
        for pattern in ("{{ a.b }}", "{{ a | upper }}", "{% if x %}web{% endif %}", "web{{ lookup('pipe', 'id') }}"):
            self.assertEqual(self.unknown_of(pattern, {"a": "web"}), [{"reason": "hosts_pattern"}], pattern)

    def test_an_unreadable_pattern_makes_the_outline_partial(self):
        text = "---\n- hosts: '{{ a.b }}'\n  gather_facts: false\n  tasks: []\n"
        self.assertEqual(self.run_text(text).one()["status"], "partial")


class Vault(Base):
    """10.5 step 6, 10.7: the helper never decrypts a vault value or a vault file. The reason is encrypted."""

    VAULT = "$ANSIBLE_VAULT;1.1;AES256\n3633383530\n"

    def test_a_vars_file_that_is_a_vault_file(self):
        text = "---\n- hosts: g\n  gather_facts: false\n  vars_files: [vars/s.yml]\n  tasks:\n    - {name: T, ansible.builtin.debug: {msg: x}}\n"
        result = self.run_text(text, **{"playbooks__vars__s.yml": self.VAULT})
        self.assertEqual(result.play()["unknown"], [{"file": "playbooks/vars/s.yml", "reason": "encrypted"}])
        self.assertEqual([s["name"] for s in result.steps()], ["T"])
        self.assertEqual(result.one()["sets"], [])
        # The helper read the first bytes of the file, so the member files holds it.
        self.assertIn("playbooks/vars/s.yml", result.one()["files"])
        self.assertEqual(result.one()["status"], "partial")

    def test_an_include_vars_step_with_a_vault_file(self):
        text = "---\n- hosts: g\n  gather_facts: false\n  tasks:\n    - name: L\n      ansible.builtin.include_vars: vars/s.yml\n"
        result = self.run_text(text, **{"playbooks__vars__s.yml": self.VAULT})
        self.assertEqual(result.step("L")["unknown"], [{"file": "playbooks/vars/s.yml", "reason": "encrypted"}])

    def test_an_include_tasks_step_with_a_vault_file(self):
        text = "---\n- hosts: g\n  gather_facts: false\n  tasks:\n    - name: I\n      ansible.builtin.include_tasks: t.yml\n"
        result = self.run_text(text, **{"playbooks__t.yml": self.VAULT})
        self.assertEqual(result.step("I")["unknown"], [{"file": "playbooks/t.yml", "reason": "encrypted"}])

    def test_the_variable_files_of_a_role(self):
        for folder in ("defaults", "vars"):
            text = "---\n- hosts: g\n  gather_facts: false\n  roles: [r1]\n"
            result = self.run_text(
                text, **{"roles__r1__%s__main.yml" % folder: self.VAULT, "roles__r1__tasks__main.yml": "- {ansible.builtin.debug: {msg: x}}\n"}
            )
            unknown = result.play()["unknown"]
            self.assertEqual([u["reason"] for u in unknown], ["encrypted"], folder)
            self.assertEqual(unknown[0]["file"], "roles/r1/%s/main.yml" % folder)

    def test_a_template_file_that_is_a_vault_file(self):
        tasks = "    - name: T\n      ansible.builtin.template:\n        src: t.j2\n        dest: /tmp/x\n"
        result = self.run_play(tasks, **{"playbooks__templates__t.j2": self.VAULT})
        self.assertEqual(result.step("T")["unknown"], [{"file": "playbooks/templates/t.j2", "reason": "encrypted"}])

    def test_a_vault_value_is_never_decrypted(self):
        """10.8: the value of kind encrypted has no text."""
        text = "---\n- hosts: g\n  gather_facts: false\n  vars:\n    secret: !vault |\n      $ANSIBLE_VAULT;1.1;AES256\n      3633383530\n  tasks: []\n"
        result = self.run_text(text)
        self.assertEqual(result.one()["sets"][0]["variables"][0]["value"], {"kind": "encrypted"})
        self.assertNotIn(b"3633383530", result.raw)

    def test_a_file_is_a_vault_file_only_when_it_starts_with_the_prefix_and_holds_only_ascii(self):
        """2.6: ansible-core tests the prefix with no semicolon and needs the whole file in ASCII."""
        text = "---\n- hosts: g\n  gather_facts: false\n  vars_files: [vars/s.yml]\n  tasks: []\n"
        # ASCII, header with no semicolon: a vault file.
        result = self.run_text(text, **{"playbooks__vars__s.yml": "$ANSIBLE_VAULT_NOTE: 1\nsecret: 2\n"})
        self.assertEqual(result.play()["unknown"], [{"file": "playbooks/vars/s.yml", "reason": "encrypted"}])
        # A byte above 0x7F: plain YAML for ansible-core, so the helper reads the variables.
        result = self.run_text(text, **{"playbooks__vars__s.yml": "$ANSIBLE_VAULT_NOTE: 1\nsecret: 2\n# caf\u00e9\n"})
        self.assertEqual(result.play()["unknown"], [])
        names = [v["name"] for entry in result.one()["sets"] for v in entry["variables"]]
        self.assertIn("secret", names)

    def test_a_playbook_that_is_a_vault_file_ends_with_the_code_2(self):
        result = self.sandbox.run(playbook_tree(self.VAULT))
        self.assertEqual(result.code, 2, result.stderr)
        self.assertEqual(result.entries, [])


class StepKeys(Base):
    """10.9: the step key of a task whose file is anywhere in the volume."""

    def test_a_task_file_outside_the_folder_of_the_playbook_has_a_key(self):
        """The path form of the key is relative to the root of the volume (10.8), so a file of any folder has a key."""
        text = "---\n- hosts: g\n  gather_facts: false\n  tasks:\n    - name: I\n      ansible.builtin.import_tasks: ../common/x.yml\n"
        result = self.run_text(text, **{"common__x.yml": "- {name: Common, ansible.builtin.debug: {msg: x}}\n"})
        self.assertEqual([s["name"] for s in result.steps()], ["I", "Common"])
        self.assertEqual(result.step("Common")["file"], "common/x.yml")
        self.assertEqual(result.one()["status"], "complete")

    def test_the_key_does_not_depend_on_the_folder_of_the_run(self):
        first = self.run_play("    - {name: T, ansible.builtin.debug: {msg: x}}\n")
        second = self.sandbox.run(
            playbook_tree(play("    - {name: T, ansible.builtin.debug: {msg: x}}\n")), name="a_much_longer_folder_name"
        )
        self.assertEqual(first.step("T")["key"], second.step("T")["key"])

    @staticmethod
    def key_of(text):
        import hashlib

        return hashlib.sha256(text.encode("utf-8")).hexdigest()

    def test_the_key_is_the_hash_of_the_text_of_the_specification(self):
        """10.9: the helper gives the SHA-256 of the text that `step_key.rs` documents. The first vector is also in the Rust test."""
        text = "---\n- hosts: g\n  gather_facts: false\n  tasks:\n    - name: T\n      ansible.builtin.debug: {msg: x}\n"
        step = self.run_text(text).step("T")
        self.assertEqual(step["line"], 5)
        self.assertEqual(
            step["key"], self.key_of("pupitre-step-key 1\nplay 1\nrole \ntask playbooks/site.yml:5\n")
        )
        self.assertEqual(step["key"], "1c961014e0447f111599f753ea5742d65c277789bce7e4068a95814eed9284a6")

    def test_the_key_of_a_role_and_of_an_include(self):
        """10.9: the role chain has the index in the list roles, then the names; each include above the task is a line via."""
        tree = {
            "playbooks/site.yml": "---\n- hosts: g\n  gather_facts: false\n  roles: [r1]\n  tasks:\n    - name: Inc\n      ansible.builtin.include_tasks: more.yml\n",
            "roles/r1/tasks/main.yml": "- {name: R, ansible.builtin.debug: {msg: x}}\n",
            "playbooks/more.yml": "- {name: M, ansible.builtin.debug: {msg: x}}\n",
        }
        result = self.sandbox.run(tree)
        self.assertEqual(result.code, 0, result.stderr)
        self.assertEqual(
            result.step("R")["key"],
            self.key_of("pupitre-step-key 1\nplay 1\nrole 0:r1\ntask roles/r1/tasks/main.yml:1\n"),
        )
        self.assertEqual(
            result.step("M")["key"],
            self.key_of("pupitre-step-key 1\nplay 1\nrole \ntask playbooks/more.yml:1\nvia playbooks/site.yml:6\n"),
        )
        # A role that an include_role loads has no index.
        tree["playbooks/site.yml"] = "---\n- hosts: g\n  gather_facts: false\n  tasks:\n    - name: IR\n      ansible.builtin.include_role: {name: r1}\n"
        result = self.sandbox.run(tree)
        self.assertEqual(
            result.step("R")["key"],
            self.key_of("pupitre-step-key 1\nplay 1\nrole -:r1\ntask roles/r1/tasks/main.yml:1\nvia playbooks/site.yml:5\n"),
        )

    def test_the_key_holds_the_number_of_the_play(self):
        text = "---\n- hosts: g\n  gather_facts: false\n  tasks:\n    - {name: T, ansible.builtin.debug: {msg: x}}\n"
        text += "- hosts: g\n  gather_facts: false\n  tasks:\n    - {name: T, ansible.builtin.debug: {msg: x}}\n"
        result = self.run_text(text)
        # The two tasks are on other lines, so they differ by their line, and the play number is in the text too.
        self.assertNotEqual(result.step("T", 1)["key"], result.step("T", 2)["key"])


def canonical(value):
    """The canonical form of 2.4, written again in the test (a second writer)."""
    out = []

    def string(text):
        out.append(json.dumps(text, ensure_ascii=False))

    def walk(item, depth):
        if item is True:
            out.append("true")
        elif item is False:
            out.append("false")
        elif isinstance(item, int):
            out.append(str(item))
        elif isinstance(item, str):
            string(item)
        elif isinstance(item, dict):
            if not item:
                out.append("{}")
                return
            out.append("{\n")
            names = sorted(item, key=lambda n: n.encode("utf-8"))
            for number, name in enumerate(names):
                out.append("  " * (depth + 1))
                string(name)
                out.append(": ")
                walk(item[name], depth + 1)
                out.append(",\n" if number + 1 < len(names) else "\n")
            out.append("  " * depth + "}")
        else:
            if not item:
                out.append("[]")
                return
            out.append("[\n")
            for number, member in enumerate(item):
                out.append("  " * (depth + 1))
                walk(member, depth + 1)
                out.append(",\n" if number + 1 < len(item) else "\n")
            out.append("  " * depth + "]")

    walk(value, 0)
    return ("".join(out) + "\n").encode("utf-8")


if __name__ == "__main__":
    sys.exit(harness.main(sys.argv, "helper"))
