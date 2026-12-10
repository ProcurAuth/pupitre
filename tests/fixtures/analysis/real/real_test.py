# SPDX-License-Identifier: MIT OR Apache-2.0
"""The Real test of the analysis: the facts of ansible-core that the rules A1, A2, A6, A7, A8, A14 and A15 of 9.3 take.

It runs a real `ansible-playbook` on the local host of a container with no network. Each fact is a
check: the test fails when ansible-core changes the fact, and the spec then needs a change. Use: python3 -I real_test.py <result file>. Nothing here reads the network.

The script also writes probes.json next to the result file: the probe items of FOLDER_PROBES, and the file that each
name of each item read. The Rust test of the analysis (src/analysis/tests_real.rs) reads it (run.sh runs it last). The probe items sit in the folder
`playbooks/` of a volume: the playbook is `playbooks/playbook.yml`, so the base of the search is that folder.
"""

import json
import os
import subprocess
import sys
import tempfile

HEADER = "#jinja2:variable_start_string:'[%', variable_end_string:'%]'"

PLAYBOOK = """
- hosts: localhost
  gather_facts: false
  tasks:
    # F1: the header on the first line of a template file changes the delimiters.
    - ansible.builtin.template: {src: templates/first.j2, dest: OUT/f1}
    # F2: the header on another line does nothing.
    - ansible.builtin.template: {src: templates/second.j2, dest: OUT/f2}
    # F3: a string of the code that starts with the header is also read with other delimiters.
    - ansible.builtin.copy:
        dest: OUT/f3
        content: "HEADER\\n[% 1 + 1 %] {{ 1 + 1 }}\\n"
    # F4: Jinja joins two strings next to each other.
    - ansible.builtin.copy:
        dest: OUT/f4
        content: "{{ 'a' 'b' }}"
    # F5: the name `lookup` is a value that a template can call after an alias.
    - ansible.builtin.copy:
        dest: OUT/f5
        content: "{{ (lookup)('pipe', 'echo hi') }}"
    # F6: a lookup name with the escape \\x70 (the letter p).
    - ansible.builtin.copy:
        dest: OUT/f6
        content: "{{ lookup('\\\\x70ipe', 'echo hi') }}"
      ignore_errors: true
    # F7: a bare expression of `when` calls a lookup.
    - ansible.builtin.copy: {dest: OUT/f7, content: ran}
      when: lookup('pipe', 'echo hi') == 'hi'
    # F8: `var` of `debug` is an expression.
    - ansible.builtin.debug: {var: "lookup('pipe', 'echo hi')"}
      register: dbg
    - ansible.builtin.copy:
        dest: OUT/f8
        content: "{{ dbg | to_json }}"
    # F9: a raw block and a comment are not evaluated.
    - ansible.builtin.copy:
        dest: OUT/f9
        content: "{% raw %}{{ 1 + 1 }}{% endraw %}{# {{ 2 + 2 }} #}"
    # F10: an include with an absolute name reads no file of the runner node (Jinja cuts the first slash).
    - ansible.builtin.template: {src: templates/include.j2, dest: OUT/f10}
      ignore_errors: true
"""


