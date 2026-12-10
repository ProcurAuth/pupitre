# SPDX-License-Identifier: MIT OR Apache-2.0
"""The helper of the plan (10.3 to 10.9 of the Pupitre specification).

The runner starts it through sandbox-exec with the phase plan:

    <runner.ansible_python> -I -B pupitre_plan.py <run>/plan/input.json <run>/plan/out

The helper reads the copy of the volume with the loader of ansible-core. It writes one outline
(10.8) as the file out/plan.json. It never renders a template, never runs a task and never
connects to a host.

Exit codes. The code 0 is a success. The runner maps the other codes to the reasons of 10.20:

    2  helper_error         an error of the helper, or a refused action of the audit hook
    3  memory               the memory limit of 10.23 (MemoryError)
    4  limit max_bytes      an outline or a file above runner.plan.max_bytes
    5  limit max_files      more files than runner.plan.max_files
    6  limit max_steps      more steps than runner.plan.max_steps
    7  unsupported_ansible  the version of ansible-core is not in SUPPORTED_ANSIBLE (10.5)

The build puts the file plan/step_key.py in place of its marker line (build.rs). This gives the
function pupitre_step_key() of 10.9 to this program and to the callback plugin.
"""

import hashlib
import ipaddress
import json
import keyword
import os
import re
import signal
import sys
import types

# The step key of 10.9 goes here at build time (src/plan/step_key.py, build.rs).

FORMAT = 1
# The minor versions of ansible-core that the tests of this helper cover (10.5, 10.26).
SUPPORTED_ANSIBLE = ("2.19", "2.20", "2.21")

EXIT_HELPER_ERROR = 2
EXIT_MEMORY = 3
EXIT_LIMIT_BYTES = 4
EXIT_LIMIT_FILES = 5
EXIT_LIMIT_STEPS = 6
EXIT_UNSUPPORTED = 7

LIMIT_KEYS = ("max_bytes", "max_files", "max_memory", "max_steps", "max_uses_per_step")
INPUT_KEYS = ("format", "hosts", "inventory", "limits", "playbook", "values")
MAX_INPUT_BYTES = 1 << 20
MAX_HOSTS = 100000  # the most items of the member hosts of the input
OUTPUT_NAME = "plan.json"
COPY = "copy"  # the first path segment of the paths of the input: the copy of the volume (10.4)
VAULT_PREFIX = b"$ANSIBLE_VAULT"  # 2.6: the first bytes of a vault file. ansible-core tests this prefix with no ";"
MAX_TEXT = 256  # 10.8: the text of a value, in bytes
MAX_PATH_DEPTH = 8  # 10.8: the depth of the paths inside a value
MAX_NEST = 64  # the depth of the containers that the helper walks
MAX_INCLUDE_DEPTH = 16  # the depth of the includes that the helper loads
MAX_TEMPLATE_FILES = 32  # the files of the templates that one template includes
MAX_INT = 9007199254740991  # 2.4

FLAG_NAMES = (
    "check_mode_off",
    "check_mode_on",
    "dynamic",
    "facts",
    "handler",
    "ignore_errors",
    "loop",
    "never",
    "no_log",
    "notify",
    "run_once",
    "when",
)

# The names that a template reads as global names or as the variables of ansible-core, with no
# prefix "ansible_" (2.1). The helper reads what ansible-core tells (the globals of the template
# engine and the magic variables); the names below are those that ansible-core sets in code that a
# program cannot read. A test of 8.12 compares the result with the closed list of 2.1.
_RESERVED_FIXED = (
    "discovered_interpreter_python",
    "environment",
    "false",
    "group_names",
    "groups",
    "hostvars",
    "inventory_dir",
    "inventory_file",
    "inventory_hostname",
    "inventory_hostname_short",
    "item",
    "none",
    "omit",
    "play_hosts",
    "playbook_dir",
    "role_name",
    "role_names",
    "role_path",
    "role_uuid",
    "true",
    "vars",
)

_BUILTIN_PREFIXES = ("ansible.builtin.", "ansible.legacy.")
_INCLUDE_KINDS = ("import_tasks", "include_tasks", "import_role", "include_role")
_DYNAMIC_KINDS = ("include_tasks", "include_role")
_DEFAULT_FILTERS = ("default", "d")
_TEST_NAMES = ("defined", "undefined", "none")
_LOOKUP_NAMES = ("lookup", "query", "q")
_EXPRESSION_FIELDS = ("when", "changed_when", "failed_when", "until")
_FACT_ACTIONS = ("setup", "gather_facts")
_ROLE_FROM = ("tasks_from", "vars_from", "defaults_from", "handlers_from")

_MARKER = re.compile(r"\{\{|\{%")
# A template form of a `hosts:` pattern that the helper reads: one bare variable name (10.10).
_BARE_NAME = re.compile(r"\{\{\s*([A-Za-z_][A-Za-z0-9_]*)\s*\}\}")

# The audit hook (10.5 step 2).
_REFUSED_EVENTS = frozenset(
    (
        "socket.connect",
        "socket.bind",
        "socket.gethostbyaddr",
        "socket.getnameinfo",
        "subprocess.Popen",
        "os.system",
        "os.exec",
        "os.posix_spawn",
        "os.spawn",
        "os.fork",
        "os.forkpty",
        "ctypes.dlopen",
        "ctypes.dlsym",
        "ctypes.call_function",
        "ctypes.cdata",
        "ctypes.cdata/buffer",
        "ctypes.create_string_buffer",
        "ctypes.create_unicode_buffer",
        "ctypes.addressof",
        "ctypes.get_errno",
        "ctypes.set_errno",
        "ctypes.set_exception",
        "ctypes.seh_exception",
        "ctypes.string_at",
        "ctypes.wstring_at",
    )
)
# A name resolution is refused. The call with an IP address makes no request, and Ansible makes it at import.
_RESOLVE_EVENTS = frozenset(("socket.getaddrinfo", "socket.gethostbyname"))
# Events whose first argument (and the second one, for these) is a path that must be in the plan folder.
_WRITE_EVENTS = {
    "os.mkdir": (0,),
    "os.rmdir": (0,),
    "os.remove": (0,),
    "os.rename": (0, 1),
    "os.chmod": (0,),
    "os.chown": (0,),
    "os.truncate": (0,),
    "os.symlink": (1,),
    "os.link": (0, 1),
    "os.utime": (0,),
}
_WRITE_FLAGS = os.O_WRONLY | os.O_RDWR | os.O_CREAT | os.O_TRUNC | os.O_APPEND


class HelperExit(BaseException):
    """Ends the helper with an exit code. It is not an Exception, so the code of Ansible cannot catch it."""

    def __init__(self, code, message):
        super().__init__(message)
        self.code = code
        self.message = message


class State:
    """The state that the audit hook shares with the rest of the helper."""

    plan_dir = None
    armed = False  # the refusals of the network, of the programs and of ctypes start when Ansible is imported
    reads = None  # None: no record. A set: the files that the hook saw open for reading.
    roots = ()
    max_files = 0
    violations = []


def _plain(text):
    """Give an exact str with the same characters (the tagged strings of Ansible are subclasses)."""
    return "".join((text,))


def _inside(path, folder):
    try:
        real = os.path.realpath(os.fsdecode(path))
    except (TypeError, ValueError):
        return True  # a file descriptor: not a path
    if real == os.devnull:
        return True
    return real == folder or real.startswith(folder + os.sep)


def _audit(event, args):
    """The audit hook of 10.5 step 2. It refuses the actions of 10.5, and it records the files that are read."""
    if State.armed and (event in _REFUSED_EVENTS or (event == "import" and args and args[0] == "ctypes")):
        State.violations.append(event)
        raise RuntimeError("pupitre_plan: the audit hook refuses " + event)
    if event in _RESOLVE_EVENTS and State.armed:
        host = args[0] if args else None
        if isinstance(host, bytes):
            host = host.decode("ascii", "replace")
        try:
            ipaddress.ip_address(host)
        except (TypeError, ValueError):
            State.violations.append(event)
            raise RuntimeError("pupitre_plan: the audit hook refuses a name resolution") from None
        return
    if event == "open":
        path, _, flags = args
        if not isinstance(path, (str, bytes, os.PathLike)):
            return
        if flags is not None and flags & _WRITE_FLAGS:
            if not _inside(path, State.plan_dir):
                State.violations.append("open " + os.fsdecode(path))
                raise RuntimeError("pupitre_plan: the audit hook refuses a write outside the plan folder")
        elif State.reads is not None:
            real = os.path.realpath(os.fsdecode(path))
            if any(real.startswith(root + os.sep) for root in State.roots) and os.path.isfile(real):
                State.reads.add(real)
                if len(State.reads) > State.max_files:
                    raise HelperExit(EXIT_LIMIT_FILES, "limit runner.plan.max_files")
        return
    indexes = _WRITE_EVENTS.get(event)
    if indexes is not None:
        for index in indexes:
            if index < len(args) and isinstance(args[index], (str, bytes, os.PathLike)):
                if not _inside(args[index], State.plan_dir):
                    State.violations.append(event)
                    raise RuntimeError("pupitre_plan: the audit hook refuses " + event + " outside the plan folder")


