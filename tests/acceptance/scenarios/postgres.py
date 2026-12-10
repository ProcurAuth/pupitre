# SPDX-License-Identifier: MIT OR Apache-2.0
"""The scenarios of the profile `postgres` (8.12 rows Acceptance, Host locks and the cap, Relay on two instances).

Two instances share one PostgreSQL. Both can be the runner node (`runner.execute = true`). The one that holds the lease runs
the children. The other one serves the page: each scenario takes the instance that does not hold the lease as the instance
of the page, so the page and the runner are always two instances (7.12). A third instance `p0` has `runner.execute = false`.
"""
import json
import os
import threading
import time

from harness.client import ApiError

from .common import Failure, Skip, api_code, expect, expect_equal, scenario, wait_for
from .volume import pb, runner_processes, sleeping, wait_sleeping, wait_status

GROUP = "postgres"
ZERO_MAC = "decode(repeat('00', 32), 'hex')"


def instances(ctx) -> dict:
    """The instances of the profile. The first call starts PostgreSQL, imports the fixture and starts `p1` and `p2`."""
    if not ctx.lab.pg_files:
        raise Skip("no local PostgreSQL image: the lab never pulls")
    return ctx.postgres()


def roles(ctx) -> tuple:
    """The pair (runner node, instance of the page): the holder of the lease and the other instance."""
    found = instances(ctx)
    node = wait_holder(ctx)
    other = found["p1"] if node is found["p2"] else found["p2"]
    return node, other


def log_events(inst, name: str) -> list:
    events = []
    for line in inst.log_text().splitlines():
        try:
            item = json.loads(line)
        except ValueError:
            continue
        if item.get("event") == name:
            events.append(item)
    return events


def node_id(inst) -> str:
    """The node id of an instance that can run: the first line of `runner/node-id` in its state folder (4.7)."""
    try:
        with open(os.path.join(inst.folder, "runner", "node-id"), encoding="utf-8") as handle:
            return handle.read().strip()
    except OSError:
        return ""


def holder(ctx):
    """The instance that holds the runner lease, from the table `leases` and the node id file of each instance."""
    row = ctx.lab.psql("SELECT holder FROM leases WHERE name = 'runner' AND expires_at > now()")
    if not row:
        return None
    for inst in ctx.lab.instances.values():
        if node_id(inst) == row:
            return inst
    return None


def wait_holder(ctx, wanted=None, timeout: float = 60.0):
    def check():
        inst = holder(ctx)
        return inst if inst is not None and (wanted is None or inst is wanted) else None

    return wait_for(check, timeout, "the lease holder %s" % (wanted.name if wanted else "(any)"))


def runner(ctx):
    return wait_holder(ctx)


def start_on(ctx, inst, playbook: str, mode: str, hosts, **kw):
    """Start a run through the instance `inst`. The page polls the same instance."""
    return ctx.page().start(inst, pb(playbook), mode, list(hosts), via=inst, **kw)


def finish(ctx, started, timeout: float = 150.0) -> dict:
    return started.instance.client().wait_run(started.id, timeout=timeout)


def run_row(ctx, run: str) -> str:
    return ctx.lab.psql("SELECT count(*) FROM run_inputs WHERE run_id = '%s'" % run)


def restart_all(ctx, **runner_options) -> None:
    """Stop each instance, write the same runner options in each file, and start them with p2 first."""
    found = instances(ctx)
    for inst in found.values():
        if inst.alive():
            inst.kill("TERM")
    for inst in found.values():
        inst.options.pop("runner", None)
        inst.write_config(**({"runner": runner_options} if runner_options else {}))
    for name in ("p2", "p1"):  # p2 first: it takes the lease again
        found[name].start()
        found[name].wait_ready()
        if name == "p2":
            wait_holder(ctx, found["p2"])