# The facts of the forms that the analysis refuses because ansible-core reads them in another way (the checks Y1
# to Y9 without Y7, and P2). Each check fails when ansible-core changes the fact. The tasks run on the local
# host with no network, and no lookup `pipe` runs: each task writes a value that tells which reading won.
PARITY_PLAYBOOK = """
- hosts: localhost
  gather_facts: false
  vars:
    extra:
      src: WORK/outside.txt
    y9_var: from the play
  tasks:
    # Y1: the arguments of template change the delimiters.
    - ansible.builtin.template: {src: templates/y1.j2, dest: OUT/y1, variable_start_string: "[%", variable_end_string: "%]"}
    # Y2: an include of Jinja reads another file of the item.
    - ansible.builtin.template: {src: templates/y2.j2, dest: OUT/y2}
    - ansible.builtin.copy: {dest: OUT/y2b, content: "{% include 'files/y2.j2' %}"}
    # Y3: template renders a local file also with remote_src.
    - ansible.builtin.template: {src: files/y3.j2, dest: OUT/y3, remote_src: true}
    # Y4: var of debug in the form k=v is an expression.
    - ansible.builtin.debug: var=6*7
      register: y4
    - ansible.builtin.copy: {dest: OUT/y4, content: "{{ y4 | to_json }}"}
    # Y5: _raw_params wins over file.
    - ansible.builtin.include_tasks: {file: vars/y5_file.yml, _raw_params: files/y5_raw.yml}
    # Y6: args from a variable gives src.
    - ansible.builtin.copy: {dest: OUT/y6}
      args: "{{ extra }}"
    # Y8: set_fact templates the name of a variable.
    - ansible.builtin.set_fact:
        "{{ 'y8_' ~ 'name' }}": set by a template
    - ansible.builtin.copy: {dest: OUT/y8, content: "{{ y8_name }}"}
    # Y9: a variable of the play wins over a host variable of the inventory.
    - ansible.builtin.copy: {dest: OUT/y9, content: "{{ y9_var }}"}
    # P2: a nested include looks first in the folder of the include above it (include_tasks and import_tasks).
    - ansible.builtin.include_tasks: files/p2a.yml
    - ansible.builtin.import_tasks: files/p2b.yml
    - ansible.builtin.include_tasks: files/p2c.yml
    # P2: the search path of a task in an included file starts with the folder of that file.
    - ansible.builtin.include_tasks: files/p2d.yml
"""

PARITY_FILES = {
    "templates/y1.j2": "[% 1 + 1 %]",
    "templates/y2.j2": "{% include 'files/y2.j2' %}",
    "files/y2.j2": "{{ 'included' }}",
    "files/y3.j2": "{{ 'rendered' }}",
    "vars/y5_file.yml": "- ansible.builtin.copy: {dest: OUT/y5, content: file}\n",
    "files/y5_raw.yml": "- ansible.builtin.copy: {dest: OUT/y5, content: raw}\n",
    "files/p2a.yml": "- ansible.builtin.include_tasks: files/x.yml\n",
    "files/x.yml": "- ansible.builtin.copy: {dest: OUT/p2a, content: root}\n",
    "files/files/x.yml": "- ansible.builtin.copy: {dest: OUT/p2a, content: nested}\n",
    "files/p2b.yml": "- ansible.builtin.include_tasks: files/z.yml\n",
    "files/z.yml": "- ansible.builtin.copy: {dest: OUT/p2b, content: root}\n",
    "files/files/z.yml": "- ansible.builtin.copy: {dest: OUT/p2b, content: nested}\n",
    "files/p2c.yml": "- ansible.builtin.include_tasks: files/y.yml\n",
    "files/y.yml": "- ansible.builtin.copy: {dest: OUT/p2c, content: root}\n",
    "files/p2d.yml": (
        "- ansible.builtin.template: {src: t.j2, dest: OUT/p2t}\n"
        "- ansible.builtin.include_vars: v.yml\n"
        "- ansible.builtin.copy: {dest: OUT/p2v, content: '{{ p2_value }}'}\n"
        "- ansible.builtin.copy: {src: c.txt, dest: OUT/p2c2}\n"
    ),
    "templates/t.j2": "root",
    "files/templates/t.j2": "next to the file",
    "vars/v.yml": "p2_value: root\n",
    "files/vars/v.yml": "p2_value: next to the file\n",
    "files/c.txt": "root",
    "files/files/c.txt": "next to the file",
}


