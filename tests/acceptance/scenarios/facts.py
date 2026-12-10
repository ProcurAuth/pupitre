# SPDX-License-Identifier: MIT OR Apache-2.0
"""The facts of ansible-core and OpenSSH that the specification takes as true (8.12 row Facts of ansible-core).

Each test runs the real program in the runner image. A test fails when the fact changes in a new version.
"""
import hashlib
import json
import os
import re

from .common import expect, expect_equal, scenario, wait_for

GROUP = "facts"
PROBES = "/tmp/probes"


def facts_container(ctx) -> str:
    """One container of the runner image for the facts. It has no Pupitre process."""
    name = getattr(ctx, "facts_name", None)
    if name is None:
        lab = ctx.lab
        name = lab.docker.run("facts", lab.runner_image, ["--network", lab.network, "--init", "--memory", "1g", "--pids-limit", "512"], ["sleep", "infinity"])
        lab.docker.exec(name, ["mkdir", "-p", PROBES])
        for item in ("mux_probe.py", "ansible_probe.py"):
            lab.docker.cp_in(os.path.join(ctx.lab.repo, "tests", "acceptance", "container", item), name, PROBES + "/" + item)
        ctx.facts_name = name
    return name


def probe(ctx, script: str, *args: str):
    name = facts_container(ctx)
    out = ctx.lab.docker.exec(name, ["/opt/ansible/bin/python", "%s/%s" % (PROBES, script)] + list(args)).out
    return json.loads(out.strip().splitlines()[-1])


def repo_text(ctx, *parts: str) -> str:
    with open(os.path.join(ctx.lab.repo, *parts), encoding="utf-8") as handle:
        return handle.read()


# The variables of the plugin `ssh` that 9.5 does not refuse. Each one was reviewed: it changes no argument of the SSH client,
# no program, no key and no host that the broker opens. A new variable of the plugin fails the test until a person reviews it.
REVIEWED = {
    "ansible_pipelining", "ansible_sftp_batch_mode", "ansible_ssh_password_mechanism", "ansible_ssh_pipelining", "ansible_ssh_retries",
    "ansible_ssh_timeout", "ansible_ssh_transfer_method", "ansible_ssh_use_tty", "ansible_ssh_verbosity", "ansible_sshpass_prompt",
    "inventory_hostname",
}

LOCAL_PLAYBOOK = """---
- name: Local probe
  hosts: localhost
  gather_facts: false
  connection: local
  tasks:
    - name: Wait
      ansible.builtin.command: "sleep {seconds}"
      changed_when: false
"""


def write(ctx, path: str, text: str) -> None:
    ctx.lab.docker.exec(facts_container(ctx), ["sh", "-c", "cat > %s" % path], input_text=text)


@scenario("facts.workers_call_setsid", GROUP, scan=False)
def workers_call_setsid(ctx):
    """Each worker of ansible-playbook starts a session of its own with `setsid` (4.21): its session id is its own pid."""
    name = facts_container(ctx)
    docker = ctx.lab.docker
    write(ctx, "/tmp/setsid.yml", LOCAL_PLAYBOOK.format(seconds=12))
    docker.exec(name, ["sh", "-c", "cd /tmp && ANSIBLE_LOCALHOST_WARNING=false nohup ansible-playbook -i localhost, setsid.yml > /tmp/setsid.out 2>&1 &"])

    def processes():
        out = docker.exec(name, ["ps", "-eo", "pid=,ppid=,sid=,args="], check=False).out
        rows = []
        for line in out.splitlines():
            fields = line.split(None, 3)
            if len(fields) == 4 and "ansible-playbook" in fields[3] and "setsid.yml" in fields[3]:
                rows.append(tuple(int(f) for f in fields[:3]))
        return rows if len(rows) >= 2 else None

    rows = wait_for(processes, 40, "the workers of ansible-playbook")
    pids = {r[0] for r in rows}
    main = [r for r in rows if r[1] not in pids]
    workers = [r for r in rows if r[1] in pids]
    expect(len(main) == 1 and workers, "one main process and at least one worker: %r" % rows)
    for pid, _ppid, sid in workers:
        expect_equal(sid, pid, "the session id of the worker %d" % pid)
        expect(sid != main[0][2], "the worker has the session of the main process")
    docker.exec(name, ["pkill", "-f", "setsid.yml"], check=False)


@scenario("facts.dev_shm_needed", GROUP, scan=False)
def dev_shm_needed(ctx):
    """ansible-playbook needs a writable `/dev/shm` (4.20): a run works with it and fails with a read-only `/dev/shm`."""
    lab = ctx.lab
    command = ["sh", "-c", "cd /tmp && printf '%s\\n' \"$PLAYBOOK\" > p.yml && ANSIBLE_LOCALHOST_WARNING=false ansible-playbook -i localhost, p.yml"]
    common = ["--network", "none", "--env", "PLAYBOOK=" + LOCAL_PLAYBOOK.format(seconds=0), "--tmpfs", "/tmp:rw,exec,size=16m,uid=%d" % lab.uid]
    good = lab.docker.run_once("shm-rw", lab.runner_image, common + ["--tmpfs", "/dev/shm:rw,size=16m"], command, check=False)
    expect_equal(good.code, 0, "a run with a writable /dev/shm (%s %s)" % (good.out[-300:], good.err[-300:]))
    bad = lab.docker.run_once("shm-ro", lab.runner_image, common + ["--tmpfs", "/dev/shm:ro,size=16m"], command, check=False)
    expect(bad.code != 0, "a run with a read-only /dev/shm must fail: %s" % bad.out[-300:])