@scenario("postgres.page_and_runner", GROUP)
def page_and_runner(ctx):
    """The page uses one instance and the runner node is the other: a Check with a vault password, an Apply and a Stop reach the hosts (7.12)."""
    lab = ctx.lab
    node, front = roles(ctx)
    plain = start_on(ctx, front, "status", "check", ["host-a", "host-b"])
    rec = finish(ctx, plain)
    expect_equal((rec["status"], rec.get("reason")), ("passed", None), "the Check across two instances")
    expect_equal(rec.get("node"), node_id(node), "the record names the runner node")
    expect_equal(rec.get("kex"), {"host-a": "mlkem768x25519-sha256", "host-b": "mlkem768x25519-sha256"}, "kex of the record (members: %s)" % sorted(rec))
    st = start_on(ctx, front, "vault/site", "check", ["host-a", "host-b"], vault=True)
    ctx.vault_runs.add(st.id)
    rec = finish(ctx, st)
    expect_equal((rec["status"], rec.get("reason")), ("passed", None), "the Check with a vault password across two instances")
    expect_equal(run_row(ctx, st.id), "0", "the sealed inputs are gone from the database")
    expect(any(e.get("run") == st.id for e in log_events(node, "run.finished")), "the runner node ran the run")
    expect(not any(e.get("run") == st.id for e in log_events(front, "run.finished")), "the instance of the page ran nothing")
    expect("note: %s" % lab.vault_note in front.client().output(st.id).decode(), "the instance of the page serves the output of a run of the other node")
    hold = start_on(ctx, front, "hold", "apply", ["host-a"], values={"hold_seconds": 120})
    wait_sleeping(ctx, "host-a")
    expect(runner_processes(lab, node) and not runner_processes(lab, front), "the processes of the run are on the runner node only")
    front.client().cancel_run(hold.id)
    expect_equal(finish(ctx, hold, timeout=60)["status"], "canceled", "the Stop on the other instance")
    wait_for(lambda: not runner_processes(lab, node), 40, "the end of the processes of the run")
    again = start_on(ctx, front, "status", "apply", ["host-a"])
    expect_equal(finish(ctx, again)["status"], "passed", "the host is free after the Stop")


@scenario("postgres.page_only_instance", GROUP)
def page_only_instance(ctx):
    """An instance with `runner.execute = false` accepts a run request and the runner node on the other instance runs it (6.12, 7.12)."""
    lab = ctx.lab
    node, _front = roles(ctx)
    found = instances(ctx)
    if "p0" not in found:
        page_only = lab.make_instance("p0", "postgres", execute=False)
        page_only.start()
        page_only.wait_ready()
        found["p0"] = page_only
    try:
        # A pair that no other scenario ran: the outline is not in the shared cache, so this instance runs the helper itself.
        st = start_on(ctx, found["p0"], "slow", "check", ["host-a"], values={"hold_seconds": 1})
    except ApiError as error:
        detail = [line[:240] for line in found["p0"].log_text().splitlines() if "internal_error" in line][-2:]
        raise Failure("the instance refused the run: %s; log: %s" % (error, detail))
    rec = finish(ctx, st)
    expect_equal((rec["status"], rec.get("reason")), ("passed", None), "a Check through an instance that never runs")
    expect(any(e.get("run") == st.id for e in log_events(node, "run.finished")), "the runner node ran it")


@scenario("postgres.two_applies", GROUP)
def two_applies(ctx):
    """Two Applies on one host from two instances: the store lets one in and gives `409 host_busy` to the other (4.5, 2.20)."""
    from harness.flow import Started

    found = instances(ctx)
    wait_holder(ctx)
    flow = ctx.page()
    pages = {"p1": flow.page, "p2": ctx.lab.page_client("page-b")}
    ctx.extra_pages.append(pages["p2"])
    for turn in range(4):
        built = {}
        for name in ("p1", "p2"):
            inst = found[name]
            request, channel, unlocked = flow.request(inst, pb("hold"), "apply", ["host-a"], values={"hold_seconds": 120, "mark": "t%d" % turn}, page=pages[name])
            built[name] = (inst, request, channel, unlocked)
        gate = threading.Barrier(2)
        results = {}

        def post(name):
            inst, request = built[name][0], built[name][1]
            gate.wait()
            results[name] = inst.client().request("POST", "/api/runs", body=request)

        threads = [threading.Thread(target=post, args=(name,)) for name in ("p1", "p2")]
        for thread in threads:
            thread.start()
        for thread in threads:
            thread.join(60)
        expect_equal(sorted(r.status for r in results.values()), [201, 409], "the statuses of two Applies on one host (turn %d)" % turn)
        winner = [n for n, r in results.items() if r.status == 201][0]
        loser = [n for n, r in results.items() if r.status == 409][0]
        expect_equal(results[loser].json().get("error"), "host_busy", "the refusal of the second Apply")
        inst, request, channel, unlocked = built[winner]
        run = results[winner].json()["id"]
        started = Started(inst, pages[winner], results[winner].json(), request, channel["channel"], unlocked["handle"], unlocked)
        flow.attach(started, inst, page=pages[winner])
        wait_sleeping(ctx, "host-a")
        inst.client().cancel_run(run)
        wait_status(inst, run, "canceled", 60)
        wait_for(lambda: not sleeping(ctx.lab, "host-a"), 30, "the end of the sleep on host-a")