def _set_limits(limits):
    """Set RLIMIT_AS and RLIMIT_FSIZE, soft and hard, before Ansible is imported (10.5 step 1)."""
    import resource

    resource.setrlimit(resource.RLIMIT_AS, (limits["max_memory"], limits["max_memory"]))
    resource.setrlimit(resource.RLIMIT_FSIZE, (limits["max_bytes"], limits["max_bytes"]))
    signal.signal(signal.SIGXFSZ, signal.SIG_IGN)  # a write above the limit gives EFBIG, not a signal


# ---------------------------------------------------------------------------------------------
# The canonical form (2.4)


def _canonical_string(text, out):
    out.append('"')
    for char in text:
        code = ord(char)
        if char == '"':
            out.append('\\"')
        elif char == "\\":
            out.append("\\\\")
        elif char == "\b":
            out.append("\\b")
        elif char == "\f":
            out.append("\\f")
        elif char == "\n":
            out.append("\\n")
        elif char == "\r":
            out.append("\\r")
        elif char == "\t":
            out.append("\\t")
        elif code < 0x20:
            out.append("\\u%04x" % code)
        else:
            out.append(char)
    out.append('"')


def _canonical_value(value, depth, out):
    if depth > 16:
        raise ValueError("the canonical form has a depth above 16")
    if value is True:
        out.append("true")
    elif value is False:
        out.append("false")
    elif isinstance(value, int):
        if not 0 <= value <= MAX_INT:
            raise ValueError("an integer is out of range")
        out.append(str(int(value)))
    elif isinstance(value, str):
        _canonical_string(_plain(value), out)
    elif isinstance(value, dict):
        if not value:
            out.append("{}")
            return
        pad = "  " * (depth + 1)
        out.append("{\n")
        items = sorted(value.items(), key=lambda item: item[0].encode("utf-8"))
        for number, (name, member) in enumerate(items):
            out.append(pad)
            _canonical_string(_plain(name), out)
            out.append(": ")
            _canonical_value(member, depth + 1, out)
            out.append(",\n" if number + 1 < len(items) else "\n")
        out.append("  " * depth + "}")
    elif isinstance(value, (list, tuple)):
        if not value:
            out.append("[]")
            return
        pad = "  " * (depth + 1)
        out.append("[\n")
        for number, item in enumerate(value):
            out.append(pad)
            _canonical_value(item, depth + 1, out)
            out.append(",\n" if number + 1 < len(value) else "\n")
        out.append("  " * depth + "]")
    else:
        raise ValueError("a value of the type " + type(value).__name__ + " has no canonical form")


def canonical_bytes(value):
    """Give the bytes of the canonical form of 2.4: UTF-8, members in byte order, one line end at the end."""
    out = []
    _canonical_value(value, 0, out)
    out.append("\n")
    return "".join(out).encode("utf-8")


# ---------------------------------------------------------------------------------------------
# The input


def _no_duplicates(pairs):
    names = [name for name, _ in pairs]
    if len(set(names)) != len(names):
        raise ValueError("the input holds a duplicate name")
    return dict(pairs)


def _is_value(value, depth=0):
    """True for a typed value of the member values (10.4): a text, an integer, a boolean, or a list or a mapping of these."""
    if depth > 16:
        return False
    if isinstance(value, (str, bool)) or type(value) is int:
        return True
    if isinstance(value, list):
        return all(_is_value(item, depth + 1) for item in value)
    if isinstance(value, dict):
        return all(isinstance(key, str) and _is_value(item, depth + 1) for key, item in value.items())
    return False


def _input_path(text, name):
    """Check a path of the input (10.4): relative to the run folder, with the first segment COPY, no dot segment."""
    if not isinstance(text, str) or not text or os.path.isabs(text) or "\0" in text:
        raise ValueError("the member " + name + " must be a relative path")
    parts = text.split("/")
    if parts[0] != COPY or len(parts) < 2 or any(part in ("", ".", "..") for part in parts):
        raise ValueError("the member " + name + " must be a path below " + COPY + "/")
    return text


def read_input(path):
    """Read and check input.json (10.4). The input is a closed schema."""
    with open(path, "rb") as handle:
        raw = handle.read(MAX_INPUT_BYTES + 1)
    if len(raw) > MAX_INPUT_BYTES:
        raise ValueError("the input is too long")
    data = json.loads(raw.decode("utf-8"), object_pairs_hook=_no_duplicates)
    if not isinstance(data, dict) or set(data) != set(INPUT_KEYS):
        raise ValueError("the input must hold exactly the members " + ", ".join(INPUT_KEYS))
    if data["format"] != FORMAT or type(data["format"]) is not int:
        raise ValueError("the input has an unknown format")
    limits = data["limits"]
    if not isinstance(limits, dict) or set(limits) != set(LIMIT_KEYS):
        raise ValueError("the member limits must hold exactly " + ", ".join(LIMIT_KEYS))
    for key in LIMIT_KEYS:
        if type(limits[key]) is not int or limits[key] < 1:
            raise ValueError("the limit " + key + " must be an integer of 1 or more")
    hosts = data["hosts"]
    if not isinstance(hosts, list) or len(hosts) > MAX_HOSTS or not all(isinstance(h, str) and h for h in hosts):
        raise ValueError("the member hosts must be a list of texts")
    values = data["values"]
    if not isinstance(values, dict) or not all(isinstance(k, str) for k in values) or not _is_value(values):
        raise ValueError("the member values must be a mapping of typed values")
    _input_path(data["inventory"], "inventory")
    _input_path(data["playbook"], "playbook")
    return data


# ---------------------------------------------------------------------------------------------
# The analysis of a template (10.6)


def _unknown(reason, **extra):
    """One entry of a member unknown (10.7): the member reason and optional details."""
    entry = {"reason": reason}
    for name, value in extra.items():
        if value is not None:
            entry[name] = value
    return entry


def _entry_key(entry):
    return json.dumps(entry, sort_keys=True)


def _unique(entries):
    """Give the entries with no duplicate, in a fixed order."""
    return sorted({_entry_key(entry): entry for entry in entries}.values(), key=_entry_key)


class Use:
    """One read of a variable (10.6)."""

    __slots__ = ("name", "path", "open", "host", "guarded", "fields")

    def __init__(self, name, path, open_=False, host=None, guarded=False):
        self.name = name
        self.path = tuple(path)
        self.open = open_
        self.host = host
        self.guarded = guarded
        self.fields = set()

    def identity(self):
        return (self.name, self.path, self.open, self.host)


class Analysis:
    """The result of the analysis of some texts: the uses and the reasons that apply."""

    def __init__(self):
        self.uses = {}
        self.unknown = []
        self.includes = []  # the constant names of the includes: (kind, name)

    def add(self, use, field):
        known = self.uses.get(use.identity())
        if known is None:
            known = self.uses[use.identity()] = use
            known.guarded = use.guarded
        else:
            known.guarded = known.guarded and use.guarded  # one unguarded read is enough
        if field:
            known.fields.add(field)

    def merge(self, other, field):
        for use in other.uses.values():
            self.add(use, field)
        self.unknown.extend(other.unknown)
        self.includes.extend(other.includes)


def is_vault_handle(handle):
    """True when ansible-core reads the open file as a vault file (2.6): it starts with the prefix and the whole file is ASCII."""
    chunk = handle.read(65536)
    if not chunk.startswith(VAULT_PREFIX):
        return False
    while chunk:
        if not chunk.isascii():
            return False
        chunk = handle.read(65536)
    return True


class Templates:
    """Parse the text of a template with the parser of Jinja2 only, and read the uses (10.5, 10.6).

    The parser never renders a text. The environment holds no filter and no test: the parser does not
    need them, and the helper never calls one.
    """

    def __init__(self):
        import jinja2

        self.nodes = jinja2.nodes
        self.environment = jinja2.Environment(extensions=["jinja2.ext.do", "jinja2.ext.loopcontrols"])
        self._cache = {}

    def _tree(self, text, expression):
        source = "{% if (" + text + ") %}{% endif %}" if expression else text
        return self.environment.parse(source)

    def analyse(self, text, expression=False, tested=frozenset()):
        """Give the Analysis of one text. A text of a bare expression has no marker."""
        text = _plain(text)
        expression = expression and not _MARKER.search(text)
        key = (text, expression, tested)
        cached = self._cache.get(key)
        if cached is not None:
            return cached
        result = Analysis()
        if not expression and not _MARKER.search(text):
            self._cache[key] = result
            return result
        try:
            tree = self._tree(text, expression)
        except Exception as error:  # a syntax error of Jinja2
            result.unknown.append(_unknown("load_error", **{"class": type(error).__name__}))
            self._cache[key] = result
            return result
        walker = _Walker(self.nodes, result, tested | frozenset(self.tests(tree)))
        walker.visit(tree, _Scope(None))
        self._cache[key] = result
        return result

    def tests(self, tree):
        """Give the (name, path) pairs that the text tests with "is defined", "is undefined" or "is none"."""
        found = []
        nodes = self.nodes
        for node in tree.find_all(nodes.Test):
            if node.name in _TEST_NAMES and node.node is not None:
                chain = _chain(nodes, node.node)
                if chain is not None and chain[0] is not None:
                    found.append((chain[0], tuple(chain[1])))
        return found

    def tested(self, text, expression=True):
        """Give the pairs that a condition tests (the guard of 10.6 for the other fields of a step)."""
        text = _plain(text)
        expression = expression and not _MARKER.search(text)
        if not expression and not _MARKER.search(text):
            return []
        try:
            return self.tests(self._tree(text, expression))
        except Exception:
            return []


