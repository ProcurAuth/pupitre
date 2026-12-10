# SPDX-License-Identifier: MIT OR Apache-2.0
"""Callback plugin pupitre_events (4.25 of the Pupitre specification).

The plugin writes one JSON object on each line of the file that PUPITRE_EVENTS_FILE names.
Each line starts with the member "kind", then the other members follow in the order of their names.
So the runner node reads the kind of each line at the start of the line (4.25). It flushes each line. It never cuts a text: a text above 16,384 bytes is absent and the
line has "omitted" equal to true. A task with no_log gives no diff and no message.
It works with ansible-core 2.19 and later, the versions that the runner node accepts (7.8).

The events task_start and host_result have the member "step": the step key of 10.9, from the
function that the helper of the plan holds too. At the start of each play, the plugin notes the
number of the play, from 1 in each playbook. A task with no key (an implicit task of Ansible) has
no member "step".

The event task_start of one task has the member "argument_check" equal to true: the task that
ansible-core adds before the tasks of a role with an argument specification (4.25). No file of the
code holds that task. The runner node permits its module with no entry in playbooks.modules.
"""

from __future__ import annotations

import json
import os

from ansible import context
from ansible.plugins.callback import CallbackBase

DOCUMENTATION = """
    name: pupitre_events
    type: notification
    short_description: Write the events of a run for Pupitre
    description:
      - Write one JSON object on each line of the file named by PUPITRE_EVENTS_FILE.
    requirements:
      - Enable it with callbacks_enabled in ansible.cfg.
"""

EVENT_VERSION = 1
MAX_TEXT_BYTES = 16384

# The task that ansible-core adds before the tasks of a role with an argument specification
# (Role._create_validation_task of ansible-core 2.19 to 2.21).
ARGUMENT_CHECK_ACTION = "ansible.builtin.validate_argument_spec"
ARGUMENT_CHECK_ARGS = frozenset(("argument_spec", "provided_arguments", "validate_args_context"))

# The step key of 10.9 goes here at build time (src/plan/step_key.py, build.rs).


def _clean(text):
    """Return text that is valid UTF-8, with no lone surrogate."""
    return str(text).encode("utf-8", "replace").decode("utf-8")


def _action_of(task):
    """Return the full name of the module of a task, as Ansible resolves it (4.25)."""
    return getattr(task, "resolved_action", None) or task.action or ""


def _argument_check(task):
    """Return True only for the task that ansible-core adds before the tasks of a role (4.25).

    ansible-core makes that task when the argument specification of the role has its entry point. Each
    condition below is necessary. A task of a file of the code has an origin, so it is never the check,
    also with the same module, arguments and name. On a doubt, the answer is False.
    """
    try:
        if not hasattr(task, "_origin") or task._origin is not None:
            return False
        if task.action != ARGUMENT_CHECK_ACTION or _action_of(task) != ARGUMENT_CHECK_ACTION:
            return False
        role = getattr(task, "_role", None)
        if role is None:
            return False
        args = task.args
        if not isinstance(args, dict) or set(args) != ARGUMENT_CHECK_ARGS:
            return False
        files = getattr(role, "_from_files", None)
        if not isinstance(files, dict):
            return False
        entry = files.get("tasks", "main")
        expected = {"type": "role", "name": role._role_name, "argument_spec_name": entry, "path": role._role_path}
        context = args["validate_args_context"]
        if not isinstance(context, dict) or dict(context) != expected:
            return False
        name = task.name
        base = "Validating arguments against arg spec '%s'" % entry
        return isinstance(name, str) and (name == base or name.startswith(base + " - "))
    except MemoryError:
        raise
    except Exception:  # pylint: disable=broad-except
        return False


def _message_text(message):
    """Return a message that is a text. A list or a dictionary becomes JSON text, as a diff does.

    The text of str() has the Python escapes. The JSON form has the escapes that the scrubber of
    Pupitre knows, with a keep of each character (4.26).
    """
    if message is None or isinstance(message, str):
        return message
    try:
        return json.dumps(message, default=str, sort_keys=True, ensure_ascii=False)
    except (TypeError, ValueError):
        return str(message)


