# SPDX-License-Identifier: MIT OR Apache-2.0
"""Write the catalog of the Ansible options of one ansible-core version (10.17).

Run this file inside the container of tools/options/gen.sh, with `python3 -I`. It calls
`ansible-config list` for the base options, for the connection plugin `ssh` and for the shell plugin
`sh`, keeps each option that has an `ini` entry, and prints one JSON document on the standard output.

The document has the members `ansible` (the exact version) and `options`. The list `options` has
one row for each pair of a section and a key, in the byte order of the pair. A pair that two
options name is kept one time: the base option wins over the plugin option. Each row has the
members `section`, `key`, `type`, `choices` (absent when the option has no choice list), `default`
and `meaning`. `default` and `meaning` are text. A row has one line in the output.
"""

import json
import os
import subprocess
import sys

# The plugins whose options go in the catalog, after the base options: a type and a name. The
# connection plugin `ssh` gives the section `ssh_connection` that the forced options of 4.12 use.
# The shell plugin `sh` gives `remote_tmp`, a forced option of 4.12.
PLUGINS = (("connection", "ssh"), ("shell", "sh"))

# The type that a row gets when ansible-core names none. ansible-core then reads the text as it is.
NO_TYPE = "string"


def run(*args):
    """Run ansible-config and read its JSON answer."""
    env = {"PATH": os.environ["PATH"], "HOME": "/tmp", "PYTHONWARNINGS": "ignore"}
    done = subprocess.run(
        ["ansible-config", "list", "--format", "json", *args],
        env=env,
        check=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
    )
    return json.loads(done.stdout)


def text(value):
    """The text of one default or choice value, as a file writes it."""
    if value is None:
        return ""
    if isinstance(value, bool):
        return "True" if value else "False"
    if isinstance(value, float):
        return repr(value)
    if isinstance(value, (int, str)):
        return str(value)
    if isinstance(value, dict):
        return json.dumps(value, sort_keys=True, ensure_ascii=False)
    return ", ".join(text(item) for item in value)


def default_text(option):
    """The default of an option, as text. A path list uses the separator of the file."""
    value = option.get("default")
    if isinstance(value, list) and option.get("type") == "pathspec":
        return ":".join(text(item) for item in value)
    return text(value)


def meaning_text(option):
    """The description of an option on one line."""
    description = option.get("description", "")
    if isinstance(description, list):
        description = " ".join(str(item) for item in description)
    return " ".join(str(description).split())


def choices_list(option):
    """The names of the choices, or None."""
    choices = option.get("choices")
    if choices is None:
        return None
    return [text(item) for item in choices]


def collect():
    """All options with an ini entry: the base options, then the plugins."""
    sources = [run()]
    for kind, plugin in PLUGINS:
        listing = run("-t", kind)["PLUGINS"][kind]
        sources.append(listing[plugin])
    rows = {}
    for source in sources:
        for name in sorted(source):
            option = source[name]
            for entry in option.get("ini", []):
                pair = (entry["section"], entry["key"])
                if pair in rows:
                    continue
                row = {
                    "section": pair[0],
                    "key": pair[1],
                    "type": option.get("type") or NO_TYPE,
                    "default": default_text(option),
                    "meaning": meaning_text(option),
                }
                choices = choices_list(option)
                if choices is not None:
                    row["choices"] = choices
                rows[pair] = row
    return [rows[pair] for pair in sorted(rows, key=lambda p: (p[0].encode(), p[1].encode()))]


def main():
    from ansible.release import __version__

    line = json.JSONEncoder(ensure_ascii=False, separators=(", ", ": "))
    order = ("section", "key", "type", "choices", "default", "meaning")
    out = ['{"ansible": ' + line.encode(__version__) + ', "options": [']
    rows = collect()
    for index, row in enumerate(rows):
        body = ", ".join(line.encode(name) + ": " + line.encode(row[name]) for name in order if name in row)
        out.append("{" + body + "}" + ("," if index + 1 < len(rows) else ""))
    out.append("]}")
    sys.stdout.buffer.write(("\n".join(out) + "\n").encode("utf-8"))


main()