class _Scope:
    def __init__(self, parent):
        self.parent = parent
        self.names = set()

    def declared(self, name):
        scope = self
        while scope is not None:
            if name in scope.names:
                return True
            scope = scope.parent
        return False


def _chain(nodes, node):
    """Read a chain of attributes and subscripts. Give (root name, items) or None.

    An item is (key, node) where key is a constant text or integer, or None for a key that is not
    a constant.
    """
    items = []
    while True:
        if isinstance(node, nodes.Getattr):
            items.append((node.attr, node))
            node = node.node
        elif isinstance(node, nodes.Getitem):
            arg = node.arg
            if isinstance(arg, nodes.Const) and isinstance(arg.value, (str, int)) and not isinstance(arg.value, bool):
                items.append((arg.value, node))
            else:
                items.append((None, node))
            node = node.node
        elif isinstance(node, nodes.Name):
            items.reverse()
            return node.name, items
        else:
            return None


class _Walker:
    """Read the uses of one tree. The scopes follow the rule of jinja2.meta.find_undeclared_variables."""

    def __init__(self, nodes, result, tested):
        self.nodes = nodes
        self.result = result
        self.tested = tested

    def guarded(self, name, path):
        return any(name == n and tuple(path[: len(p)]) == p for n, p in self.tested)

    def declare(self, target, scope):
        nodes = self.nodes
        if isinstance(target, nodes.Name):
            scope.names.add(target.name)
        elif isinstance(target, (nodes.Tuple, nodes.List)):
            for item in target.items:
                self.declare(item, scope)
        elif isinstance(target, nodes.NSRef):
            pass

    def use(self, name, path, open_=False, host=None, guarded=False):
        self.result.add(Use(name, path, open_, host, guarded or self.guarded(name, path)), None)

    def visit_all(self, items, scope):
        for item in items:
            self.visit(item, scope)

    def visit(self, node, scope, guarded=False):
        nodes = self.nodes
        if node is None:
            return
        if isinstance(node, (nodes.Name, nodes.Getattr, nodes.Getitem)):
            self.visit_chain(node, scope, guarded)
        elif isinstance(node, nodes.Call):
            self.visit_call(node, scope)
        elif isinstance(node, nodes.Filter):
            is_default = node.name in _DEFAULT_FILTERS
            if node.node is not None:
                self.visit(node.node, scope, guarded or is_default)
            self.visit_all(node.args, scope)
            self.visit_all(node.kwargs, scope)
            if node.dyn_args is not None:
                self.visit(node.dyn_args, scope)
            if node.dyn_kwargs is not None:
                self.visit(node.dyn_kwargs, scope)
        elif isinstance(node, nodes.Test):
            # A test "is defined" reads the name, and it never fails on an undefined name.
            self.visit(node.node, scope, guarded or node.name in _TEST_NAMES)
            self.visit_all(node.args, scope)
            self.visit_all(node.kwargs, scope)
        elif isinstance(node, nodes.Assign):
            self.visit(node.node, scope)
            self.declare(node.target, scope)
        elif isinstance(node, nodes.AssignBlock):
            self.visit(node.filter, scope)
            self.visit_all(node.body, _child(scope))
            self.declare(node.target, scope)
        elif isinstance(node, nodes.For):
            self.visit(node.iter, scope)
            inner = _child(scope)
            self.declare(node.target, inner)
            inner.names.add("loop")
            self.visit(node.test, inner)
            self.visit_all(node.body, inner)
            self.visit_all(node.else_, _child(scope))
        elif isinstance(node, nodes.Macro):
            self.visit_all(node.defaults, scope)
            inner = _child(scope)
            for arg in node.args:
                inner.names.add(arg.name)
            for name in ("caller", "varargs", "kwargs"):
                inner.names.add(name)
            self.visit_all(node.body, inner)
            scope.names.add(node.name)
        elif isinstance(node, nodes.CallBlock):
            self.visit(node.call, scope)
            self.visit_all(node.defaults, scope)
            inner = _child(scope)
            for arg in node.args:
                inner.names.add(arg.name)
            self.visit_all(node.body, inner)
        elif isinstance(node, nodes.With):
            self.visit_all(node.values, scope)
            inner = _child(scope)
            for target in node.targets:
                self.declare(target, inner)
            self.visit_all(node.body, inner)
        elif isinstance(node, (nodes.Scope, nodes.ScopedEvalContextModifier)):
            self.visit_all(node.iter_child_nodes(), _child(scope))
        elif isinstance(node, (nodes.Include, nodes.Import, nodes.FromImport, nodes.Extends)):
            self.visit_include(node, scope)
        else:
            for child in node.iter_child_nodes():
                self.visit(child, scope)

    def visit_include(self, node, scope):
        nodes = self.nodes
        kind = {
            nodes.Include: "include",
            nodes.Import: "import",
            nodes.FromImport: "import",
            nodes.Extends: "extends",
        }[type(node)]
        target = node.template
        if isinstance(target, nodes.Const) and isinstance(target.value, str):
            self.result.includes.append((kind, target.value))
        else:
            self.result.unknown.append(_unknown("indirect"))
            self.visit(target, scope)
        if isinstance(node, nodes.Import):
            scope.names.add(node.target)
        elif isinstance(node, nodes.FromImport):
            for name in node.names:
                scope.names.add(name[1] if isinstance(name, tuple) else name)

    def visit_call(self, node, scope):
        nodes = self.nodes
        head = node.node
        if isinstance(head, nodes.Name) and head.name in _LOOKUP_NAMES and not scope.declared(head.name):
            self.visit_lookup(node, scope)
            return
        self.visit(head, scope)
        self.visit_all(node.args, scope)
        self.visit_all(node.kwargs, scope)
        if node.dyn_args is not None:
            self.visit(node.dyn_args, scope)
        if node.dyn_kwargs is not None:
            self.visit(node.dyn_kwargs, scope)

    def visit_lookup(self, node, scope):
        nodes = self.nodes
        args = list(node.args)
        first = args[0] if args else None
        plugin = first.value if isinstance(first, nodes.Const) and isinstance(first.value, str) else None
        if plugin == "vars":
            second = args[1] if len(args) > 1 else None
            has_default = any(pair.key == "default" for pair in node.kwargs)
            if isinstance(second, nodes.Const) and isinstance(second.value, str):
                self.use(second.value, (), guarded=has_default)
            else:
                self.result.unknown.append(_unknown("indirect"))
                self.visit(second, scope)
            self.visit_all(args[2:], scope)
        else:
            self.result.unknown.append(_unknown("lookup", plugin=plugin))
            self.visit_all(args if plugin is not None else args, scope)
        self.visit_all(node.kwargs, scope)
        if node.dyn_args is not None:
            self.visit(node.dyn_args, scope)
        if node.dyn_kwargs is not None:
            self.visit(node.dyn_kwargs, scope)

    def visit_chain(self, node, scope, guarded):
        nodes = self.nodes
        parsed = _chain(nodes, node)
        if parsed is None:
            # A chain on a call, a filter or a constant: read the inner expression.
            for child in node.iter_child_nodes():
                self.visit(child, scope)
            return
        name, items = parsed
        # The subscripts that are not constants hold uses of their own.
        for key, item in items:
            if key is None and isinstance(item, nodes.Getitem):
                self.visit(item.arg, scope)
        if scope.declared(name):
            return
        keys = [key for key, _ in items]
        if name in ("hostvars", "vars"):
            self.visit_magic(name, items, keys, scope, guarded)
            return
        path = []
        open_ = False
        for number, (key, item) in enumerate(items):
            if key is None:
                if (
                    name == "pupitre_secret_files"
                    and number == 0
                    and isinstance(item.arg, nodes.Name)
                    and item.arg.name == "pupitre_unit"
                ):
                    path.append("$unit")  # the unit of the run: the use is exact (10.6)
                    continue
                open_ = True
                break
            path.append(key)
        self.use(name, path, open_=open_, guarded=guarded)

    def visit_magic(self, name, items, keys, scope, guarded):
        """Read hostvars[...] and vars[...] (10.6)."""
        nodes = self.nodes
        index = 0
        host = None
        if name == "hostvars":
            if not items:
                self.result.unknown.append(_unknown("indirect"))
                return
            key, item = items[0]
            if key is None:
                arg = item.arg if isinstance(item, nodes.Getitem) else None
                if not (isinstance(arg, nodes.Name) and arg.name == "inventory_hostname"):
                    self.result.unknown.append(_unknown("indirect"))
                    return
            elif isinstance(key, str):
                host = key
            else:
                self.result.unknown.append(_unknown("indirect"))
                return
            index = 1
        if index >= len(items) or items[index][0] is None or not isinstance(items[index][0], str):
            self.result.unknown.append(_unknown("indirect"))
            return
        variable = items[index][0]
        path = []
        open_ = False
        for key, _ in items[index + 1 :]:
            if key is None:
                open_ = True
                break
            path.append(key)
        self.use(variable, path, open_=open_, host=host, guarded=guarded)