class CallbackModule(CallbackBase):
    """Write the events of 4.25."""

    CALLBACK_VERSION = 2.0
    CALLBACK_TYPE = "notification"
    CALLBACK_NAME = "pupitre_events"
    CALLBACK_NEEDS_ENABLED = True

    def __init__(self, display=None, options=None):
        super().__init__(display=display, options=options)
        self._handle = None
        self._failed_once = False
        # The number of the last play of the playbook (10.9).
        self._play_number = 0
        path = os.environ.get("PUPITRE_EVENTS_FILE")
        if not path:
            self.disabled = True
            return
        # O_APPEND: the plugin only adds lines to the file that the runner node made.
        self._handle = open(path, "a", encoding="utf-8", newline="\n")

    def _write(self, event):
        if self._handle is None:
            return
        event["v"] = EVENT_VERSION
        try:
            # 4.25: the member `kind` comes first, then the other members in the order of their names. The runner
            # node reads the kind at the start of a line that it refuses, so the place of `kind` is fixed.
            kind = event.pop("kind")
            rest = json.dumps(event, ensure_ascii=False, separators=(",", ":"), sort_keys=True)
            line = '{"kind":%s,%s' % (json.dumps(kind), rest[1:])
            self._handle.write(line + "\n")
            self._handle.flush()
        except (OSError, ValueError) as error:
            if not self._failed_once:
                self._failed_once = True
                self._display.warning("pupitre_events: cannot write an event: %s" % error)

    def _texts(self, event, diff, message):
        """Add diff and message to the event, or set omitted."""
        omitted = False
        for name, text in (("diff", diff), ("message", message)):
            if text is None or text == "":
                continue
            text = _clean(text)
            if len(text.encode("utf-8")) > MAX_TEXT_BYTES:
                omitted = True
            else:
                event[name] = text
        if omitted:
            event["omitted"] = True

    def _diff_text(self, result):
        diff = result._result.get("diff")
        if not diff:
            return None
        try:
            text = self._get_diff(diff)
        except Exception:  # pylint: disable=broad-except
            # ensure_ascii=False: a non-ASCII secret keeps its bytes, so the scrubber finds it (4.26).
            text = json.dumps(diff, default=str, sort_keys=True, ensure_ascii=False)
        return text or None

    def _no_log(self, result):
        return bool(result._result.get("_ansible_no_log")) or bool(getattr(result._task, "no_log", False))

    def _step(self, event, task):
        """Add the step key of 10.9 to the event, when the task has one."""
        key = pupitre_step_key(task)
        if key is not None:
            event["step"] = key

    def _host_result(self, result, status, with_message):
        event = {"kind": "host_result", "host": _clean(result._host.get_name()), "task": _clean(result._task.get_name()), "status": status}
        self._step(event, result._task)
        if not self._no_log(result):
            message = None
            if with_message:
                message = result._result.get("msg")
                if message is None and result._result.get("exception"):
                    message = "the task raised an exception"
                message = _message_text(message)
            self._texts(event, self._diff_text(result), message)
        self._write(event)

    def v2_playbook_on_start(self, playbook):
        self._play_number = 0
        name = os.path.basename(getattr(playbook, "_file_name", "") or "")
        check = bool(context.CLIARGS.get("check", False))
        self._write({"kind": "playbook_start", "playbook": _clean(name), "check": check})

    def v2_playbook_on_play_start(self, play):
        # 10.9: the number of the play, from 1 in each playbook, for the step key of its tasks.
        self._play_number += 1
        pupitre_note_play(play, self._play_number)
        self._write({"kind": "play_start", "play": _clean(play.get_name().strip())})

    def _task_start(self, task):
        # The full name of the module as Ansible resolves it, for example ansible.builtin.copy for
        # copy and ansible.legacy.copy. The runner node compares it with playbooks.modules (4.25).
        event = {"kind": "task_start", "task": _clean(task.get_name().strip()), "action": _clean(_action_of(task))}
        if _argument_check(task):
            event["argument_check"] = True
        self._step(event, task)
        self._write(event)

    def v2_playbook_on_task_start(self, task, is_conditional):
        self._task_start(task)

    def v2_playbook_on_handler_task_start(self, task):
        self._task_start(task)

    def v2_runner_on_ok(self, result):
        status = "changed" if result._result.get("changed", False) else "ok"
        self._host_result(result, status, False)

    def v2_runner_on_failed(self, result, ignore_errors=False):
        self._host_result(result, "failed", True)

    def v2_runner_on_skipped(self, result):
        self._host_result(result, "skipped", False)

    def v2_runner_on_unreachable(self, result):
        self._host_result(result, "unreachable", True)

    def v2_playbook_on_stats(self, stats):
        hosts = {}
        for host in sorted(stats.processed.keys()):
            summary = stats.summarize(host)
            hosts[_clean(host)] = {
                "changed": int(summary.get("changed", 0)),
                "failed": int(summary.get("failures", 0)),
                "ignored": int(summary.get("ignored", 0)),
                "ok": int(summary.get("ok", 0)),
                "rescued": int(summary.get("rescued", 0)),
                "skipped": int(summary.get("skipped", 0)),
                "unreachable": int(summary.get("unreachable", 0)),
            }
        self._write({"kind": "stats", "hosts": hosts})
