#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Compare the F6 table of pupitre-core with the plugin loaders of the installed ansible-core.

Use: check.py <path of crates/pupitre-core/src/analysis/plugin_dirs.rs>

Four checks, each on the installed version:
  1. The names in PLUGIN_LOADER_DIRS equal the set of `subdir` of get_all_plugin_loaders().
  2. The names that add_all_plugin_dirs() adds to the loaders, for a folder that holds every candidate name,
     equal the same set. This reads the behaviour of ansible-core, not the attribute `subdir` alone.
  3. The names in EXTRA_CODE_DIRS are the folders that the collection finder reads next to a playbook.
  4. A local task runs with the folder of its playbook as the working directory. Rule F6 refuses a `.py` file
     below the playbooks folder because of this fact (9.11): a Python program that reads its code from stdin
     or `-c` imports a module of its working directory.
Exit code 0 when all checks pass, 1 when a name differs, 2 for a usage error.
"""
import os
import re
import subprocess
import sys
import tempfile


def table(text, name):
    """Return the quoted names between `// BEGIN <name>` and `// END <name>` of the Rust source."""
    match = re.search(r"// BEGIN %s\n(.*?)// END %s\n" % (re.escape(name), re.escape(name)), text, re.S)
    if match is None:
        sys.exit("error: markers of %s not found" % name)
    return re.findall(r'"([^"]+)"', match.group(1))


def local_task_cwd():
    """Run a local task of a playbook in `playbooks/app/`. Return (working directory, playbook folder, error)."""
    with tempfile.TemporaryDirectory() as base:
        base = os.path.realpath(base)
        folder = os.path.join(base, "playbooks", "app")
        os.makedirs(folder)
        marker = os.path.join(base, "cwd.txt")
        with open(os.path.join(folder, "site.yml"), "w", encoding="utf-8") as handle:
            handle.write(
                "- hosts: localhost\n  connection: local\n  gather_facts: false\n  tasks:\n"
                "    - ansible.builtin.shell: pwd -P > {{ marker }}\n"
            )
        env = {
            "PATH": os.environ.get("PATH", "/usr/local/bin:/usr/bin:/bin"),
            "HOME": base,
            "LANG": "C.UTF-8",
            "LC_ALL": "C.UTF-8",
            "ANSIBLE_LOCAL_TEMP": base,
            "ANSIBLE_CONFIG": os.path.join(base, "none.cfg"),
        }
        done = subprocess.run(
            ["ansible-playbook", "-i", "localhost,", "-e", "marker=" + marker, "playbooks/app/site.yml"],
            cwd=base, env=env, stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=120, check=False,
        )
        if done.returncode != 0 or not os.path.exists(marker):
            return None, folder, "the probe play failed (exit %d): %s" % (done.returncode, (done.stdout + done.stderr)[-400:])
        with open(marker, encoding="utf-8") as handle:
            return handle.read().strip(), folder, None


def main():
    if len(sys.argv) != 2:
        print(__doc__, file=sys.stderr)
        return 2
    with open(sys.argv[1], encoding="utf-8") as handle:
        source = handle.read()
    rust_loaders = table(source, "plugin-loader-dirs")
    rust_extra = table(source, "extra-code-dirs")

    import ansible
    from ansible.plugins import loader

    problems = []
    if len(rust_loaders) != len(set(rust_loaders)) or rust_loaders != sorted(rust_loaders):
        problems.append("PLUGIN_LOADER_DIRS must hold sorted names with no duplicate: %r" % rust_loaders)

    loaders = loader.get_all_plugin_loaders()
    union = {obj.subdir for _name, obj in loaders if obj.subdir}
    if set(rust_loaders) != union:
        problems.append(
            "PLUGIN_LOADER_DIRS differs from the loaders: only in Rust %s, only in ansible-core %s"
            % (sorted(set(rust_loaders) - union), sorted(union - set(rust_loaders)))
        )

    # Behaviour: make every candidate folder, call add_all_plugin_dirs, and see which ones a loader took.
    candidates = sorted(union | set(rust_loaders) | set(rust_extra) | {"modules", "plugins", "roles", "files"})
    with tempfile.TemporaryDirectory() as base:
        for name in candidates:
            os.mkdir(os.path.join(base, name))
        loader.add_all_plugin_dirs(base)
        added = set()
        for _name, obj in loader.get_all_plugin_loaders():
            for path in obj._get_paths(subdirs=False):
                if os.path.dirname(path) == base:
                    added.add(os.path.basename(path))
    if added != set(rust_loaders):
        problems.append(
            "add_all_plugin_dirs adds %s but PLUGIN_LOADER_DIRS holds %s" % (sorted(added), sorted(rust_loaders))
        )

    if rust_extra != ["collections"]:
        problems.append("EXTRA_CODE_DIRS must be exactly ['collections']: %r" % rust_extra)
    finder = os.path.join(
        os.path.dirname(ansible.__file__), "utils", "collection_loader", "_collection_finder.py"
    )
    with open(finder, encoding="utf-8") as handle:
        if "os.path.join(_to_text(p), 'collections') for p in playbook_paths" not in handle.read():
            problems.append("the collection finder no longer reads <playbook folder>/collections")

    cwd, folder, error = local_task_cwd()
    if error is not None:
        problems.append(error)
    elif cwd != folder:
        problems.append(
            "a local task runs in %s, not in the playbook folder %s: rule F6 for a .py file needs a review"
            % (cwd, folder)
        )

    print("ansible-core %s: %d loader folders, extra %s" % (ansible.__version__, len(union), rust_extra))
    for problem in problems:
        print("FAIL: " + problem, file=sys.stderr)
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