def _child(scope):
    return _Scope(scope)


# ---------------------------------------------------------------------------------------------
# The values of the code (10.8)


class Values:
    """Classify the values of the variables that the code defines (10.8)."""

    def __init__(self, templates):
        self.templates = templates
        try:
            from ansible.parsing.vault import EncryptedString

            self.encrypted = EncryptedString
        except ImportError:
            self.encrypted = None

    def text_of(self, value):
        if value is True:
            return "true"
        if value is False:
            return "false"
        return _plain(str(value))

    def paths(self, value, prefix, found, depth):
        """Collect the paths of the names inside a mapping, to the depth of 8. A list adds no name."""
        if depth > MAX_NEST:
            return
        if isinstance(value, dict):
            for key, member in value.items():
                path = prefix + (_plain(str(key)),)
                if len(path) <= MAX_PATH_DEPTH:
                    found.add(path)
                    self.paths(member, path, found, depth + 1)
        elif isinstance(value, (list, tuple)):
            for member in value:
                self.paths(member, prefix, found, depth + 1)

    def describe(self, value):
        """Give the member value of a variable of a set: kind and the optional members."""
        if self.encrypted is not None and isinstance(value, self.encrypted):
            return {"kind": "encrypted"}
        if value is None:
            return {"kind": "null", "text": "null"}
        if isinstance(value, bool):
            return {"kind": "boolean", "text": self.text_of(value)}
        if isinstance(value, int):
            return self.scalar("integer", value)
        if isinstance(value, float):
            return self.scalar("float", value)
        if isinstance(value, str):
            text = _plain(value)
            if _MARKER.search(text):
                result = {"kind": "template"}
                if len(text.encode("utf-8")) <= MAX_TEXT:
                    result["text"] = text
                analysis = self.templates.analyse(text)
                uses = [_use_object(use, ()) for use in analysis.uses.values()]
                if uses:
                    result["uses"] = sorted(uses, key=_entry_key)
                return result
            return self.scalar("text", text)
        if isinstance(value, dict):
            return self.container("object", value)
        if isinstance(value, (list, tuple)):
            return self.container("list", value)
        return {"kind": "text", "text": _plain(str(value))[:MAX_TEXT]}

    def scalar(self, kind, value):
        text = self.text_of(value)
        result = {"kind": kind}
        if len(text.encode("utf-8")) <= MAX_TEXT:
            result["text"] = text
        return result

    def container(self, kind, value):
        found = set()
        self.paths(value, (), found, 0)
        result = {"kind": kind}
        if found:
            result["paths"] = [list(path) for path in sorted(found, key=lambda p: [s.encode("utf-8") for s in p])]
        return result


def _use_object(use, extra_fields):
    """Make the member of a use (10.6): name, optional path, fields, optional open, guarded and host."""
    result = {"name": use.name}
    if use.path:
        result["path"] = list(use.path)
    fields = sorted(set(use.fields) | set(extra_fields))
    if fields:
        result["fields"] = fields
    if use.open:
        result["open"] = True
    if use.guarded:
        result["guarded"] = True
    if use.host is not None:
        result["host"] = use.host
    return result


# ---------------------------------------------------------------------------------------------
# The outline of one playbook


