# SPDX-License-Identifier: MIT OR Apache-2.0
"""The Python side of the test crates/pupitre-core/tests/cfg_python_parity.rs (2.2, 2.13, 4.12).

The Rust test writes a file `cases.json` in a folder and calls this script with a mode and the
folder. The script compares the answer of the Rust readers with the answer of Python and of
ansible-core. It prints one line for each difference and exits with 1 when there is one.

Modes:

- `configparser`: each `ansible.cfg` text that the Rust reader accepts gives the same sections,
  keys and values with `configparser.ConfigParser(inline_comment_prefixes=(';',))`, which
  ansible-core uses. The section DEFAULT stays empty.
- `literal`: each value of an INI inventory that the Rust reader accepts has the type and the value
  that `ast.literal_eval` gives, as the `ini` inventory plugin of ansible-core reads it.
- `ansible`: each effective `ansible.cfg` that the runner node writes gives the forced values of
  4.12 with the effective file as origin, through `ConfigManager` of ansible-core. An option with
  no row has the origin `default`. An option that ansible-core reads from more than one ini key
  (for example `host_key_checking`) has each key in the forced table. The owners of an ini key are
  the core options, the options of the connection plugin `ssh` and the options of the shell plugin
  `sh`. The effective file of a case is for the hosts file that its `inventory` names: the plugin of
  `[inventory] enable_plugins` follows the name of the file. The option `remote_tmp` of the shell
  `sh` comes from the effective file and does not start with `~`: ansible-core changes such a `~`
  to `~<user>`, and for the connection `local` the shell then gives the passwd home of the user of
  the runner node, not `HOME` (4.12).
  The same mode checks the two tables of 4.12 against ansible-core (the closed list of the folder file):
  each permitted pair is an ini key of an option of ansible-core; no permitted pair is an ini key of a forced
  option; the variable that a permitted row names is in the `vars` of an owner of the pair, and the keyword is an
  attribute of `Play`; each variable of each forced option is in the table 9.5 of the specification, except
  `ansible_remote_tmp`; and each effective file holds only forced rows and permitted rows.

The script reads no environment variable and writes only in the folder that it gets.
"""

import ast
import configparser
import json
import os
import re
import sys
import warnings


def load(folder):
    with open(os.path.join(folder, "cases.json"), "rb") as handle:
        return json.loads(handle.read().decode("utf-8"))


def mode_configparser(data, folder):
    failures = []
    accepted = 0
    for case in data["cfg_cases"]:
        rust = case["rows"]
        if rust is None:
            continue
        accepted += 1
        parser = configparser.ConfigParser(inline_comment_prefixes=(";",))
        try:
            parser.read_string(case["text"])
        except configparser.Error as error:
            failures.append("%s: Python refuses a text that the reader accepts: %s" % (case["id"], error))
            continue
        if parser.defaults():
            failures.append("%s: Python has rows in the section DEFAULT: %r" % (case["id"], dict(parser.defaults())))
            continue
        python = []
        for section in parser.sections():
            for key, value in parser.items(section, raw=True):
                python.append([section, key, value])
        if python != rust:
            failures.append("%s: the rows differ\n  reader: %r\n  Python: %r\n  text:   %r" % (case["id"], rust, python, case["text"]))
    if accepted < 20:
        failures.append("the corpus has %d accepted texts: too few" % accepted)
    print("configparser: %d accepted texts of %d" % (accepted, len(data["cfg_cases"])))
    return failures


def python_value(text):
    """The value of one INI variable as the `ini` plugin of ansible-core reads it."""
    try:
        with warnings.catch_warnings():
            warnings.simplefilter("ignore")
            value = ast.literal_eval(text)
    except (ValueError, SyntaxError):
        return ["str", text]
    except Exception as error:  # a crash of Ansible: the reader must refuse the text
        return ["other", "crash %s" % type(error).__name__]
    if value is ...:
        return ["str", "..."]
    if value is None:
        return ["null", ""]
    if isinstance(value, bool):
        return ["bool", "true" if value else "false"]
    if isinstance(value, int):
        return ["int", str(value)]
    if isinstance(value, float):
        return ["float", repr(value)]
    if isinstance(value, str):
        return ["str", value]
    return ["other", type(value).__name__]


def mode_literal(data, folder):
    failures = []
    accepted = 0
    for case in data["value_cases"]:
        rust = case["value"]
        if rust is None:
            continue
        accepted += 1
        kind, text = python_value(case["text"])
        if kind == "other":
            failures.append("%s: Python reads another type (%s), the reader accepts %r" % (case["id"], text, case["text"]))
        elif kind == "float" and rust[0] == "float":
            if float(rust[1]) != float(text):
                failures.append("%s: float %s against %s for %r" % (case["id"], rust[1], text, case["text"]))
        elif [kind, text] != rust:
            failures.append("%s: the reader gives %r, Python gives %r for %r" % (case["id"], rust, [kind, text], case["text"]))
    if accepted < 50:
        failures.append("the corpus has %d accepted values: too few" % accepted)
    print("literal: %d accepted values of %d" % (accepted, len(data["value_cases"])))
    return failures


