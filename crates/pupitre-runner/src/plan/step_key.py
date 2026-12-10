# SPDX-License-Identifier: MIT OR Apache-2.0
# The step key of 10.9: one function that the callback plugin and the helper of the plan share.
# The build of the runner (build.rs) puts this file in place of the marker line of each of the two
# programs, so the two copies have the same bytes.
#
# The key is the SHA-256 of a text that holds, in this order: the number of the play, the role
# chain of the task, the file and the line of the task, and the place of each import and each
# include above the task, the nearest first. A file has the path form of the outline (10.8): the
# path relative to the root of the volume, with "/". The root is the folder of the copy of the
# volume. The helper gives it with pupitre_set_root(). The plugin does not call it: the root is then
# the folder of the file that ANSIBLE_CONFIG names (4.12 puts the effective ansible.cfg at the root of
# the copy). So the key does not depend on the folder of the run. The plugin and the helper call
# pupitre_note_play() for each play, in the order of the playbook, with the number from 1 (10.9).
# Until then the key of a task is None.

import hashlib

_PUPITRE_PLAYS = {}
_PUPITRE_ROOT = []
_PUPITRE_INCLUDES = ("TaskInclude", "HandlerTaskInclude", "IncludeRole")
_PUPITRE_DEPTH = 256


def pupitre_set_root(path):
    """Name the root of the volume: the folder that the paths of the key are relative to."""
    import os

    _PUPITRE_ROOT[:] = [os.path.normpath(os.path.abspath(str(path)))]


def pupitre_note_play(play, number):
    """Record the number of a play (from 1). A copy of the play has the same uuid, so it gets the number too."""
    _PUPITRE_PLAYS[str(play._uuid)] = int(number)


def pupitre_relative_path(path, play=None):
    """Give the path form of the outline (10.8) for an absolute path, or None for a path outside the volume.

    The form is relative to the root of the volume, and "/" separates the segments.
    """
    import os

    if not _PUPITRE_ROOT:
        config = os.environ.get("ANSIBLE_CONFIG")
        if not config:
            return None
        pupitre_set_root(os.path.dirname(config))
    root = _PUPITRE_ROOT[0]
    path = os.path.normpath(os.path.abspath(str(path)))
    if not path.startswith(root + os.sep):
        return None
    return path[len(root) + 1 :].replace(os.sep, "/")


def _pupitre_place(item, play):
    """Give "<path form>:<line>" for a playbook object, or None."""
    location = item.get_path()
    if not location or ":" not in location:
        return None
    path, _, line = location.rpartition(":")
    form = pupitre_relative_path(path, play)
    if form is None:
        return None
    return form + ":" + line


def _pupitre_roles(task, play):
    """Give the role chain of a task: the index of the first role in the play, then the role names."""
    role = getattr(task, "_role", None)
    names = []
    seen = 0
    while role is not None and seen < _PUPITRE_DEPTH:
        names.append(str(role.get_name()))
        parents = getattr(role, "_parents", None) or []
        if not parents:
            break
        role = parents[0]
        seen += 1
    if not names:
        return ""
    index = "-"
    # A role of the list "roles" of the play has an index. A role that an import or an include loads
    # has none: the place of its include is in the key.
    if role is not None and not getattr(role, "from_include", False):
        for number, candidate in enumerate(getattr(play, "roles", None) or []):
            if str(candidate._uuid) == str(role._uuid):
                index = str(number)
                break
    return index + ":" + "/".join(reversed(names))


def pupitre_step_key(task):
    """Give the key of the step of a task (10.9): 64 lower-case hexadecimal characters, or None.

    The result is None when the play has no number (see pupitre_note_play), or when a place is not in
    the volume. A task that Ansible creates by itself (an implicit meta task) has no place, so it has
    no key.
    """
    try:
        play = task.get_play()
        number = _PUPITRE_PLAYS.get(str(play._uuid))
        if number is None:
            return None
        own = _pupitre_place(task, play)
        if own is None:
            return None
        lines = ["pupitre-step-key 1", "play " + str(number), "role " + _pupitre_roles(task, play), "task " + own]
        parent = getattr(task, "_parent", None)
        depth = 0
        while parent is not None and depth < _PUPITRE_DEPTH:
            if type(parent).__name__ in _PUPITRE_INCLUDES:
                place = _pupitre_place(parent, play)
                if place is None:
                    return None
                lines.append("via " + place)
            parent = getattr(parent, "_parent", None)
            depth += 1
        return hashlib.sha256(("\n".join(lines) + "\n").encode("utf-8")).hexdigest()
    except MemoryError:
        raise
    except Exception:
        return None