class Outline:
    """Read one playbook with the loader of Ansible and make its outline (10.5, 10.8)."""

    def __init__(self, ansible, templates, limits, root, playbook_path, reserved, inventory=None, values=None):
        self.a = ansible
        self.templates = templates
        self.values = Values(templates)
        self.limits = limits
        self.root = root  # the real path of the copy of the volume (10.4)
        self.path = os.path.abspath(playbook_path)
        self.dir = os.path.dirname(self.path)
        self.playbook = self.relative(self.path)
        self.reserved = reserved
        self.inventory = inventory
        self.input_values = values or {}
        self.sets = []
        self.set_ids = {}
        self.steps = 0
        self.keys = {}
        self.keyless = []  # the places of the tasks of the play with no step key (10.9)
        self.unknown = False

    # -- places

    def relative(self, path, play=None):
        """Give the path form of 10.8 for an absolute path: relative to the root of the volume, with "/".

        A path outside the copy has no form (None). The outline holds no absolute path.
        """
        if not path:
            return None
        full = os.path.normpath(os.path.abspath(str(path)))
        if not full.startswith(self.root + os.sep):
            return None
        return full[len(self.root) + 1 :].replace(os.sep, "/")

    def place(self, item, play):
        """Give (path form, line) of a playbook object, or (None, None)."""
        origin = getattr(item, "_origin", None)
        path = getattr(origin, "path", None)
        if not path:
            return None, None
        return self.relative(path, play), int(getattr(origin, "line_num", None) or 1)

    def error_place(self, error, play):
        """Give the (file, line) that an error of Ansible names, when it names one."""
        obj = getattr(error, "obj", None)
        origin = self.a.Origin.get_tag(obj) if obj is not None else None
        if origin is None or not getattr(origin, "path", None):
            return None, None
        form = self.relative(origin.path, play)
        if form is None:
            return None, None
        return form, int(origin.line_num or 1)

    def load_error(self, error, play):
        file, line = self.error_place(error, play)
        return _unknown("load_error", **{"class": type(error).__name__, "file": file, "line": line})

    # -- sets of variables

    def make_set(self, source, path, role, mapping, play, inline=False):
        """Add a set of variables, and give its id. A set with no variable has no id (None).

        A set of a file is made one time for each file and role. A set of a place in the code (inline)
        is made one time for each object that holds it.
        """
        if not isinstance(mapping, dict) or not mapping:
            return None
        form = self.relative(path, play) if path else None
        if form is None:
            return None
        identity = (source, form, role, id(mapping) if inline else None)
        known = self.set_ids.get(identity)
        if known is not None:
            return known
        variables = []
        for name, value in mapping.items():
            origin = self.a.Origin.get_tag(name)
            line = int(getattr(origin, "line_num", None) or 1) if origin is not None else 1
            variables.append({"line": line, "name": _plain(str(name)), "value": self.values.describe(value)})
        variables.sort(key=lambda item: (item["line"], item["name"].encode("utf-8")))
        entry = {"file": form, "id": len(self.sets) + 1, "source": source, "variables": variables}
        if role:
            entry["role"] = role
        self.sets.append(entry)
        self.set_ids[identity] = entry["id"]
        return entry["id"]

    def is_vault_file(self, path):
        """True when the file is a vault file (2.6): it starts with the vault prefix and holds only ASCII. The helper never decrypts it."""
        try:
            with open(path, "rb") as handle:
                return is_vault_handle(handle)
        except OSError:
            return False

    def is_vault_error(self, error):
        """True when an error of Ansible comes from a vault text that it cannot open (10.5 step 6)."""
        link, depth = error, 0
        while link is not None and depth < MAX_NEST:
            if any("Vault" in cls.__name__ for cls in type(link).__mro__):
                return True
            link = link.__cause__ or link.__context__
            depth += 1
        return False

    def error_entry(self, error, play):
        """Give the entry of a member unknown for an error of Ansible: `encrypted` for a vault text, else `load_error`."""
        if self.is_vault_error(error):
            file, line = self.error_place(error, play)
            return _unknown("encrypted", file=file, line=line)
        return self.load_error(error, play)

    def make_sets_of_files(self, source, files, role, play, notes):
        """Make a set for each variable file that Ansible loads: the files are read with the loader.

        A vault file is never read: it gives the entry `encrypted`. A file that the loader refuses gives the
        entry `load_error`. Both go to the list `notes`: the helper drops nothing in silence.
        """
        ids = []
        for path in files:
            if self.is_vault_file(path):
                notes.append(_unknown("encrypted", file=self.relative(path, play)))
                continue
            try:
                data = self.a.loader.load_from_file(path)
            except Exception as error:
                if isinstance(error, MemoryError):
                    raise
                entry = self.error_entry(error, play)
                if entry.get("file") is None:
                    entry = _unknown(entry["reason"], file=self.relative(path, play), **{"class": entry.get("class")})
                notes.append(entry)
                continue
            ident = self.make_set(source, path, role, data, play)
            if ident is not None:
                ids.append(ident)
        return ids

    def role_sets(self, role, play, cache, notes):
        """Give the ids of the sets of a role: the defaults, the variables and the parameters."""
        key = id(role)
        if key in cache:
            return cache[key]
        name = _plain(str(role.get_name()))
        ids = []
        role_path = role._role_path
        for folder, source in (("defaults", "role_default"), ("vars", "role_vars")):
            main = (role._from_files or {}).get(folder, "main")
            try:
                files = self.a.loader.find_vars_files(os.path.join(role_path, folder), main)
            except Exception as error:
                if isinstance(error, MemoryError):
                    raise
                files = []
            ids.extend(self.make_sets_of_files(source, files, name, play, notes))
        # The parameters of a role of the list "roles" of the play, or of a dependency (10.10). The
        # parameters of import_role and include_role are the vars of that task (own_sets).
        if not getattr(role, "from_include", False):
            params = dict(role._role_params or {})
            if isinstance(role.vars, dict):
                params.update(role.vars)
            parents = getattr(role, "_parents", None) or []
            if parents:
                path = os.path.join(parents[0]._role_path, "meta", "main.yml")
            else:
                path = getattr(getattr(play, "_origin", None), "path", None)
            ident = self.make_set("role_param", path, name, params, play, inline=True)
            if ident is not None:
                ids.append(ident)
        cache[key] = ids
        return ids

    # -- steps

    def action_of(self, task):
        action = _plain(str(task.action))
        resolved = getattr(task, "resolved_action", None)
        if isinstance(resolved, str) and "." in resolved:
            return _plain(resolved)
        if "." not in action:
            return "ansible.builtin." + action if action in self.a.builtin_names else action
        return action

    def short(self, action):
        for prefix in _BUILTIN_PREFIXES:
            if action.startswith(prefix):
                return action[len(prefix) :]
        return action

    def count_step(self):
        self.steps += 1
        if self.steps > self.limits["max_steps"]:
            raise HelperExit(EXIT_LIMIT_STEPS, "limit runner.plan.max_steps")

    def flags_of(self, task, action, handler, dynamic):
        flags = set()
        if handler:
            flags.add("handler")
        if dynamic:
            flags.add("dynamic")
        if task.when:
            flags.add("when")
        if task.loop or getattr(task, "loop_with", None):
            flags.add("loop")
        if task.run_once:
            flags.add("run_once")
        if task.ignore_errors:
            flags.add("ignore_errors")
        if task.no_log:
            flags.add("no_log")
        if task.notify:
            flags.add("notify")
        if task.check_mode is True:
            flags.add("check_mode_on")
        elif task.check_mode is False:
            flags.add("check_mode_off")
        if "never" in (task.tags or []):
            flags.add("never")
        if self.short(action) in _FACT_ACTIONS:
            flags.add("facts")
        return sorted(flags)

    def fields_of(self, task):
        """Give the (field, value, bare expression) triples that a step reads (10.6)."""
        fields = [("args", task.args, False)]
        loop_with = getattr(task, "loop_with", None)
        if task.loop:
            fields.append(("with_" + _plain(str(loop_with)) if loop_with else "loop", task.loop, False))
        for field in ("name", "delegate_to", "become_user", "notify", "environment", "vars"):
            fields.append((field, getattr(task, field, None), False))
        for field in _EXPRESSION_FIELDS:
            fields.append((field, getattr(task, field, None), True))
        control = getattr(task, "loop_control", None)
        if control is not None:
            for attribute in ("label", "loop_var", "index_var", "pause", "extended"):
                fields.append(("loop_control", getattr(control, attribute, None), False))
        return fields

    def texts(self, value, depth=0):
        """Yield each text of a value, at each depth, with the names of the mappings (10.6)."""
        if depth > MAX_NEST:
            raise ValueError("a value is nested too deep")
        if isinstance(value, str):
            yield value
        elif isinstance(value, dict):
            for key, member in value.items():
                if isinstance(key, str):
                    yield key
                yield from self.texts(member, depth + 1)
        elif isinstance(value, (list, tuple)):
            for member in value:
                yield from self.texts(member, depth + 1)

    def analyse_fields(self, task, extra_tested=frozenset()):
        """Read the uses of the fields of a task. Give an Analysis."""
        fields = self.fields_of(task)
        tested = set(extra_tested)
        for field, value, bare in fields:
            if field in _EXPRESSION_FIELDS or field == "when":
                for text in self.texts(value):
                    tested.update(self.templates.tested(text, expression=True))
        tested = frozenset(tested)
        result = Analysis()
        for field, value, bare in fields:
            for text in self.texts(value):
                result.merge(self.templates.analyse(text, expression=bare, tested=tested), field)
        return result

    def template_file(self, task, action, play, search):
        """Find and read the template file of a step of ansible.builtin.template (10.5 step 6)."""
        src = task.args.get("src")
        if not isinstance(src, str):
            return None, [_unknown("load_error", **{"class": "template_src"})]
        text = _plain(src)
        if _MARKER.search(text):
            return None, [_unknown("load_error", **{"class": "template_src"})]  # the rules A8 and A9 refuse it
        try:
            path = self.a.loader.path_dwim_relative_stack(search, "templates", text)
        except Exception as error:
            if isinstance(error, MemoryError):
                raise
            return None, [_unknown("load_error", **{"class": type(error).__name__})]
        return self.read_template(path, play, 0, set())

    def read_template(self, path, play, depth, seen):
        """Read a template file, and each file that it includes with a constant name (10.5 step 6)."""
        if path in seen or depth > MAX_INCLUDE_DEPTH or len(seen) >= MAX_TEMPLATE_FILES:
            return Analysis(), [_unknown("load_error", **{"class": "include_depth"})]
        seen.add(path)
        if self.relative(path, play) is None or not os.path.isfile(path):
            return None, [_unknown("load_error", **{"class": "template_src"})]
        if self.is_vault_file(path):
            return None, [_unknown("encrypted", file=self.relative(path, play))]
        with open(path, "rb") as handle:
            raw = handle.read(self.limits["max_bytes"] + 1)
        if len(raw) > self.limits["max_bytes"]:
            raise HelperExit(EXIT_LIMIT_BYTES, "limit runner.plan.max_bytes")
        text = raw.decode("utf-8", "replace")
        result = Analysis()
        unknown = []
        analysis = self.templates.analyse(text if _MARKER.search(text) else "", tested=frozenset())
        # A template file is a text: each name in it is a use with the field "template".
        parsed = self.templates.analyse(text, tested=frozenset())
        result.merge(parsed if _MARKER.search(text) else analysis, "template")
        for kind, name in list(result.includes):
            if kind == "extends":
                continue
            search = [os.path.dirname(path), self.dir]
            try:
                inner = self.a.loader.path_dwim_relative_stack(search, "templates", name)
            except Exception:
                unknown.append(_unknown("load_error", **{"class": "template_src"}))
                continue
            if self.relative(inner, play) is None:
                unknown.append(_unknown("load_error", **{"class": "template_src"}))
                continue
            sub, sub_unknown = self.read_template(inner, play, depth + 1, seen)
            unknown.extend(sub_unknown)
            if sub is not None:
                result.merge(sub, "template")
        return result, unknown

    def defines_of(self, task, action, analysis):
        defines = []
        if task.register:
            # ansible-core 2.21 gives a mapping from the name to its source; earlier versions give the name.
            registered = list(task.register) if isinstance(task.register, dict) else [task.register]
            for name in registered:
                defines.append({"how": "register", "name": _plain(str(name))})
        unknown = []
        if self.short(action) == "set_fact":
            for key in task.args:
                name = _plain(str(key))
                if name == "cacheable":
                    continue
                if _MARKER.search(name):
                    unknown.append(_unknown("templated_fact"))
                else:
                    defines.append({"how": "set_fact", "name": name})
        if task.loop or getattr(task, "loop_with", None):
            control = getattr(task, "loop_control", None)
            name = getattr(control, "loop_var", None) if control is not None else None
            defines.append({"how": "loop_var", "name": _plain(str(name)) if name else "item"})
        defines.sort(key=lambda item: (item["how"], item["name"].encode("utf-8")))
        return defines, unknown

    def include_of(self, task, action, kind):
        """Give the member include of an import or an include, and the reasons that apply."""
        if kind in ("import_role", "include_role"):
            target = getattr(task, "_role_name", None) or task.args.get("name") or task.args.get("role")
        else:
            target = task.args.get("_raw_params") or task.args.get("file")
        if not isinstance(target, str) or _MARKER.search(target):
            return None, [_unknown("load_error", **{"class": "template_at_load"})]
        return {"kind": kind, "target": _plain(target)}, []

    def make_step(self, task, play, number, scope, handler, dynamic_context, loop_names):
        """Make the step of a task. Give the dictionary of the step, or None for a task that has no key.

        `loop_names` are the loop variables of the includes in a loop that loaded the task: the step runs at each item
        with these names (10.10, source `loop`), so they are in its member `defines` with `how` equal to `loop_var`.
        """
        action = self.action_of(task)
        kind = self.short(action) if self.short(action) in _INCLUDE_KINDS else None
        key = self.a.step_key(task)
        file, line = self.place(task, play)
        if file is None:
            return None  # a task that Ansible makes by itself has no place in the code and no step
        if key is None:
            # The place is in the code, but the function of 10.9 gives no key: the helper never drops a step in silence.
            self.keyless.append((file, line))
            return None
        self.count_step()
        dynamic = dynamic_context or kind in _DYNAMIC_KINDS
        tested = frozenset()
        analysis = self.analyse_fields(task, tested)
        unknown = list(analysis.unknown)
        search = None
        if self.short(action) == "template":
            search = task.get_search_path()
            template, reasons = self.template_file(task, action, play, search)
            unknown.extend(reasons)
            if template is not None:
                analysis.merge(template, "template")
                unknown.extend(template.unknown)
        defines, define_unknown = self.defines_of(task, action, analysis)
        unknown.extend(define_unknown)
        for name in loop_names or ():
            if not any(d["how"] == "loop_var" and d["name"] == name for d in defines):
                defines.append({"how": "loop_var", "name": name})
        defines.sort(key=lambda item: (item["how"], item["name"].encode("utf-8")))
        include = None
        if kind is not None:
            include, reasons = self.include_of(task, action, kind)
            unknown.extend(reasons)
        uses = [_use_object(use, ()) for use in analysis.uses.values()]
        if len(uses) > self.limits["max_uses_per_step"]:
            uses = []
            unknown.append(_unknown("too_many_uses"))
        # A lookup with a loop of the form with_<lookup> is a lookup (10.7).
        loop_with = getattr(task, "loop_with", None)
        if loop_with and _plain(str(loop_with)) != "vars":
            unknown.append(_unknown("lookup", plugin=_plain(str(loop_with))))
        step = {
            "action": action,
            "file": file,
            "flags": self.flags_of(task, action, handler, dynamic),
            "key": key,
            "line": line,
            "name": _plain(str(task.name)) if task.name else action,
            "sets": list(scope),
            "unknown": _unique(unknown),
            "uses": sorted(uses, key=_entry_key),
        }
        role = getattr(task, "_role", None)
        if role is not None:
            step["role"] = _plain(str(role.get_name()))
        if defines:
            step["defines"] = defines
        if include is not None:
            step["include"] = include
        if step["unknown"]:
            self.unknown = True
        if key in self.keys:
            # Two steps never have the same key (10.9). Two tasks on one line of one file have one key, so the
            # plan cannot tell their events apart. The step of the key gets a reason and the outline is partial:
            # the helper never drops a step in silence.
            self.mark(self.keys[key], _unknown("load_error", **{"class": "same_place"}))
            return None
        self.keys[key] = step
        return step

    # -- the walk

    def ancestors_of(self, block):
        """Give the static imports above a block, the outermost first, that have no step yet."""
        chain = []
        parent = getattr(block, "_parent", None)
        depth = 0
        while parent is not None and depth < MAX_NEST:
            if type(parent).__name__ in ("TaskInclude", "IncludeRole") and getattr(parent, "statically_loaded", False):
                chain.append(parent)
            parent = getattr(parent, "_parent", None)
            depth += 1
        chain.reverse()
        return chain

    def own_sets(self, task, play, ctx, include):
        """Give the id of the set that the vars of a task define, or None."""
        mapping = task.vars if isinstance(task.vars, dict) else {}
        if not mapping:
            return None
        origin = getattr(task, "_origin", None)
        path = getattr(origin, "path", None)
        role = _plain(str(task._role.get_name())) if getattr(task, "_role", None) is not None else None
        if include == "role":
            source = "role_param"
        elif include == "include":
            source = "include_param"
        else:
            source = "task_vars"
        return self.make_set(source, path, role, mapping, play, inline=True)

    def scope_of(self, task, ctx):
        """Give the ids of the sets that a step sees, from the play to the step (10.8)."""
        scope = list(ctx["play_sets"])
        role = getattr(task, "_role", None)
        chain = []
        depth = 0
        while role is not None and depth < MAX_NEST:
            chain.append(role)
            parents = getattr(role, "_parents", None) or []
            role = parents[0] if parents else None
            depth += 1
        for role in reversed(chain):
            scope.extend(self.role_sets(role, ctx["play"], ctx["role_cache"], ctx["notes"]))
        scope.extend(ctx["include_vars"])
        scope.extend(ctx["ancestors"])
        return list(dict.fromkeys(scope))

    def parent_sets(self, parent, ctx):
        """Give the id of the set that the vars of a static import define, as a list."""
        short = self.short(self.action_of(parent))
        own = self.own_sets(parent, ctx["play"], ctx, "role" if short == "import_role" else "include")
        return [] if own is None else [own]

    def emit(self, step, ctx):
        if step is not None:
            ctx["steps"].append(step)

    def walk_item(self, item, ctx):
        if isinstance(item, self.a.Block):
            self.walk_block(item, ctx)
        else:
            self.walk_task(item, ctx)

    def walk_block(self, block, ctx):
        # A static import has no task in the compiled list: it gets a step here, before its tasks.
        for parent in self.ancestors_of(block):
            if id(parent) in ctx["emitted"]:
                continue
            ctx["emitted"].add(id(parent))
            scope = self.scope_of(parent, ctx)
            own = self.parent_sets(parent, ctx)
            scope.extend(own)
            step = self.make_step(parent, ctx["play"], ctx["number"], scope, ctx["handler"], ctx["dynamic"], ctx["loop_names"])
            if step is not None:
                step["flags"] = sorted(set(step["flags"]) - {"dynamic"} | ({"dynamic"} if ctx["dynamic"] else set()))
                self.emit(step, ctx)
        ids = []
        mapping = block.vars if isinstance(getattr(block, "vars", None), dict) else {}
        if mapping:
            origin = getattr(block, "_origin", None)
            path = getattr(origin, "path", None)
            if path:
                ident = self.make_set("block_vars", path, None, mapping, ctx["play"], inline=True)
                if ident is not None:
                    ids.append(ident)
        imported = []
        for parent in self.ancestors_of(block):
            imported.extend(self.parent_sets(parent, ctx))
        inner = dict(ctx)
        inner["ancestors"] = list(ctx["ancestors"]) + imported + ids
        for part in (block.block, block.rescue, block.always):
            for item in part:
                self.walk_item(item, inner)

    def walk_task(self, task, ctx):
        if getattr(task, "implicit", False):
            return
        play = ctx["play"]
        scope = self.scope_of(task, ctx)
        action = self.action_of(task)
        short = self.short(action)
        is_include = short in _INCLUDE_KINDS
        own = self.own_sets(
            task,
            play,
            ctx,
            "role" if short in ("import_role", "include_role") else "include" if is_include else None,
        )
        if own is not None and own not in scope:
            scope.append(own)
        step = self.make_step(task, play, ctx["number"], scope, ctx["handler"], ctx["dynamic"], ctx["loop_names"])
        if step is None:
            return
        self.emit(step, ctx)
        if short == "include_vars":
            self.read_include_vars(task, play, ctx, step)
        if short in _DYNAMIC_KINDS and "include" in step:
            self.load_include(task, short, play, ctx, step, own)

    def read_include_vars(self, task, play, ctx, step):
        args = task.args
        target = args.get("file") or args.get("_raw_params")
        if not isinstance(target, str) or _MARKER.search(target):
            self.mark(step, _unknown("load_error", **{"class": "template_at_load"}))
            return
        try:
            path = self.a.loader.path_dwim_relative_stack(task.get_search_path(), "vars", _plain(target))
        except Exception as error:
            if isinstance(error, MemoryError):
                raise
            self.mark(step, self.load_error(error, play))
            return
        notes = []
        ids = self.make_sets_of_files("include_vars", [path], None, play, notes)
        for entry in notes:
            self.mark(step, entry)
        ctx["include_vars"].extend(ids)

    def load_include(self, task, kind, play, ctx, step, own):
        """Load the file or the role of a dynamic include, as the strategy of a run does (10.5 step 4)."""
        a = self.a
        if ctx["depth"] >= MAX_INCLUDE_DEPTH:
            self.mark(step, _unknown("load_error", **{"class": "include_depth"}))
            return
        inner = dict(ctx)
        inner["depth"] = ctx["depth"] + 1
        inner["dynamic"] = True
        inner["ancestors"] = list(ctx["ancestors"]) + ([own] if own is not None else [])
        # The steps that an include in a loop loads run at each item with its loop variable (10.10).
        inner["loop_names"] = tuple(ctx["loop_names"]) + tuple(d["name"] for d in step.get("defines", []) if d["how"] == "loop_var")
        try:
            if kind == "include_role":
                blocks, _ = task.get_block_list(play=play, variable_manager=a.vm, loader=a.loader)
            else:
                target = step["include"]["target"]
                role = getattr(task, "_role", None)
                if role is not None:
                    folder = "handlers" if ctx["handler"] else "tasks"
                    path = a.loader.path_dwim_relative(role._role_path, folder, target, is_role=True)
                else:
                    path = self.include_path(task, target)
                if path in ctx["chain"]:
                    self.mark(step, _unknown("load_error", **{"class": "include_recursion"}))
                    return
                inner["chain"] = ctx["chain"] + (path,)
                if self.is_vault_file(path):
                    self.mark(step, _unknown("encrypted", file=self.relative(path, play)))
                    return
                data = a.loader.load_from_file(path)
                if data is None:
                    return
                if not isinstance(data, list):
                    self.mark(step, _unknown("load_error", **{"class": "AnsibleError"}))
                    return
                copy = task.copy(exclude_parent=True)
                copy._parent = task._parent
                blocks = a.load_list_of_blocks(
                    data,
                    play=play,
                    parent_block=copy.build_parent_block(),
                    role=getattr(task, "_role", None),
                    use_handlers=ctx["handler"],
                    loader=a.loader,
                    variable_manager=a.vm,
                )
        except Exception as error:
            if isinstance(error, MemoryError):
                raise
            reason = _unknown("load_error", **{"class": "template_at_load"}) if a.guard_hits else self.error_entry(error, play)
            a.guard_hits.clear()
            self.mark(step, reason)
            return
        for block in blocks:
            self.walk_item(block, inner)

    def include_path(self, task, target):
        """Give the file of a dynamic include outside a role, as IncludedFile.process_include_results of ansible-core
        2.19 to 2.21 finds it. For each include or import above the task, the nearest first, it looks for the name in
        the folder of the name of that include, with the folders of the includes above it. Then it looks in the folder
        of the playbook."""
        a = self.a
        parent = getattr(task, "_parent", None)
        cumulative = None
        depth = 0
        while parent is not None and depth < MAX_NEST:
            depth += 1
            if not isinstance(parent, a.TaskInclude):
                parent = getattr(parent, "_parent", None)
                continue
            if isinstance(parent, a.IncludeRole):
                folder = parent._role_path
            else:
                name = parent.args.get("_raw_params")
                folder = os.path.dirname(name) if isinstance(name, str) and not _MARKER.search(name) else ""
            if cumulative is not None and not os.path.isabs(cumulative):
                cumulative = os.path.join(folder, cumulative)
            else:
                cumulative = folder
            path = a.loader.path_dwim_relative(a.loader.get_basedir(), cumulative, target)
            if os.path.exists(path):
                return path
            parent = getattr(parent, "_parent", None)
        return a.loader.path_dwim(target)

    def mark(self, step, reason):
        step["unknown"] = _unique(step["unknown"] + [reason])
        self.unknown = True

    # -- a play and a playbook

    def play_head(self, ds):
        """Read the plain members of a play from its YAML mapping, with no templating."""
        if not isinstance(ds, dict):
            return "", ""
        name = ds.get("name")
        hosts = ds.get("hosts")
        if isinstance(hosts, (list, tuple)):
            hosts = ",".join(_plain(str(item)) for item in hosts)
        return (
            _plain(name) if isinstance(name, str) else "",
            _plain(hosts) if isinstance(hosts, str) else "",
        )

    def facts_of(self, ds):
        value = ds.get("gather_facts", True) if isinstance(ds, dict) else True
        if isinstance(value, bool):
            return "yes" if value else "no"
        if isinstance(value, str) and not _MARKER.search(value):
            lowered = value.strip().lower()
            if lowered in ("yes", "true", "on", "1"):
                return "yes"
            if lowered in ("no", "false", "off", "0"):
                return "no"
        return "unknown"

    def controller_of(self, ds):
        """True when the play has `connection: local` on the play itself (9.7)."""
        if not isinstance(ds, dict):
            return False
        value = ds.get("connection")
        return isinstance(value, str) and value in ("local", "ansible.builtin.local")

    def hosts_text(self, text):
        """Give the pattern of a play with the typed values of the input in place of each `{{ name }}`, or None.

        None means that the helper cannot read the pattern (10.10): the text has a template form other than a
        bare name, or the value of a name is not a text, an integer or a boolean. A name with no value in the input
        stays a placeholder: the typed values are the business of the Run tab, and the pattern is still readable.
        """
        rest = _BARE_NAME.sub("", text)
        if _MARKER.search(rest):
            return None
        failed = []

        def value_of(match):
            name = match.group(1)
            if name not in self.input_values:
                return "placeholder"
            value = self.input_values[name]
            if isinstance(value, bool):
                return "true" if value else "false"
            if isinstance(value, (str, int)):
                return str(value)
            failed.append(name)
            return ""

        result = _BARE_NAME.sub(value_of, text)
        return None if failed else result

    def hosts_readable(self, text):
        """True when the pattern of a play is readable (10.10): the template form, then the pattern rules of ansible-core."""
        pattern = self.hosts_text(text)
        if pattern is None:
            return False
        if self.inventory is None:
            return True
        try:
            self.inventory.list_hosts(pattern)
        except Exception as error:
            if isinstance(error, MemoryError):
                raise
            return False
        return True

    def build_play(self, number, ds):
        a = self.a
        name, hosts = self.play_head(ds)
        record = {
            "check_mode_off": False,
            "controller": self.controller_of(ds),
            "facts": self.facts_of(ds),
            "handlers": [],
            "hosts": hosts,
            "name": name,
            "play": number,
            "sets": [],
            "steps": [],
            "unknown": [],
        }
        notes = []
        keyless = []
        self.keyless = keyless
        if hosts and not self.hosts_readable(hosts):
            notes.append(_unknown("hosts_pattern"))
        a.guard_hits.clear()
        try:
            if not isinstance(ds, dict):
                raise a.ParserError("a play must be a mapping")
            play = a.Play.load(ds, variable_manager=a.vm, loader=a.loader)
            a.note_play(play, number)
            ctx = {
                "play": play,
                "number": number,
                "handler": False,
                "dynamic": False,
                "depth": 0,
                "chain": (),
                "ancestors": [],
                "include_vars": [],
                "emitted": set(),
                "role_cache": {},
                "loop_names": (),
                "steps": record["steps"],
                "play_sets": [],
                "notes": notes,
            }
            ctx["play_sets"] = self.play_sets(play, ctx)
            record["sets"] = list(ctx["play_sets"])
            for block in play.compile():
                self.walk_item(block, ctx)
            handler_ctx = dict(ctx)
            handler_ctx["handler"] = True
            handler_ctx["steps"] = record["handlers"]
            for block in list(play.compile_roles_handlers()) + list(play.handlers):
                self.walk_item(block, handler_ctx)
            # 4.5: a step with `check_mode: false`, or a template, can change a host in a Check.
            record["check_mode_off"] = any(
                "check_mode_off" in step["flags"] or self.short(step["action"]) == "template"
                for step in record["steps"] + record["handlers"]
            )
        except Exception as error:
            if isinstance(error, MemoryError):
                raise
            reason = _unknown("load_error", **{"class": "template_at_load"}) if a.guard_hits else self.error_entry(error, None)
            a.guard_hits.clear()
            notes.append(reason)
            record["steps"] = []
            record["handlers"] = []
            # The plan cannot tell what the play does, so it fails closed: the host locks of a Check apply (4.5).
            record["check_mode_off"] = True
        for file, line in keyless:
            notes.append(_unknown("load_error", **{"class": "no_step_key", "file": file, "line": line}))
        record["unknown"] = _unique(notes)
        if record["unknown"]:
            self.unknown = True
        return record

    def play_sets(self, play, ctx):
        ids = []
        mapping = play.vars if isinstance(play.vars, dict) else {}
        origin = getattr(play, "_origin", None)
        path = getattr(origin, "path", None)
        if mapping and path:
            ident = self.make_set("play_vars", path, None, mapping, play, inline=True)
            if ident is not None:
                ids.append(ident)
        for item in play.vars_files or []:
            candidates = item if isinstance(item, (list, tuple)) else [item]
            for candidate in candidates:
                if not isinstance(candidate, str) or _MARKER.search(candidate):
                    continue
                path = self.a.loader.path_dwim(_plain(candidate))
                if os.path.isfile(path):
                    ids.extend(self.make_sets_of_files("vars_file", [path], None, play, ctx["notes"]))
                    break
        # ansible-core gives each step of the play the defaults of a public role and, after the variable files, its
        # variables ("exported vars" of VariableManager.get_vars, private role variables off, 10.11).
        for role in play.roles:
            if getattr(role, "public", False):
                for folder, source in (("defaults", "role_default"), ("vars", "role_vars")):
                    main = (role._from_files or {}).get(folder, "main")
                    try:
                        files = self.a.loader.find_vars_files(os.path.join(role._role_path, folder), main)
                    except Exception as error:
                        if isinstance(error, MemoryError):
                            raise
                        files = []
                    ids.extend(self.make_sets_of_files(source, files, _plain(str(role.get_name())), play, ctx["notes"]))
        return ids

    def build(self, version):
        """Read the playbook. Give the outline and the sorted list of the files that it read."""
        a = self.a
        plays = []
        data = a.loader.load_from_file(self.path)
        if not isinstance(data, list):
            raise ValueError("the playbook is not a list of plays")
        for number, ds in enumerate(data, start=1):
            plays.append(self.build_play(number, ds))
        outline = {
            "ansible": version,
            "files": {},
            "format": FORMAT,
            "playbook": self.playbook,
            "plays": plays,
            "reserved": self.reserved,
            "sets": self.sets,
            "status": "partial" if self.unknown else "complete",
        }
        return outline


