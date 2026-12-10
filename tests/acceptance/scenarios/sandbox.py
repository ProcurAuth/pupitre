# SPDX-License-Identifier: MIT OR Apache-2.0
"""The sandbox scenarios (8.12 row Sandbox, acceptance part, 4.20): a real `ansible-playbook` tries what the sandbox refuses."""
import re

from .common import expect, expect_equal, scenario
from .volume import finish, start, wait_sleeping

GROUP = "sandbox"
PROBES = ("read_config", "read_node_id", "read_runs", "tcp_connect", "mptcp", "sctp", "smc", "other_broker")


def probe_results(output: str) -> dict:
    """The lines `PROBE <name> <outcome>` of the output of the probe task."""
    found = {}
    for name, outcome in re.findall(r"PROBE (\w+) ([^\\\"\n]+)", output):
        found[name] = outcome.strip()
    return found


def with_pipe_lookup(ctx):
    """Restart the instance with the lookup `pipe` in `playbooks.lookups`: the probe runs its code through it, in the sandbox."""
    inst = ctx.volume()
    inst.kill("TERM")
    inst.write_config(playbooks={"lookups": ["ansible.builtin.pipe"]})
    inst.restart()
    return inst


def restore(ctx, inst) -> None:
    """Start the instance again with the usual file."""
    inst.kill("TERM")
    inst.options.pop("sandbox", None)
    inst.options.pop("playbooks", None)
    inst.write_config()
    inst.restart()


def broker_socket(ctx, inst) -> str:
    """The path of the socket of the broker of a live run, as the instance container sees it."""
    out = ctx.lab.docker.exec(inst.container, ["sh", "-c", "find /run/pupitre -type s 2>/dev/null | head -n 1"], check=False).out.strip()
    return out


@scenario("sandbox.refused_calls", GROUP)
def refused_calls(ctx):
    """In the sandbox a real run cannot read the config, the node id or the runs, open TCP, make an MPTCP, SCTP or SMC socket, or reach the broker of another run (4.20)."""
    inst = with_pipe_lookup(ctx)
    holder = start(ctx, "hold", "apply", ["host-a"], values={"hold_seconds": 120})
    wait_sleeping(ctx, "host-a")
    other = broker_socket(ctx, inst)
    expect(other.startswith("/run/pupitre"), "the broker socket of the first run exists: %r" % other)
    st = start(ctx, "sandbox/probe", "apply", ["host-c"], values={"other_socket": other, "probe_port": 8080}, key_name=None)
    rec = finish(ctx, st)
    expect_equal((rec["status"], rec.get("reason")), ("passed", None), "the probe run: " + inst.client().output(st.id).decode()[-1500:])
    results = probe_results(inst.client().output(st.id).decode())
    expect_equal(sorted(results), sorted(PROBES), "the probes that reported")
    for name in PROBES:
        expect(results[name].startswith("denied"), "the probe %s is refused: %r" % (name, results[name]))
    inst.client().cancel_run(holder.id)
    restore(ctx, inst)


@scenario("sandbox.control_without_sandbox", GROUP)
def control_without_sandbox(ctx):
    """Control: with `runner.sandbox = "none"` the same probes succeed, so the refusals above come from the sandbox (4.20)."""
    inst = ctx.volume()
    inst.kill("TERM")
    inst.write_config(sandbox="none", playbooks={"lookups": ["ansible.builtin.pipe"]})
    inst.restart()
    try:
        st = start(ctx, "sandbox/probe", "apply", ["host-c"], values={"other_socket": "none", "probe_port": 8080}, key_name=None)
        rec = finish(ctx, st)
        expect_equal(rec["status"], "passed", "the probe run without the sandbox: " + inst.client().output(st.id).decode()[-1500:])
        results = probe_results(inst.client().output(st.id).decode())
        expect_equal(results.get("read_config"), "OPEN", "the config file is readable without the sandbox")
        expect_equal(results.get("tcp_connect"), "OPEN", "a TCP connection opens without the sandbox")
    finally:
        restore(ctx, inst)


@scenario("sandbox.controller_play", GROUP)
def controller_play(ctx):
    """A controller play (`connection: local`) writes a file in `pupitre_render_dir` from the sandbox (9.7, 4.20)."""
    inst = ctx.volume()
    st = start(ctx, "sandbox/controller", "apply", ["host-c"], key_name=None)
    rec = finish(ctx, st)
    out = inst.client().output(st.id).decode()[-1200:]
    expect_equal((rec["status"], rec.get("reason")), ("passed", None), "the controller play: " + out)