@scenario("facts.connection_variables", GROUP, scan=False)
def connection_variables(ctx):
    """The variables and the `ssh_connection` keys of the plugin `ssh` are the names that the rules of 9.5 and 4.12 use."""
    names = probe(ctx, "ansible_probe.py", "vars")
    table = repo_text(ctx, "docs", "09-safe-subset.md")
    section = table.split("### 9.5", 1)[1].split("### 9.6", 1)[0]
    refused = set(re.findall(r"^\| `(ansible_[a-z0-9_]+)`", section, re.M))
    permitted = {"ansible_user", "ansible_host", "ansible_port", "ansible_connection"} | REVIEWED
    unknown = sorted(set(names["vars"]) - refused - permitted)
    expect(not unknown, "the plugin ssh has new variables: review each one against 9.5: %s" % unknown)
    for needed in ("ansible_ssh_common_args", "ansible_ssh_extra_args", "ansible_ssh_executable", "ansible_ssh_private_key_file", "ansible_host", "ansible_user", "ansible_port"):
        expect(needed in names["vars"], "the plugin ssh has no more the variable %s" % needed)
    keys = ("ssh_args", "ssh_common_args", "ssh_extra_args", "control_path", "control_path_dir", "ssh_executable", "pkcs11_provider")
    for key in keys:
        expect("ssh_connection.%s" % key in names["ini"], "the plugin ssh has no more the key [ssh_connection] %s" % key)
    for key in ("scp_extra_args", "sftp_extra_args", "scp_executable", "sftp_executable"):
        expect("ssh_connection.%s" % key in names["ini"], "the plugin ssh has no more the key [ssh_connection] %s" % key)


@scenario("facts.mux_messages", GROUP, scan=False)
def mux_messages(ctx):
    """The `ssh` client speaks PROTOCOL.mux version 4 and sends the messages that 4.20 lists, with the replies that it reads."""
    cases = {c["case"]: c for c in probe(ctx, "mux_probe.py")}
    for name, case in cases.items():
        expect_equal((case["seen"].get("hello_type"), case["seen"].get("hello_version")), (1, 4), "the hello of the client in the case %s: %r" % (name, case))
    expect_equal(cases["session"]["seen"].get("types"), [0x10000004, 0x10000002], "the requests of a command: MUX_C_ALIVE_CHECK, then MUX_C_NEW_SESSION")
    expect("ermission denied" in cases["session"]["stderr"] or cases["session"]["code"] != 0, "the client stops after MUX_S_PERMISSION_DENIED: %r" % cases["session"])
    expect_equal(cases["alive"]["seen"].get("types"), [0x10000004], "the request of -O check: MUX_C_ALIVE_CHECK")
    expect("Master running (pid=4242)" in cases["alive"]["stderr"] + cases["alive"]["stdout"], "the client reads MUX_S_ALIVE: %r" % cases["alive"])
    expect_equal(cases["stop"]["seen"].get("types"), [0x10000009], "the request of -O stop: MUX_C_STOP_LISTENING")
    expect_equal(cases["stop"]["code"], 0, "the client reads MUX_S_OK of the stop")
    expect_equal(cases["terminate"]["seen"].get("types"), [0x10000005], "the request of -O exit: MUX_C_TERMINATE")
    expect_equal(cases["terminate"]["code"], 0, "the client reads MUX_S_OK of the terminate")
    expect_equal(cases["forward"]["seen"].get("types"), [0x10000006], "the request of -O forward: MUX_C_OPEN_FWD")
    expect_equal(cases["stdio"]["seen"].get("types"), [0x10000004, 0x10000008], "the requests of -W: MUX_C_ALIVE_CHECK, then MUX_C_NEW_STDIO_FWD")


@scenario("facts.control_path_name", GROUP, scan=False)
def control_path_name(ctx):
    """`%C` of the `ssh` client is the SHA-1 hex of the local host name, the address, the port and the user (4.12, 4.13)."""
    docker = ctx.lab.docker
    name = facts_container(ctx)
    local = docker.exec(name, ["hostname"]).out.strip()
    out = docker.exec(name, ["ssh", "-F", "/dev/null", "-G", "-o", "ControlPath=/run/x/%C", "-p", "2222", "-l", "deploy", "Host-A.example.invalid"]).out
    path = [l.split(None, 1)[1] for l in out.splitlines() if l.startswith("controlpath ")][0]
    wanted = hashlib.sha1(("%s%s%s%s" % (local, "host-a.example.invalid", 2222, "deploy")).encode()).hexdigest()
    expect_equal(path, "/run/x/" + wanted, "the socket name of the client (the address is in lower case)")


@scenario("facts.yaml_line_ends", GROUP, scan=False)
def yaml_line_ends(ctx):
    """The YAML reader of Ansible reads U+0085, U+2028 and U+2029 as a line end, as YAML 1.1 says (2.5)."""
    result = probe(ctx, "ansible_probe.py", "yaml")
    wanted = {"a": 1, "b": 2}
    for label in ("lf", "cr", "crlf", "nel", "ls", "ps"):
        expect_equal(result[label], wanted, "the line end %s" % label)
    for label in ("vt", "ff"):
        expect(result[label] != wanted, "the control character %s is no line end: %r" % (label, result[label]))