def definitions(manager):
    """Map the name of each option of the core to the list of its ini pairs and its definition."""
    found = {}
    for name, definition in manager.get_configuration_definitions().items():
        pairs = [(entry["section"], entry["key"]) for entry in definition.get("ini") or []]
        if pairs:
            found[name] = (pairs, definition)
    return found


# The plugins whose options can own an ini key of the forced table: a type, a name and the module.
PLUGINS = (("connection", "ssh", "ansible.plugins.connection.ssh"), ("shell", "sh", "ansible.plugins.shell.sh"))

# The options that ansible-core expands with `~<user>` for the connection `local` (4.12): a type, a
# name and the option.
HOME_OPTIONS = (("shell", "sh", "remote_tmp"),)


def plugin_options():
    """The options of each plugin of PLUGINS, with the options of its documentation fragments."""
    import importlib
    import yaml
    from ansible.plugins.loader import fragment_loader
    from ansible.utils.plugin_docs import add_fragments

    found = []
    for kind, name, module in PLUGINS:
        code = importlib.import_module(module)
        doc = yaml.safe_load(code.DOCUMENTATION)
        add_fragments(doc, code.__file__, fragment_loader)
        found.append((kind, name, doc.get("options") or {}))
    return found


def owners_of(manager, plugins, pairs):
    """The options of ansible-core that one of the ini pairs names: the core options and the options of
    the plugins.

    Each owner is `(label, ini pairs, type, reader, variables)`. The reader gives the value and the origin.
    `variables` is the list of the host variables (`vars`) of the option."""
    found = []
    for name, (entries, definition) in definitions(manager).items():
        if pairs & set(entries):
            found.append(("core " + name, entries, definition.get("type"),
                          lambda name=name: manager.get_config_value_and_origin(name),
                          variable_names(definition)))
    for kind, plugin, options in plugins:
        for key, option in options.items():
            entries = [(entry["section"], entry["key"]) for entry in option.get("ini") or []]
            if pairs & set(entries):
                found.append(("%s %s" % (plugin, key), entries, option.get("type"),
                              lambda key=key, kind=kind, plugin=plugin: manager.get_config_value_and_origin(
                                  key, plugin_type=kind, plugin_name=plugin),
                              variable_names(option)))
    return found


def variable_names(definition):
    """The names of the host variables of one option definition."""
    return [entry["name"] for entry in definition.get("vars") or []]


SPEC_9 = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "..", "docs", "09-safe-subset.md")

# The only variable of a forced option that 9.5 does not refuse (4.12): a value of the folder only moves the
# files of a task.
VARIABLE_EXCEPTIONS = {"ansible_remote_tmp"}


def refused_variables():
    """The names of the table 9.5 of the specification: the first name of each row."""
    with open(SPEC_9, "rb") as handle:
        text = handle.read().decode("utf-8")
    start = text.index("### 9.5 ")
    end = text.index("\n### ", start + 1)
    names = set()
    for line in text[start:end].splitlines():
        found = re.match(r"\| `([a-z0-9_]+)`", line)
        if found:
            names.add(found.group(1))
    return names


def mode_ansible_tables(data):
    """The checks of the two tables of 4.12 against ansible-core (see the top of this file)."""
    from ansible.config.manager import ConfigManager
    from ansible.playbook.play import Play

    failures = []
    manager = ConfigManager()
    plugins = plugin_options()
    forced = {(row["section"], row["key"]) for row in data["forced"]["hosts.yml"]}
    permitted = [(row["section"], row["key"], row["keyword"], row["variable"]) for row in data["permitted"]]
    permitted_pairs = {(section, key) for section, key, _keyword, _variable in permitted}
    if len(permitted_pairs) != len(permitted) or len(permitted) < 30:
        failures.append("the permitted table has %d rows and %d pairs" % (len(permitted), len(permitted_pairs)))
    keywords = set(Play.fattributes)
    # 1. Each permitted pair is an ini key of ansible-core.
    # 3. The variable is in the `vars` of an owner of the pair, and the keyword is an attribute of Play.
    for section, key, keyword, variable in permitted:
        owners = owners_of(manager, plugins, {(section, key)})
        if not owners:
            failures.append("permitted [%s] %s is an ini key of no option" % (section, key))
            continue
        if variable is not None and not any(variable in names for _l, _e, _t, _r, names in owners):
            failures.append("permitted [%s] %s: the variable %s is in the vars of no owner (%s)" % (
                section, key, variable, ", ".join(label for label, *_rest in owners)))
        if keyword is not None and keyword not in keywords:
            failures.append("permitted [%s] %s: the keyword %s is not an attribute of Play" % (section, key, keyword))
    # 2. No permitted pair is an ini key of a forced option.
    forced_owners = owners_of(manager, plugins, forced)
    for label, entries, _kind, _read, _names in forced_owners:
        for entry in entries:
            if entry in permitted_pairs:
                failures.append("the pair [%s] %s is permitted and is an ini key of the forced option %s" % (entry + (label,)))
    # 4. Each variable of each forced option is in 9.5, except ansible_remote_tmp.
    refused = refused_variables()
    variables = 0
    for label, _entries, _kind, _read, names in forced_owners:
        for name in names:
            variables += 1
            if name not in refused and name not in VARIABLE_EXCEPTIONS:
                failures.append("the variable %s of the forced option %s is not in the table 9.5" % (name, label))
    if variables < 10:
        failures.append("only %d variables of forced options found: too few" % variables)
    print("tables: %d permitted pairs, %d forced pairs, %d variables of forced options" % (
        len(permitted), len(forced), variables))
    return failures