# ---------------------------------------------------------------------------------------------
# Ansible: the loader, the guard of the templates (10.5), the reserved names


class TemplateAtLoad(Exception):
    """A template reached an entry point of the templates while the loader read the code (10.5)."""


class AnsibleApi:
    """The functions and the objects of ansible-core that the helper uses. The uses are the internal
    interfaces of 10.5. A test with a real ansible-core checks each one (10.26)."""

    def __init__(self):
        import ansible.release

        self.version = ansible.release.__version__
        parts = self.version.split(".")
        if ".".join(parts[:2]) not in SUPPORTED_ANSIBLE:
            raise HelperExit(EXIT_UNSUPPORTED, "unsupported_ansible " + self.version)
        from ansible._internal._datatag._tags import Origin
        from ansible._internal._templating._engine import TemplateEngine
        from ansible.errors import AnsibleParserError
        from ansible.parsing.dataloader import DataLoader
        from ansible.playbook.block import Block
        from ansible.playbook.helpers import load_list_of_blocks
        from ansible.playbook.play import Play
        from ansible.playbook.role_include import IncludeRole
        from ansible.playbook.task_include import TaskInclude
        from ansible.plugins.loader import filter_loader, init_plugin_loader, lookup_loader, test_loader
        from ansible.template import Templar
        from ansible.vars.manager import VariableManager

        self.Origin = Origin
        self.TemplateEngine = TemplateEngine
        self.ParserError = AnsibleParserError
        self.DataLoader = DataLoader
        self.Block = Block
        self.load_list_of_blocks = load_list_of_blocks
        self.Play = Play
        self.TaskInclude = TaskInclude
        self.IncludeRole = IncludeRole
        self.VariableManager = VariableManager
        self.step_key = pupitre_step_key
        self.note_play = pupitre_note_play
        self.guard_hits = []
        self.builtin_names = frozenset()
        self.install_guard(Templar, TemplateEngine, (lookup_loader, filter_loader, test_loader))
        init_plugin_loader()

    def install_guard(self, templar, engine, loaders):
        """Put the guard on the entry points of the templates, before the code loads (10.5)."""
        hits = self.guard_hits

        def refuse(what):
            hits.append(what)
            raise TemplateAtLoad("pupitre_plan: a template reached " + what + " while the code loaded")

        def has_marker(value, depth=0):
            if depth > MAX_NEST:
                return True
            if isinstance(value, str):
                return bool(_MARKER.search(value))
            if isinstance(value, dict):
                return any(has_marker(k, depth + 1) or has_marker(v, depth + 1) for k, v in value.items())
            if isinstance(value, (list, tuple, set, frozenset)):
                return any(has_marker(item, depth + 1) for item in value)
            return False

        for cls in (templar, engine):
            original = cls.template

            def template(self, variable, *args, _original=original, _name=cls.__name__ + ".template", **kwargs):
                if has_marker(variable):
                    refuse(_name)
                return _original(self, variable, *args, **kwargs)

            cls.template = template
        for name in ("evaluate_conditional", "evaluate_expression", "resolve_variable_expression"):
            if hasattr(engine, name):

                def always(self, *args, _name="TemplateEngine." + name, **kwargs):
                    refuse(_name)

                setattr(engine, name, always)
        for loader in loaders:

            def get(*args, _name=type(loader).__name__ + ".get", **kwargs):
                refuse(_name)

            loader.get = get

    def reserved(self):
        """Give the sorted list of the reserved names, as the helper reads them from ansible-core (10.8)."""
        names = set(_RESERVED_FIXED) | set(keyword.kwlist)
        names.update(self.TemplateEngine().environment.globals)
        return sorted(names)


