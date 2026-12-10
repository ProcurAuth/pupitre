# SPDX-License-Identifier: MIT OR Apache-2.0
"""Run `ansible-inventory --list` on each hosts file and write the facts that the folder model has.

The script tests/ci/inventory-parity.sh runs this script in a container with a pinned ansible-core
and no network.

  inventory_tree.py tree <fixtures> <out> <name>   write <out>/<name>/<case>.txt for each hosts file

A hosts file is a file `*.ini`, `*.yml`, `*.yaml` or `*.plain` of <fixtures>. The script copies it to the hosts
file of an inventory folder: `hosts.ini`, `hosts.yml`, `hosts.yaml`, or `hosts` for `*.plain` (a name with no
extension, which the plugin `yaml` of ansible-core also reads). It forces ONE inventory plugin in an
`ansible.cfg`, as 4.12 does: `yaml` for `hosts.yml` and `hosts.yaml`, `ini` for `hosts` and `hosts.ini`. The plugin
that it used is in `<out>/<name>/<case>.plugin`. The facts are lines of the form

  host <TAB> <host name> <TAB> <direct groups, with commas>
  group <TAB> <group name> <TAB> <children, with commas>

sorted by name. A host is in `ungrouped` when it has no other group. The group `all` and the group
`ungrouped` are always there. The first line is `OK`. It is `ERR` when ansible-core refuses the file.
The Rust test crates/pupitre-core/tests/folder_inventory_parity.rs reads these files.
"""

import json
import os
import shutil
import subprocess
import sys
import tempfile


def facts(data):
    groups = {k: v for k, v in data.items() if k != "_meta"}
    hosts = set(data.get("_meta", {}).get("hostvars", {}))
    for body in groups.values():
        hosts.update(body.get("hosts", []))
    names = {"all", "ungrouped"} | set(groups)
    children = {}
    for name, body in groups.items():
        children[name] = sorted(body.get("children", []))
        names.update(body.get("children", []))
    lines = ["OK"]
    for host in sorted(hosts):
        direct = sorted(g for g, body in groups.items() if host in body.get("hosts", []))
        lines.append("host\t%s\t%s" % (host, ",".join(direct)))
    for name in sorted(names):
        lines.append("group\t%s\t%s" % (name, ",".join(children.get(name, []))))
    return "\n".join(lines) + "\n"


# The hosts file name of a fixture extension, and the one plugin that 4.12 forces for that name.
HOSTS_NAMES = {".ini": "hosts.ini", ".yml": "hosts.yml", ".yaml": "hosts.yaml", ".plain": "hosts"}
PLUGINS = {"hosts": "ini", "hosts.ini": "ini", "hosts.yml": "yaml", "hosts.yaml": "yaml"}


def run(path, plugin):
    config = os.path.join(os.path.dirname(path), "ansible.cfg")
    with open(config, "w", encoding="utf-8") as handle:
        handle.write("[inventory]\nenable_plugins = %s\n" % plugin)
    env = dict(os.environ, HOME="/tmp", ANSIBLE_LOCAL_TEMP="/tmp/ansible-local", ANSIBLE_CONFIG=config,
               ANSIBLE_INVENTORY_UNPARSED_FAILED="True", ANSIBLE_INVENTORY_ANY_UNPARSED_IS_FAILED="True")
    done = subprocess.run(["ansible-inventory", "-i", path, "--list"], env=env, capture_output=True, text=True)
    if done.returncode != 0:
        return "ERR\n"
    try:
        return facts(json.loads(done.stdout))
    except ValueError:
        return "ERR\n"


def command_tree(fixtures, out, name):
    base = os.path.join(out, name)
    os.makedirs(base, exist_ok=True)
    for entry in sorted(os.listdir(fixtures)):
        stem, ext = os.path.splitext(entry)
        if ext not in HOSTS_NAMES:
            continue
        hosts_name = HOSTS_NAMES[ext]
        with tempfile.TemporaryDirectory() as work:
            target = os.path.join(work, hosts_name)
            shutil.copyfile(os.path.join(fixtures, entry), target)
            result = run(target, PLUGINS[hosts_name])
        with open(os.path.join(base, stem + ext + ".txt"), "w", encoding="utf-8") as handle:
            handle.write(result)
        with open(os.path.join(base, stem + ext + ".plugin"), "w", encoding="utf-8") as handle:
            handle.write(PLUGINS[hosts_name] + "\n")


def main(argv):
    if len(argv) == 5 and argv[1] == "tree":
        command_tree(argv[2], argv[3], argv[4])
        return 0
    print(__doc__)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv))