# The places of a name that starts with its folder (P2, 9.3 A8). In path_dwim_relative_stack, ansible-core 2.19 and
# 2.20 compare the first segment of the name (bytes) with the folder (a text). So they try <folder>/<name> in each
# folder of the search path also for a name that starts with <folder>: src: templates/t.j2 in files/a.yml reads
# files/templates/templates/t.j2 first. 2.21 does not try these places. Each file of a probe holds its own path, so
# the output tells which file a version read. A template in such a place runs the lookup pipe with echo, in the
# container with no network. The facts go to probes.json, next to the result file. The Rust test
# the_analysis_reads_each_file_that_a_real_ansible_core_reads (analysis/tests_parity.rs) runs the analysis on the
# same items: it reads each file that a version reads, and refuses a name that two versions read from two files.
NESTED_FIRST = ("2.19", "2.20")
PIPE = "{{ lookup('pipe', 'echo %s') }}\n"
INCLUDE_PLAY = "- hosts: localhost\n  gather_facts: false\n  tasks:\n    - ansible.builtin.include_tasks: files/a.yml\n"
INCLUDED = (
    "- ansible.builtin.template:\n"
    "    src: templates/t.j2\n"
    "    dest: \"{{ playbook_dir }}/out/template\"\n"
    "  ignore_errors: true\n"
    "- ansible.builtin.include_vars: vars/v.yml\n"
    "  ignore_errors: true\n"
    "- ansible.builtin.copy:\n"
    "    src: files/c.txt\n"
    "    dest: \"{{ playbook_dir }}/out/copy\"\n"
    "  ignore_errors: true\n"
    "- ansible.builtin.copy:\n"
    "    dest: \"{{ playbook_dir }}/out/vars\"\n"
    "    content: \"{{ v | default('') }}\"\n"
)
# The output, the file, the line and the module of each name of INCLUDED.
INCLUDED_NAMES = (("template", "files/a.yml", 2, "template"), ("vars", "files/a.yml", 5, "include_vars"),
                  ("copy", "files/a.yml", 8, "copy"))
PLAYBOOK_LEVEL = (
    "- hosts: localhost\n  gather_facts: false\n  tasks:\n"
    "    - ansible.builtin.template:\n"
    "        src: templates/t.j2\n"
    "        dest: \"{{ playbook_dir }}/out/template\"\n"
    "      ignore_errors: true\n"
    "    - ansible.builtin.copy:\n"
    "        src: files/c.txt\n"
    "        dest: \"{{ playbook_dir }}/out/copy\"\n"
    "      ignore_errors: true\n"
)
ROOT_FILES = {"templates/t.j2": "templates/t.j2\n", "vars/v.yml": "v: vars/v.yml\n", "files/c.txt": "files/c.txt\n"}
NESTED_FILES = {
    "files/templates/templates/t.j2": PIPE % "files/templates/templates/t.j2",
    "files/vars/vars/v.yml": "v: files/vars/vars/v.yml\n",
    "files/files/files/c.txt": "files/files/files/c.txt\n",
}
# name: (description, files, names, the files that 2.19 and 2.20 read, the files that 2.21 reads). "" is no file.
FOLDER_PROBES = {
    "both": ("the files of each version in an included file",
             dict({"playbook.yml": INCLUDE_PLAY, "files/a.yml": INCLUDED}, **ROOT_FILES, **NESTED_FILES),
             INCLUDED_NAMES,
             {"template": "files/templates/templates/t.j2", "vars": "files/vars/vars/v.yml",
              "copy": "files/files/files/c.txt"},
             {"template": "templates/t.j2", "vars": "vars/v.yml", "copy": "files/c.txt"}),
    "nested": ("only the files of 2.19 and 2.20 in an included file",
               dict({"playbook.yml": INCLUDE_PLAY, "files/a.yml": INCLUDED}, **NESTED_FILES),
               INCLUDED_NAMES,
               {"template": "files/templates/templates/t.j2", "vars": "files/vars/vars/v.yml",
                "copy": "files/files/files/c.txt"},
               {"template": "", "vars": "", "copy": ""}),
    "base": ("the place <folder>/<name> from the folder of the playbook",
             {"playbook.yml": INCLUDE_PLAY, "files/a.yml": INCLUDED,
              "templates/templates/t.j2": PIPE % "templates/templates/t.j2"},
             INCLUDED_NAMES,
             {"template": "templates/templates/t.j2", "vars": "", "copy": ""},
             {"template": "", "vars": "", "copy": ""}),
    "playbook": ("a task of playbook.yml",
                 {"playbook.yml": PLAYBOOK_LEVEL, "templates/t.j2": "templates/t.j2\n",
                  "templates/templates/t.j2": PIPE % "templates/templates/t.j2", "files/c.txt": "files/c.txt\n",
                  "files/files/c.txt": "files/files/c.txt\n"},
                 (("template", "playbook.yml", 5, "template"), ("copy", "playbook.yml", 9, "copy")),
                 {"template": "templates/templates/t.j2", "copy": "files/files/c.txt"},
                 {"template": "templates/t.j2", "copy": "files/c.txt"}),
}