def _prepare_loader(api, playbook_dir):
    api.loader = api.DataLoader()
    api.loader.set_basedir(playbook_dir)
    api.vm = api.VariableManager(loader=api.loader)


def _load_inventory(api, path):
    """Load the inventory of the pair with the plugins `yaml` and `ini` (10.3 step 1). None when it does not load.

    The helper only matches the patterns `hosts:` against it. A failure here is not a failure of the plan: the
    patterns are then not matched.
    """
    from ansible.inventory.manager import InventoryManager

    try:
        return InventoryManager(loader=api.loader, sources=[path])
    except Exception as error:
        if isinstance(error, MemoryError):
            raise
        return None


# ---------------------------------------------------------------------------------------------
# The program


def _write_new(path, data):
    """Write a regular file that must not exist, with the mode 0600."""
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600)
    with os.fdopen(fd, "wb") as handle:
        handle.write(data)


def _sha256_of(path):
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 16), b""):
            digest.update(chunk)
    return digest.hexdigest()


def run(input_path, out_path):
    data = read_input(input_path)
    limits = data["limits"]
    plan_dir = os.path.dirname(os.path.abspath(out_path))
    run_dir = os.path.realpath(os.path.dirname(plan_dir))
    root = os.path.join(run_dir, COPY)
    State.plan_dir = os.path.realpath(plan_dir)
    State.max_files = limits["max_files"]
    _set_limits(limits)
    sys.addaudithook(_audit)
    api = AnsibleApi()
    State.armed = True
    pupitre_set_root(root)
    templates = Templates()
    reserved = api.reserved()
    os.makedirs(out_path, mode=0o700, exist_ok=True)
    playbook = os.path.join(run_dir, data["playbook"])
    inventory_path = os.path.join(run_dir, data["inventory"])
    if os.path.realpath(playbook) != playbook or not os.path.isfile(playbook):
        raise ValueError("the playbook is not a regular file of the copy")
    with open(playbook, "rb") as handle:
        if is_vault_handle(handle):
            raise ValueError("the playbook is a vault file")
    _prepare_loader(api, os.path.dirname(playbook))
    try:
        api.DataLoader._FILE_CACHE.clear()
    except AttributeError:
        pass
    State.roots = (root,)
    State.reads = set()
    inventory = _load_inventory(api, inventory_path) if os.path.isfile(inventory_path) else None
    outline = Outline(api, templates, limits, root, playbook, reserved, inventory, data["values"])
    document = outline.build(api.version)
    reads = State.reads
    State.reads = None
    document["files"] = {outline.relative(real): _sha256_of(real) for real in sorted(reads)}
    if outline.steps > limits["max_steps"]:
        raise HelperExit(EXIT_LIMIT_STEPS, "limit runner.plan.max_steps")
    if len(document["files"]) > limits["max_files"]:
        raise HelperExit(EXIT_LIMIT_FILES, "limit runner.plan.max_files")
    encoded = canonical_bytes(document)
    if len(encoded) > limits["max_bytes"]:
        raise HelperExit(EXIT_LIMIT_BYTES, "limit runner.plan.max_bytes")
    _write_new(os.path.join(out_path, OUTPUT_NAME), encoded)
    if State.violations:
        raise HelperExit(EXIT_HELPER_ERROR, "the audit hook refused: " + ", ".join(State.violations))


def main(argv):
    """End with an exit code of the table in the docstring of this file."""
    if len(argv) != 3:
        sys.stderr.write("pupitre_plan: use: pupitre_plan.py <input.json> <out folder>\n")
        return EXIT_HELPER_ERROR
    try:
        run(argv[1], argv[2])
    except HelperExit as stop:
        sys.stderr.write("pupitre_plan: " + stop.message + "\n")
        return stop.code
    except MemoryError:
        sys.stderr.write("pupitre_plan: memory\n")
        return EXIT_MEMORY
    except Exception as error:
        import traceback

        # Ansible can wrap a MemoryError in its own error: look at the chain of causes.
        link, depth = error, 0
        while link is not None and depth < MAX_NEST:
            if isinstance(link, MemoryError):
                sys.stderr.write("pupitre_plan: memory\n")
                return EXIT_MEMORY
            link = link.__cause__ or link.__context__
            depth += 1
        sys.stderr.write("pupitre_plan: " + type(error).__name__ + "\n")
        traceback.print_exc()
        return EXIT_HELPER_ERROR
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
