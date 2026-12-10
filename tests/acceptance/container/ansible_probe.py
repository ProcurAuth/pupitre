# SPDX-License-Identifier: MIT OR Apache-2.0
"""Probes of ansible-core that run in the runner image with its Python. They print one JSON object.

`vars` gives the variable, ini and environment names of the connection plugin `ssh`. `yaml` gives the way that the loader
of Ansible reads the line ends of YAML 1.1. Python standard library and ansible-core only.
"""
import json
import subprocess
import sys


def connection_names() -> dict:
    out = subprocess.run(["ansible-doc", "-t", "connection", "-j", "ansible.builtin.ssh"], capture_output=True, text=True, check=True).stdout
    doc = json.loads(out)["ansible.builtin.ssh"]["doc"]
    variables, ini = set(), set()
    for option in doc["options"].values():
        for item in option.get("vars", []):
            variables.add(item["name"])
        for item in option.get("ini", []):
            ini.add("%s.%s" % (item["section"], item["key"]))
    return {"vars": sorted(variables), "ini": sorted(ini), "version": doc.get("version_added", "")}


def yaml_line_ends() -> dict:
    from ansible.parsing.dataloader import DataLoader

    loader = DataLoader()
    result = {}
    for label, end in (("lf", "\n"), ("cr", "\r"), ("crlf", "\r\n"), ("nel", "\x85"), ("ls", " "), ("ps", " "), ("vt", "\x0b"), ("ff", "\x0c")):
        text = "a: 1%sb: 2%s" % (end, end)
        try:
            result[label] = loader.load(text)
        except Exception as error:  # the loader refuses the text: the answer says it
            result[label] = "error: %s" % type(error).__name__
    return result


def main() -> int:
    kind = sys.argv[1]
    print(json.dumps({"vars": connection_names, "yaml": yaml_line_ends}[kind]()))
    return 0


if __name__ == "__main__":
    sys.exit(main())