def folder_probes(work, env, check, facts_path):
    """Run each probe of FOLDER_PROBES, check the file that each name reads, and write the facts for the Rust test."""
    import ansible.release

    version = ".".join(ansible.release.__version__.split(".")[:2])
    check("the version of ansible-core is in the matrix of the probes of a name that starts with its folder",
          version in NESTED_FIRST + ("2.21",), version)
    probes = []
    for name, (description, files, names, nested_first, later) in FOLDER_PROBES.items():
        root = os.path.join(work, name)
        base = os.path.join(root, "playbooks")
        os.makedirs(os.path.join(base, "out"))
        for path, text in files.items():
            full = os.path.join(base, path)
            os.makedirs(os.path.dirname(full), exist_ok=True)
            with open(full, "w", encoding="utf-8") as f:
                f.write(text)
        proc = subprocess.run(
            ["ansible-playbook", "-i", "localhost,", "-c", "local", "playbooks/playbook.yml"],
            cwd=root, env=env, capture_output=True, text=True, check=False,
        )
        reads = {}
        for output, _, _, _ in names:
            path = os.path.join(base, "out", output)
            reads[output] = ""
            if os.path.exists(path):
                with open(path, encoding="utf-8") as f:
                    reads[output] = f.read().strip()
        expected = nested_first if version in NESTED_FIRST else later
        check("a name that starts with its folder, " + description + ": the file of each name",
              proc.returncode == 0 and reads == expected, (proc.returncode, reads))
        probes.append({
            "name": name,
            "files": files,
            "names": [{"file": file, "line": line, "module": module, "read": reads[output]}
                      for output, file, line, module in names],
        })
    with open(facts_path, "w", encoding="utf-8") as f:
        json.dump({"ansible": ansible.release.__version__, "probes": probes}, f, sort_keys=True, separators=(",", ":"))


def parity(work, env, check):
    """Run the playbook of the forms that the analysis refuses, and check each fact."""
    out = os.path.join(work, "out")
    os.makedirs(out)
    for name, text in PARITY_FILES.items():
        path = os.path.join(work, name)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w", encoding="utf-8") as f:
            f.write(text.replace("OUT", out))
    with open(os.path.join(work, "outside.txt"), "w", encoding="utf-8") as f:
        f.write("a file of the runner node")
    with open(os.path.join(work, "playbook.yml"), "w", encoding="utf-8") as f:
        f.write(PARITY_PLAYBOOK.replace("OUT", out).replace("WORK", work))
    with open(os.path.join(work, "inventory.yml"), "w", encoding="utf-8") as f:
        f.write("all:\n  hosts:\n    localhost:\n      ansible_connection: local\n      y9_var: from the inventory\n")
    proc = subprocess.run(
        ["ansible-playbook", "-i", "inventory.yml", "playbook.yml"],
        cwd=work, env=env, capture_output=True, text=True, check=False,
    )

    def read(name):
        path = os.path.join(out, name)
        if not os.path.exists(path):
            return None
        with open(path, encoding="utf-8") as f:
            return f.read()

    check("Y1 variable_start_string of template changes the delimiters (A15 refuses the six arguments)",
          read("y1") == "2", read("y1"))
    check("Y2 an include of Jinja reads another template, in a file and in a string (A7 refuses it)",
          read("y2") == "included" and read("y2b") == "included", (read("y2"), read("y2b")))
    check("Y3 template renders a file of the runner node also with remote_src (A8 reads its src)",
          read("y3") == "rendered", read("y3"))
    check("Y4 var of debug in the form k=v is an expression (A6 and A7 read it)",
          read("y4") is not None and '"6*7": 42' in read("y4"), read("y4"))
    check("Y5 include_tasks loads _raw_params and not file (A8 refuses both in one task)", read("y5") == "raw", read("y5"))
    check("Y6 args with a template gives the arguments of the module (A2 refuses it)",
          read("y6") == "a file of the runner node", read("y6"))
    check("Y8 set_fact templates the name of a variable (A14 refuses a name with a template)",
          read("y8") == "set by a template", read("y8"))
    check("Y9 a variable of the play wins over a host variable of the inventory (A14 refuses pupitre_ names)",
          read("y9") == "from the play", read("y9"))
    check("a nested include_tasks below include_tasks runs the file in the folder of the include above (A8)",
          read("p2a") == "nested", read("p2a"))
    check("a nested include_tasks below import_tasks runs the file in the folder of the import above (A8)",
          read("p2b") == "nested", read("p2b"))
    check("with no file there, a nested include_tasks runs the file of the folder of the playbook",
          read("p2c") == "root", read("p2c"))
    check("template, include_vars and copy in an included file read the file next to it first (A8)",
          (read("p2t"), read("p2v"), read("p2c2")) == ("next to the file",) * 3,
          (read("p2t"), read("p2v"), read("p2c2")))
    return proc