def pause(ctx, inst) -> None:
    ctx.lab.docker.pause(inst.container)


def resume(ctx, inst) -> None:
    ctx.lab.docker.unpause(inst.container)


@scenario("postgres.takeover_in_sign_wait", GROUP)
def takeover_in_sign_wait(ctx):
    """The runner node stops during a sign wait: the other instance takes the lease, the run ends `node_changed`, the old node stops its child (4.7, 4.32)."""
    lab = ctx.lab
    old, new = roles(ctx)
    logins = lab.host_ssh_logins("host-a")
    st = start_on(ctx, new, "hold", "apply", ["host-a"], values={"hold_seconds": 120}, hold=True)
    wait_for(lambda: st.page.status(st.id).get("waiting", 0) >= 1, 90, "a sign request that waits at the page")
    expect(run_started(new, st.id), "the runner node started the run: the sign request comes from its signer")
    pause(ctx, old)
    try:
        rec = wait_for(lambda: (lambda r: r if r["status"] == "lost" else None)(new.client().get_run(st.id)), 120, "the run `lost`")
    finally:
        resume(ctx, old)
    expect_equal(rec.get("reason"), "node_changed", "the reason of the lost run")
    wait_holder(ctx, new)
    st.page.hold(st.id, False)
    wait_for(lambda: not runner_processes(lab, old), 60, "the end of the children of the old node")
    expect_equal(lab.host_ssh_logins("host-a"), logins, "no host login came from the lost run")
    # The request that the page already held is answered once. The lost run gets no other signature.
    expect(st.page.status(st.id).get("signed", 0) <= 1, "the page signed one request at most for the lost run")
    expect(log_events(old, "runner.lease_lost"), "the old node logged runner.lease_lost")
    free = start_on(ctx, old, "status", "apply", ["host-a"])
    expect_equal(finish(ctx, free)["status"], "passed", "the host is free after the loss: the new node runs")
    expect(any(e.get("run") == free.id for e in log_events(new, "run.finished")), "the new node ran it")


def run_started(inst, run: str) -> bool:
    """True when the record of the run names a node: the runner node started it."""
    return bool(inst.client().get_run(run).get("node"))


@scenario("postgres.pause_before_start", GROUP)
def pause_before_start(ctx):
    """A runner node that pauses before the start of a run: the other node takes the run, and the old node starts no child (4.8, 7.12)."""
    lab = ctx.lab
    old, new = roles(ctx)
    pause(ctx, old)
    try:
        st = start_on(ctx, new, "status", "apply", ["host-a"])
        rec = finish(ctx, st, timeout=150)
    finally:
        resume(ctx, old)
    expect_equal((rec["status"], rec.get("reason")), ("passed", None), "the run that the other node took")
    expect_equal(rec.get("node"), node_id(new), "the node of the record")
    wait_holder(ctx, new)
    time.sleep(8)  # the old node polls again: its writes carry an old generation and the store refuses them
    expect(not runner_processes(lab, old), "the old node started no child")
    listing = lab.docker.exec(old.container, ["sh", "-c", "ls /var/lib/pupitre/runner/runs 2>/dev/null || true"]).out
    expect(st.id not in listing, "the old node made no folder for the run")
    expect_equal(new.client().get_run(st.id)["status"], "passed", "the record keeps its final status")
    # The vault run is sealed to the key of a node that then pauses: the new node cannot open the blob.
    holder_now, front = roles(ctx)
    request, channel, unlocked = ctx.page().request(front, pb("vault/site"), "check", ["host-a"], vault=True)
    pause(ctx, holder_now)
    try:
        answer = front.client().start_run(request).json()
        ctx.vault_runs.add(answer["id"])
        from harness.flow import Started

        started = Started(front, ctx.page().page, answer, request, channel["channel"], unlocked["handle"], unlocked)
        ctx.page().attach(started, front)
        rec2 = front.client().wait_run(answer["id"], timeout=150)
    finally:
        resume(ctx, holder_now)
    expect_equal((rec2["status"], rec2.get("reason")), ("failed", "sealed_unreadable"), "a vault run that waited across a takeover")
    expect_equal(run_row(ctx, answer["id"]), "0", "the sealed inputs of the failed run are gone")