def mode_ansible(data, folder):
    from ansible.config.manager import ConfigManager, ensure_type
    import ansible.release

    failures = mode_ansible_tables(data)
    print("ansible-core %s" % ansible.release.__version__)
    plugins = plugin_options()
    permitted_pairs = {(row["section"], row["key"]) for row in data["permitted"]}
    checked = 0
    for case in data["effective"]:
        path = os.path.join(folder, "effective-%s.cfg" % case["id"])
        with open(path, "wb") as handle:
            handle.write(case["bytes"].encode("utf-8"))
        manager = ConfigManager(conf_file=path)
        for kind, plugin, options in plugins:
            manager.initialize_plugin_configuration_definitions(kind, plugin, options)
        for kind, plugin, key in HOME_OPTIONS:
            value, origin = manager.get_config_value_and_origin(key, plugin_type=kind, plugin_name=plugin)
            if origin != path or str(value).startswith("~"):
                failures.append("%s: %s %s is %r from %r: a controller play uses the passwd home" % (case["id"], plugin, key, value, origin))
        # The forced value of each ini pair for the hosts file of this case, or None for `No row`.
        forced = data["forced"][case["inventory"]]
        expected = {(row["section"], row["key"]): row["value"] for row in forced}
        # The effective file holds only forced rows and permitted rows: the folder file is a closed list (4.12).
        reader = configparser.ConfigParser(inline_comment_prefixes=(";",))
        reader.read_string(case["bytes"])
        for section in reader.sections():
            for key, _value in reader.items(section, raw=True):
                if (section, key) not in expected and (section, key) not in permitted_pairs:
                    failures.append("%s: [%s] %s is in the effective file and in no table of 4.12" % (case["id"], section, key))
        for pair in expected:
            if not owners_of(manager, plugins, {pair}):
                failures.append("%s: [%s] %s is an ini key of no option" % (case["id"], pair[0], pair[1]))
        # Each option that a forced pair names is checked once, with all its ini pairs.
        seen = set()
        for pair in expected:
            for label, entries, kind, read, _variables in owners_of(manager, plugins, {pair}):
                if label in seen:
                    continue
                seen.add(label)
                missing = [entry for entry in entries if entry not in expected]
                if missing:
                    failures.append("%s: %s has the ini keys %r that the forced table does not have" % (case["id"], label, missing))
                    continue
                values = [expected[entry] for entry in entries if expected[entry] is not None]
                if len(set(values)) > 1:
                    failures.append("%s: %s has two forced values %r" % (case["id"], label, values))
                    continue
                value, origin = read()
                checked += 1
                if not values:
                    if origin != "default":
                        failures.append("%s: %s has no row, but its origin is %r with the value %r" % (case["id"], label, origin, value))
                    continue
                if kind in ("tmppath", "tmp", "temppath"):
                    # ansible-core makes a new folder below the path: the folder of the path is the value.
                    base = ensure_type(values[0], "path", origin=path, origin_ftype="ini")
                    if origin == path and os.path.dirname(str(value)) == base:
                        continue
                want = ensure_type(values[0], kind, origin=path, origin_ftype="ini")
                if origin != path:
                    failures.append("%s: %s has the origin %r, not the effective file (value %r)" % (case["id"], label, origin, value))
                elif str(value) != str(want):
                    failures.append("%s: %s is %r, expected %r" % (case["id"], label, value, want))
    if checked < 40 * len(data["effective"]):
        failures.append("only %d options checked for %d files" % (checked, len(data["effective"])))
    print("ansible: %d options checked in %d effective files" % (checked, len(data["effective"])))
    return failures


def main(argv):
    if len(argv) < 3 or argv[1] not in ("configparser", "literal", "ansible"):
        print("use: cfg_facts.py configparser|literal|ansible <folder> [<site folder>]", file=sys.stderr)
        return 2
    mode, folder = argv[1], argv[2]
    if len(argv) > 3:
        sys.path.insert(0, argv[3])
    data = load(folder)
    failures = {"configparser": mode_configparser, "literal": mode_literal, "ansible": mode_ansible}[mode](data, folder)
    for line in failures:
        print("DIFFERENCE " + line)
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