# The facts of the argument check of a role (4.20, 9.23, the checks AS1 and AS2). ansible-core adds a task of
# validate_argument_spec before the tasks of a role whose specification has the entry point. No file of the code holds
# that task, so A1 sees no task. The task evaluates the strings of the specification as templates, so A6 and A7 read
# meta/argument_specs.yml and meta/main.yml. A choice with a template passes only when the task evaluates it.
ARGUMENT_PLAYBOOK = """
- hosts: localhost
  gather_facts: false
  roles:
    - {role: spec, x: ab}
    - meta_only
  tasks:
    - ansible.builtin.include_role: {name: entry, tasks_from: other}
    - ansible.builtin.include_role: {name: plain}
"""

ARGUMENT_FILES = {
    "roles/spec/meta/argument_specs.yml": (
        "argument_specs:\n  main:\n    options:\n      x:\n        type: str\n"
        "        choices: [\"{{ 'a' ~ 'b' }}\"]\n        description: x\n"
    ),
    "roles/spec/tasks/main.yml": "- ansible.builtin.debug: {msg: spec}\n",
    "roles/meta_only/meta/main.yml": "argument_specs:\n  main:\n    options: {}\n",
    "roles/meta_only/tasks/main.yml": "- ansible.builtin.debug: {msg: meta_only}\n",
    "roles/entry/meta/argument_specs.yml": "argument_specs:\n  main:\n    options: {}\n",
    "roles/entry/tasks/main.yml": "- ansible.builtin.debug: {msg: main}\n",
    "roles/entry/tasks/other.yml": "- ansible.builtin.debug: {msg: other}\n",
    "roles/plain/tasks/main.yml": "- ansible.builtin.debug: {msg: plain}\n",
}


def argument_checks(work, env, check):
    """Run the playbook of the roles with and without a specification, and check AS1 and AS2."""
    for name, text in ARGUMENT_FILES.items():
        path = os.path.join(work, name)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w", encoding="utf-8") as f:
            f.write(text)
    with open(os.path.join(work, "playbook.yml"), "w", encoding="utf-8") as f:
        f.write(ARGUMENT_PLAYBOOK)
    proc = subprocess.run(
        ["ansible-playbook", "-i", "localhost,", "-c", "local", "playbook.yml"],
        cwd=work, env=env, capture_output=True, text=True, check=False,
    )
    tasks = [line.split("[", 1)[1].rsplit("]", 1)[0] for line in proc.stdout.splitlines() if line.startswith("TASK [")]
    checks = [t for t in tasks if "Validating arguments against arg spec" in t]
    check("AS1 ansible-core adds the argument check only before a role whose specification has the entry point, from "
          "meta/argument_specs.yml or meta/main.yml (4.20: no file of the code holds it, so A1 sees no task)",
          checks == ["spec : Validating arguments against arg spec 'main'", "meta_only : Validating arguments against arg spec 'main'"],
          tasks)
    check("AS2 the argument check evaluates the strings of the specification as templates (A6 and A7 read the files)",
          proc.returncode == 0, proc.stdout[-1500:])
    return proc