@scenario("postgres.input_ttl", GROUP)
def input_ttl(ctx):
    """The sealed inputs wait for a runner that is gone: the row goes at `runner.input_ttl` and the run ends `inputs_expired` (4.9)."""
    restart_all(ctx, input_ttl="10s", lease_ttl="120s")
    try:
        node, front = roles(ctx)
        request, channel, unlocked = ctx.page().request(front, pb("vault/site"), "check", ["host-a"], vault=True)
        pause(ctx, node)
        try:
            answer = front.client().start_run(request).json()
            ctx.vault_runs.add(answer["id"])
            expect_equal(run_row(ctx, answer["id"]), "1", "the row of the sealed inputs while the node is away")
            time.sleep(14)
        finally:
            resume(ctx, node)
        rec = front.client().wait_run(answer["id"], timeout=60)
        expect_equal((rec["status"], rec.get("reason")), ("failed", "inputs_expired"), "the run after the end of the TTL")
        expect_equal(run_row(ctx, answer["id"]), "0", "the row of the sealed inputs after the end of the TTL")
        expect(log_events(node, "run.inputs_expired"), "the runner node logged run.inputs_expired")
    finally:
        restart_all(ctx)


@scenario("postgres.flood", GROUP)
def flood(ctx):
    """A flood of sign request rows with a wrong MAC: the instance drops them, the page signs none, the run goes on (2.25, 7.12)."""
    lab = ctx.lab
    node, front = roles(ctx)
    st = start_on(ctx, front, "hold", "apply", ["host-a"], values={"hold_seconds": 25})
    wait_sleeping(ctx, "host-a")
    signed_before = st.page.status(st.id)["signed"]
    lab.psql(
        "INSERT INTO sign_requests (run_id, n, host_index, data, expires_at, mac) "
        "SELECT '%s', 100000 + g, 0, decode('0102030405060708', 'hex'), now() + interval '90 seconds', %s FROM generate_series(1, 20000) g" % (st.id, ZERO_MAC)
    )
    # The instances drop rows at once: the count is a little under 20000 when the insert ends.
    expect(int(lab.psql("SELECT count(*) FROM sign_requests WHERE run_id = '%s' AND n > 100000" % st.id)) > 15000, "rows inserted")
    began = time.monotonic()
    wait_for(lambda: log_events(front, "relay.mac_refused"), 90, "a log event relay.mac_refused")
    wait_for(lambda: lab.psql("SELECT count(*) FROM sign_requests WHERE run_id = '%s' AND n > 100000" % st.id) == "0", 150, "the end of the dropped rows")
    expect(time.monotonic() - began < 150, "the instance drops the flood in less than 150 seconds")
    latency = time.monotonic()
    front.client().get_run(st.id)
    expect(time.monotonic() - latency < 5, "the API answers while the flood is there")
    expect_equal(st.page.status(st.id)["signed"], signed_before, "the page signed no row of the flood")
    expect_equal(finish(ctx, st, timeout=150)["status"], "passed", "the run after the flood")
    stats = lab.docker.cmd(["stats", "--no-stream", "--format", "{{.MemUsage}}", front.container], check=False).out.strip()
    ctx.log("memory of %s after the flood: %s" % (front.name, stats))


@scenario("postgres.bad_mac_seal_key", GROUP)
def bad_mac_seal_key(ctx):
    """A lease row with a wrong seal key MAC gives no key: `503 runner_unavailable` and the log event `lease.seal_key_refused` (2.21, 5.24)."""
    lab = ctx.lab
    _node, front = roles(ctx)
    good = front.client().seal_key()
    original = lab.psql("SELECT encode(seal_key_mac, 'hex') FROM leases WHERE name = 'runner'")
    try:
        lab.psql("UPDATE leases SET seal_key_mac = %s WHERE name = 'runner'" % ZERO_MAC)
        status, code, _ = api_code(lambda: front.client().seal_key())
        expect_equal((status, code), (503, "runner_unavailable"), "the seal key with a wrong MAC")
        wait_for(lambda: log_events(front, "lease.seal_key_refused"), 30, "the log event lease.seal_key_refused")
    finally:
        lab.psql("UPDATE leases SET seal_key_mac = decode('%s', 'hex') WHERE name = 'runner'" % original)
    again = front.client().seal_key()
    expect_equal(again["key_id"], good["key_id"], "the seal key after the repair")