def main() -> int:
    result_path = sys.argv[1]
    work = tempfile.mkdtemp(prefix="real-")
    out = os.path.join(work, "out")
    os.makedirs(os.path.join(work, "templates"))
    os.makedirs(out)
    files = {
        "templates/first.j2": HEADER + "\n[% 1 + 1 %] {{ 1 + 1 }}\n",
        "templates/second.j2": "x\n" + HEADER + "\n[% 1 + 1 %] {{ 1 + 1 }}\n",
        "templates/include.j2": "{% include '/etc/hostname' %}\n",
        "playbook.yml": PLAYBOOK.replace("OUT", out).replace("HEADER", HEADER),
    }
    for name, text in files.items():
        with open(os.path.join(work, name), "w", encoding="utf-8") as f:
            f.write(text)
    env = dict(os.environ, ANSIBLE_LOCALHOST_WARNING="false", ANSIBLE_HOME=os.path.join(work, "home"),
               ANSIBLE_LOCAL_TEMP=os.path.join(work, "tmp"), HOME=work)
    proc = subprocess.run(
        ["ansible-playbook", "-i", "localhost,", "-c", "local", "playbook.yml"],
        cwd=work, env=env, capture_output=True, text=True, check=False,
    )

    def read(name):
        path = os.path.join(out, name)
        if not os.path.exists(path):
            return None
        with open(path, encoding="utf-8") as f:
            return f.read()

    checks = []

    def check(name, ok, detail):
        checks.append({"name": name, "ok": bool(ok), "detail": detail})

    f1, f2, f3, f4 = read("f1"), read("f2"), read("f3"), read("f4")
    check("F1 header on the first line changes the delimiters (A15)", f1 == "2 {{ 1 + 1 }}\n", f1)
    check("F2 header on another line does nothing", f2 == "x\n" + HEADER + "\n[% 1 + 1 %] 2\n", f2)
    check("F3 a string that starts with the header is read with other delimiters (A15 on strings)",
          f3 == "2 {{ 1 + 1 }}\n", f3)
    check("F4 two strings next to each other are one string (A6 refuses the form)", f4 == "ab", f4)
    check("F5 the name lookup is a value that a template can call (A6 refuses the bare name)",
          read("f5") == "hi", read("f5"))
    f6 = read("f6")
    check("F6 the escape of Python is not decoded in a lookup name (the name stays unknown)",
          f6 is None, f6)
    check("F7 a bare expression of when calls a lookup (the reader of 9.3 reads it)", read("f7") == "ran", read("f7"))
    f8 = read("f8")
    check("F8 var of debug is an expression (the reader of 9.3 reads it)",
          f8 is not None and '"lookup(\'pipe\', \'echo hi\')": "hi"' in f8, f8)
    check("F9 a raw block and a comment are not evaluated", read("f9") == "{{ 1 + 1 }}", read("f9"))
    f10 = read("f10")
    check("F10 a template include with an absolute name reads no file (10.6 and A8 need no rule for it)",
          f10 is None, f10)
    second = tempfile.mkdtemp(prefix="parity-")
    parity_env = dict(env, ANSIBLE_HOME=os.path.join(second, "home"), ANSIBLE_LOCAL_TEMP=os.path.join(second, "tmp"),
                      HOME=second)
    parity_proc = parity(second, parity_env, check)
    third = tempfile.mkdtemp(prefix="folder-")
    folder_env = dict(env, ANSIBLE_HOME=os.path.join(third, "home"), ANSIBLE_LOCAL_TEMP=os.path.join(third, "tmp"),
                      HOME=third)
    folder_probes(third, folder_env, check, os.path.join(os.path.dirname(os.path.abspath(result_path)), "probes.json"))
    fourth = tempfile.mkdtemp(prefix="arguments-")
    argument_env = dict(env, ANSIBLE_HOME=os.path.join(fourth, "home"), ANSIBLE_LOCAL_TEMP=os.path.join(fourth, "tmp"),
                        HOME=fourth)
    argument_proc = argument_checks(fourth, argument_env, check)
    with open(result_path, "w", encoding="utf-8") as f:
        json.dump({"ansible": subprocess.run(["ansible", "--version"], capture_output=True, text=True,
                                             check=False).stdout.splitlines()[0],
                   "checks": checks, "returncode": proc.returncode}, f, indent=1)
    for c in checks:
        print(("ok   " if c["ok"] else "FAIL ") + c["name"] + ("" if c["ok"] else " -> " + repr(c["detail"])))
    for done in (proc, parity_proc, argument_proc):
        if done.returncode not in (0, 2):
            print(done.stdout[-2000:], done.stderr[-2000:])
            return 1
    return 0 if all(c["ok"] for c in checks) else 1


if __name__ == "__main__":
    sys.exit(main())
