# SPDX-License-Identifier: MIT OR Apache-2.0
"""The scenarios of the profile `volume` (8.12 row Acceptance, 11.16, 4.31): one instance, SQLite, the folder of the fixture."""
import http.client
import time

from harness.lab import KEY_SPECS
from harness.prefix_proxy import PrefixProxy

from .common import expect, expect_equal, scenario, wait_for, api_code, host_result_states

GROUP = "volume"
KEX_MLKEM = "mlkem768x25519-sha256"
KEX_CURVE = "curve25519-sha256"


def pb(name: str) -> str:
    return "playbooks/%s.yml" % name


def start(ctx, playbook: str, mode: str, hosts, **kw):
    return ctx.page().start(ctx.volume(), pb(playbook), mode, list(hosts), **kw)


def finish(ctx, started, timeout: float = 150.0, inst=None) -> dict:
    return (inst or ctx.volume()).client().wait_run(started.id, timeout=timeout)


def sleeping(lab, host: str) -> bool:
    """True when the host runs a `sleep` of a playbook: the run is past its first contact."""
    return lab.docker.exec(lab.host(host), ["pgrep", "-x", "sleep"], check=False).code == 0


def wait_sleeping(ctx, host: str, timeout: float = 90.0) -> None:
    wait_for(lambda: sleeping(ctx.lab, host), timeout, "the task sleep on %s" % host)


def wait_status(inst, run: str, status: str, timeout: float = 90.0) -> dict:
    return wait_for(lambda: (lambda r: r if r["status"] == status else None)(inst.client().get_run(run)), timeout, "status %s of %s" % (status, run))


def runner_processes(lab, inst) -> list:
    """The processes of a run that the container of an instance holds."""
    out = lab.docker.exec(inst.container, ["sh", "-c", "pgrep -af 'ansible-playbook|ssh-broker|ssh-signer' | grep -v pgrep || true"], check=False).out
    return [line for line in out.splitlines() if line.strip()]


def kex_of(rec: dict) -> dict:
    return rec.get("kex", {})


@scenario("volume.check", GROUP)
def check(ctx):
    """A Check reaches two hosts: the page signs, the key and the channel stay in the page, the record is complete."""
    inst = ctx.volume()
    st = start(ctx, "status", "check", ["host-a", "host-b"])
    expect_equal(st.answer["hosts"], ["host-a", "host-b"], "hosts of the answer")
    expect_equal(sorted(u["host"] for u in st.answer["users"]), ["host-a", "host-b"], "users of the answer")
    expect_equal(st.answer["max_signatures"], 2 * 16, "max_signatures")
    rec = finish(ctx, st)
    expect_equal((rec["status"], rec.get("reason")), ("passed", None), "end of the Check")
    expect_equal(rec["mode"], "check", "mode")
    expect_equal(rec["key"]["fingerprint"], st.key["fingerprint"], "fingerprint of the key")
    expect_equal(rec["key"]["place"], "page", "place of the key")
    expect("channel_hash" in rec and "channel" not in rec, "the record holds the hash of the channel only")
    out = inst.client().output(st.id).decode()
    expect("banner file exists: False" in out, "the output shows the Check result")
    expect("--check" in rec["command"] and "--diff" in rec["command"], "the command of a Check has --check --diff")
    replies = st.page.replies(st.id)
    expect(len(replies) >= 2 and all("refused" not in r or r["refused"] is None for r in replies), "the page signed each request: %r" % replies)
    expect({r["host"] for r in replies} == {"host-a", "host-b"}, "the page signed for each host")
    states = host_result_states(inst.client().events(st.id))
    expect_equal(sorted(states), ["host-a", "host-b"], "hosts with a result")


@scenario("volume.kex_openssh_10_0", GROUP)
def kex_openssh_10(ctx):
    """A host of OpenSSH 10.0 records `mlkem768x25519-sha256` in `kex` (4.22, 4.35, 11.16)."""
    inst = ctx.volume()
    version = ctx.lab.docker.exec(ctx.lab.host("host-a"), ["sshd", "-V"], check=False)
    banner = (version.out + version.err)
    expect("OpenSSH_10.0" in banner, "the host image holds OpenSSH 10.0: %r" % banner[:80])
    st = start(ctx, "status", "check", ["host-a", "host-b"])
    rec = finish(ctx, st)
    expect_equal(rec["status"], "passed", "end of the Check")
    expect_equal(kex_of(rec), {"host-a": KEX_MLKEM, "host-b": KEX_MLKEM}, "kex of the record")
    ctx.lab.host_sshd_config("host-a", "LogLevel DEBUG1\n")
    again = finish(ctx, start(ctx, "status", "check", ["host-a"]))
    expect_equal(again["status"], "passed", "second Check")
    expect("kex: algorithm: mlkem768x25519-sha256" in ctx.lab.host_ssh_journal("host-a"), "sshd negotiated mlkem768x25519-sha256")


@scenario("volume.apply", GROUP)
def apply(ctx):
    """An Apply changes two hosts: a Run variable and a systemd unit reach them, and a second Apply changes the value."""
    lab = ctx.lab
    inst = ctx.volume()
    st = start(ctx, "deploy", "apply", ["host-a", "host-b"], values={"banner": "first banner"})
    rec = finish(ctx, st)
    expect_equal((rec["status"], rec.get("reason")), ("passed", None), "end of the Apply")
    expect("--check" not in rec["command"], "an Apply has no --check")
    for host in ("host-a", "host-b"):
        expect_equal(lab.host_file(host, "/etc/pupitre-acc/banner"), "first banner\n", "banner on %s" % host)
        active = lab.docker.exec(lab.host(host), ["systemctl", "is-active", "pupitre-acc-demo"], check=False).out.strip()
        expect_equal(active, "active", "the demo unit on %s" % host)
    st2 = start(ctx, "deploy", "apply", ["host-a"], values={"banner": "second banner"})
    rec2 = finish(ctx, st2)
    expect_equal(rec2["status"], "passed", "second Apply")
    expect_equal(lab.host_file("host-a", "/etc/pupitre-acc/banner"), "second banner\n", "banner after the second Apply")
    expect_equal(lab.host_file("host-b", "/etc/pupitre-acc/banner"), "first banner\n", "banner of the host that the second Apply left")
    stats = [e for e in inst.client().events(st2.id) if e.get("kind") == "stats"]
    expect(stats, "the run has the event stats")


@scenario("volume.stop", GROUP)
def stop(ctx):
    """A Stop ends a live Apply with `canceled`, ends its processes and gives its host back."""
    lab = ctx.lab
    inst = ctx.volume()
    st = start(ctx, "hold", "apply", ["host-a"], values={"hold_seconds": 120})
    wait_sleeping(ctx, "host-a")
    expect(runner_processes(lab, inst), "the run has processes on the runner node")
    inst.client().cancel_run(st.id)
    rec = finish(ctx, st, timeout=60)
    expect_equal(rec["status"], "canceled", "status after the Stop")
    wait_for(lambda: not runner_processes(lab, inst), 40, "the end of the processes of the run")
    st2 = start(ctx, "status", "apply", ["host-a"])
    expect_equal(finish(ctx, st2)["status"], "passed", "the host is free after the Stop")


@scenario("volume.busy_host", GROUP)
def busy_host(ctx):
    """An Apply on a busy host gets `409 host_busy` with the holder. A plain Check never waits for a hold (4.5)."""
    inst = ctx.volume()
    holder = start(ctx, "hold", "apply", ["host-a"], values={"hold_seconds": 120})
    wait_sleeping(ctx, "host-a")
    status, code, body = api_code(lambda: start(ctx, "deploy", "apply", ["host-a"], values={"banner": "x"}))
    expect_equal((status, code), (409, "host_busy"), "second Apply on a held host")
    expect_equal(body["hosts"], [{"host": "host-a", "run": holder.id}], "the holder in the answer")
    other = start(ctx, "status", "apply", ["host-b"])
    expect_equal(finish(ctx, other)["status"], "passed", "an Apply on another host runs")
    plain = start(ctx, "status", "check", ["host-a", "host-b"])
    expect_equal(finish(ctx, plain)["status"], "passed", "a plain Check runs on a held host")
    inst.client().cancel_run(holder.id)
    wait_status(inst, holder.id, "canceled", 60)
    again = start(ctx, "status", "apply", ["host-a"])
    expect_equal(finish(ctx, again)["status"], "passed", "the host is free after the end of the holder")


@scenario("volume.key_types", GROUP)
def key_types(ctx):
    """Each key type signs: `ssh-ed25519`, ECDSA P-256 and P-384, and `rsa-sha2-512` (4.22, 11.9)."""
    lab = ctx.lab
    inst = ctx.volume()
    lab.host_sshd_config("host-a", "LogLevel DEBUG3\n")
    seen = {}
    for name, _args, kind in KEY_SPECS:
        before = len(lab.host_ssh_journal("host-a").splitlines())
        st = start(ctx, "status", "check", ["host-a"], key_name=name)
        rec = finish(ctx, st)
        expect_equal((rec["status"], rec["key"]["type"]), ("passed", kind), "Check with the key %s" % name)
        expect(st.page.replies(st.id) and not any(r.get("refused") for r in st.page.replies(st.id)), "the page signed with %s" % name)
        lines = lab.host_ssh_journal("host-a").splitlines()[before:]
        accepted = [l for l in lines if l.startswith("Accepted publickey")]
        expect(accepted and rec["key"]["fingerprint"] in accepted[-1], "the host accepted the key %s: %r" % (name, accepted[-1:]))
        seen[name] = [l.split("pkalg ")[1].split()[0] for l in lines if "authenticated 1 pkalg " in l]
    expect_equal(
        seen, {"ed25519": ["ssh-ed25519"], "ecdsa256": ["ecdsa-sha2-nistp256"], "ecdsa384": ["ecdsa-sha2-nistp384"], "rsa": ["rsa-sha2-512"]},
        "the signature algorithm that sshd verified for each key",
    )


@scenario("volume.vault", GROUP)
def vault(ctx):
    """The vault password reaches the playbook, the scrubber hides it in the output and the events, a run with no seal is refused."""
    inst = ctx.volume()
    password = ctx.lab.vault_password
    status, code, _ = api_code(lambda: start(ctx, "vault/site", "check", ["host-a"], vault=False))
    expect_equal((status, code), (422, "invalid_run_request"), "a vault pair with no sealed inputs")
    st = start(ctx, "vault/site", "check", ["host-a"], vault=True)
    ctx.vault_runs.add(st.id)
    rec = finish(ctx, st)
    expect_equal((rec["status"], rec.get("reason")), ("passed", None), "end of the vault Check")
    expect_equal(rec.get("vault"), True, "the record says vault")
    out = inst.client().output(st.id).decode()
    expect("note: %s" % ctx.lab.vault_note in out, "the playbook decrypted the vault file")
    expect(password not in out, "the output holds the vault password")
    expect("copy: [secret]" in out, "the scrubber replaced the password: %r" % out[-600:])
    events = inst.client().events(st.id)
    import json
    text = json.dumps(events)
    expect(password not in text and password not in json.dumps(rec), "the events or the record hold the vault password")
    expect(any(e.get("kind") == "stats" for e in events), "the run has the event stats")


@scenario("volume.login_grace", GROUP)
def login_grace(ctx):
    """An `sshd` with a `LoginGraceTime` shorter than the page latency drops the connection: the host is `unreachable` and the run ends (11.16)."""
    lab = ctx.lab
    ctx.volume()
    lab.host_sshd_config("host-a", "LoginGraceTime 2\n")
    before = len(lab.host_ssh_journal("host-a").splitlines())
    # OpenSSH 9.8 and later does not close a connection at `LoginGraceTime`: it closes it after `LoginGraceTime` plus a
    # random time of up to 4 s. A fixed page delay of a few seconds is then no proof. The page holds its signature until
    # `sshd` has closed the connection, so the latency of the page is longer than the grace time at each run.
    st = start(ctx, "status", "check", ["host-a"], hold=True)
    started = time.monotonic()
    wait_for(lambda: st.page.status(st.id)["waiting"] >= 1, 60, "the sign request that the page holds")
    wait_for(
        lambda: any("Timeout before authentication" in line for line in lab.host_ssh_journal("host-a").splitlines()[before:]),
        30, "sshd to close the connection at its LoginGraceTime",
    )
    st.page.hold(st.id, False)
    rec = finish(ctx, st, timeout=150)
    took = time.monotonic() - started
    expect_equal(rec["status"], "failed", "the run with a slow page")
    states = host_result_states(ctx.volume().client().events(st.id))
    expect_equal(states.get("host-a"), "unreachable", "state of the host")
    expect(took < 120, "the run ended in %.0f s" % took)
    lab.host_sshd_config("host-a", "LoginGraceTime 120\n")
    ok = start(ctx, "status", "check", ["host-a"], sign_delay_ms=5000)
    expect_equal(finish(ctx, ok)["status"], "passed", "the same page latency with the usual LoginGraceTime")


@scenario("volume.page_lost", GROUP)
def page_lost(ctx):
    """The page closes during a run: the run holds, the relay is `detached` after 40 s, and the run ends `signer_lost` after the grace (4.24)."""
    lab = ctx.lab
    inst = ctx.volume()
    page = lab.page_client("lost")
    ctx.extra_pages.append(page)
    st = ctx.page().start(inst, pb("hold"), "apply", ["host-a"], values={"hold_seconds": 300}, page=page)
    wait_sleeping(ctx, "host-a")
    expect_equal(inst.client().get_run(st.id).get("relay", {}).get("state"), "attached", "relay with the page open")
    page.kill()
    closed = time.monotonic()
    rec = wait_for(lambda: (lambda r: r if r.get("relay", {}).get("state") == "detached" else None)(inst.client().get_run(st.id)), 90, "the relay `detached`")
    expect("stop_at" in rec["relay"], "the detached relay gives stop_at: %r" % rec["relay"])
    expect_equal(rec["status"], "running", "the run holds while the page is away")
    final = inst.client().wait_run(st.id, timeout=150)
    took = time.monotonic() - closed
    expect_equal((final["status"], final.get("reason")), ("canceled", "signer_lost"), "end of the run after the grace")
    expect(60 <= took <= 150, "signer_lost came %.0f s after the loss of the page (40 s + 60 s expected)" % took)
    wait_for(lambda: not runner_processes(lab, inst), 40, "the end of the processes of the run")
    again = start(ctx, "status", "apply", ["host-a"])
    expect_equal(finish(ctx, again)["status"], "passed", "the host is free after signer_lost")


@scenario("volume.host_waits", GROUP)
def host_waits(ctx):
    """A page that does not answer holds a new connection: the host waits for the sign timeout, then it is `unreachable` (11.16)."""
    inst = ctx.volume()
    st = start(ctx, "slow", "apply", ["host-a"], values={"hold_seconds": 10})
    wait_for(lambda: st.page.replies(st.id), 60, "the first signature")
    st.page.hold(st.id, True)
    began = time.monotonic()
    rec = finish(ctx, st, timeout=150)
    took = time.monotonic() - began
    expect_equal(rec["status"], "failed", "end of the run with a page that does not sign")
    expect_equal(host_result_states(inst.client().events(st.id)).get("host-a"), "unreachable", "state of the host")
    expect(25 <= took + 10 <= 120, "the wait ended after %.0f s" % took)
    status = st.page.status(st.id)
    expect(status["held"] and status["signed"] == 1, "the page signed one request and held the second: %r" % status)
    st.page.hold(st.id, False)


@scenario("volume.reload_reattaches", GROUP)
def reload_reattaches(ctx):
    """A reload of the page reattaches: a new page process with the channel and the key signs the next connection (11.12)."""
    lab = ctx.lab
    inst = ctx.volume()
    first = lab.page_client("tab-1")
    ctx.extra_pages.append(first)
    st = ctx.page().start(inst, pb("slow"), "apply", ["host-a"], values={"hold_seconds": 25}, page=first)
    wait_for(lambda: first.replies(st.id), 60, "the first signature")
    wait_sleeping(ctx, "host-a")
    after = first.status(st.id)["after"]
    first.kill()  # the tab closes
    second = lab.page_client("tab-2")
    ctx.extra_pages.append(second)
    key = lab.keys["ed25519"]
    reply = second.unlock(key["text"], key["passphrase"], ctx.page().policy(inst))
    expect_equal(reply["fingerprint"], st.key["fingerprint"], "the same key")
    second.start_relay(inst.base_url(), st.id, st.channel, reply["handle"], st.answer, 16, after=after)
    final = finish(ctx, st, timeout=120)
    expect_equal(final["status"], "passed", "the run after the reload")
    signed = [r for r in second.replies(st.id) if not r.get("refused")]
    expect(signed, "the page after the reload signed the second connection: %r" % second.replies(st.id))
    wrong = lab.page_client("tab-3")
    ctx.extra_pages.append(wrong)
    wrong_channel = wrong.new_channel()
    wrong_reply = wrong.unlock(key["text"], key["passphrase"], ctx.page().policy(inst))
    wrong.start_relay(inst.base_url(), st.id, wrong_channel["channel"], wrong_reply["handle"], st.answer, 16)
    event = wrong.wait_event(lambda e: e["event"] == "stopped" and e["run"] == st.id, 30)
    expect(event["reason"] in ("wrong_channel", "run_finished"), "a page with another channel is refused: %r" % event)


def adopt_check(ctx, hold_pb: str, slow_pb: str, vault: bool) -> None:
    lab = ctx.lab
    inst = ctx.volume()
    kept = start(ctx, hold_pb, "apply", ["host-a"], values={"hold_seconds": 40, "mark": "adopt"}, vault=vault)
    needs = start(ctx, slow_pb, "apply", ["host-b"], values={"hold_seconds": 40, "mark": "adopt"}, vault=vault)
    if vault:
        ctx.vault_runs.update((kept.id, needs.id))
    wait_sleeping(ctx, "host-a")
    wait_sleeping(ctx, "host-b")
    inst.kill("KILL")
    expect(runner_processes(lab, inst), "the children live after the kill of Pupitre")
    inst.restart()
    adopted = inst.client().get_run(kept.id)
    expect_equal((adopted["status"], adopted.get("reason")), ("running", None), "the adopted run after the restart")
    rec = inst.client().wait_run(kept.id, timeout=120)
    expect_equal((rec["status"], rec.get("reason")), ("passed", None), "the run that keeps its connection")
    expect_equal(kex_of(rec), {"host-a": KEX_MLKEM}, "the record keeps the method of the host")
    expect(lab.host_has_file("host-a", "/tmp/pupitre-acc-hold-end-adopt"), "the playbook ran to its end on the host")
    other = inst.client().wait_run(needs.id, timeout=150)
    expect_equal((other["status"], other.get("reason")), ("failed", "host_failed"), "the run that needs a new connection")
    states = host_result_states(inst.client().events(needs.id))
    expect_equal(states.get("host-b"), "unreachable", "the host that lost its relay is unreachable")
    expect(not lab.host_has_file("host-b", "/tmp/pupitre-acc-slow-end-adopt"), "the second connection never opened")


@scenario("volume.adoption", GROUP)
def adoption(ctx):
    """A restart of Pupitre during runs adopts the child (4.31): a run with its connection open passes, one that needs a new connection fails."""
    adopt_check(ctx, "hold", "slow", vault=False)


@scenario("volume.adoption_vault", GROUP)
def adoption_vault(ctx):
    """The same restart with runs that have a vault password: the scrubber values come back from the private folder (4.26, 4.31)."""
    adopt_check(ctx, "vault/hold", "vault/slow", vault=True)


@scenario("volume.stored_key", GROUP)
def stored_key(ctx):
    """A stored key: the page stores it, lists it, opens it in another browser, and deletes it (11.5, 11.16)."""
    lab = ctx.lab
    inst = ctx.volume()
    client = inst.client()
    page = ctx.page().page
    key = lab.keys["ed25519"]
    policy = ctx.page().policy(inst)
    reply = page.call("unlock", text=key["text"], passphrase=key["passphrase"], policy=policy, store={"name": "acc-key", "createdAt": int(time.time())})
    expect("blob" in reply, "the page made a stored blob")
    client.put_key("acc-key", {"type": reply["type"], "public_key": reply["publicKey"], "fingerprint": reply["fingerprint"], "blob": reply["blob"]})
    items = client.list_keys()["items"]
    expect_equal([i["name"] for i in items], ["acc-key"], "the stored keys")
    expect("blob" not in items[0], "the list holds no blob")
    other = lab.page_client("browser-2")
    ctx.extra_pages.append(other)
    got = client.get_key("acc-key")
    opened = other.call("unlock", source="stored", blob=got["blob"], name="acc-key", passphrase=key["passphrase"], policy=policy)
    expect_equal(opened["fingerprint"], reply["fingerprint"], "the key opened in another browser")
    request = {"inventory": "lab", "playbook": pb("status"), "mode": "check", "hosts": ["host-a"], "vars": []}
    channel = other.new_channel()
    request["key"] = {"type": opened["type"], "public_key": opened["publicKey"], "place": "server"}
    request["channel_hash"] = channel["channel_hash"]
    answer = client.start_run(request).json()
    other.start_relay(inst.base_url(), answer["id"], channel["channel"], opened["handle"], answer, 16)
    rec = client.wait_run(answer["id"], timeout=120)
    expect_equal((rec["status"], rec["key"]["place"]), ("passed", "server"), "a run with the stored key")
    client.delete_key("acc-key")
    status, code, _ = api_code(lambda: client.get_key("acc-key"))
    expect_equal((status, code), (404, "not_found"), "the deleted key")


@scenario("volume.kex_curve_only", GROUP)
def kex_curve_only(ctx):
    """A host with only `curve25519-sha256`: `prefer` records it, `require` gives the reason `kex` and no sign request (4.22)."""
    lab = ctx.lab
    inst = ctx.volume()
    lab.host_sshd_config("host-b", "KexAlgorithms curve25519-sha256\n")
    st = start(ctx, "status", "check", ["host-a", "host-b"])
    rec = finish(ctx, st)
    expect_equal(rec["status"], "passed", "the Check with prefer")
    expect_equal(kex_of(rec), {"host-a": KEX_MLKEM, "host-b": KEX_CURVE}, "kex of the record with prefer")
    inst.kill("TERM")
    inst.write_config(runner={"ssh_kex_policy": "require"})
    inst.restart()
    try:
        st2 = start(ctx, "status", "check", ["host-b"])
        rec2 = finish(ctx, st2)
        expect_equal(rec2["status"], "failed", "the Check with require on a host with no post-quantum method")
        expect_equal(host_result_states(inst.client().events(st2.id)).get("host-b"), "unreachable", "state of the host")
        out = inst.client().output(st2.id).decode()
        expect("kex" in out, "the output names the reason kex: %r" % out[-500:])
        expect(not st2.page.replies(st2.id), "no sign request reached the page: %r" % st2.page.replies(st2.id))
        expect(rec2.get("kex", {}).get("host-b") is None, "the record has no method for the host")
        ok = start(ctx, "status", "check", ["host-a"])
        expect_equal(finish(ctx, ok)["status"], "passed", "a post-quantum host with require")
    finally:
        inst.kill("TERM")
        inst.write_config(runner={})
        inst.options.pop("runner", None)
        inst.restart()


@scenario("volume.cap", GROUP)
def cap(ctx):
    """The cap of live runs: the third run gets `409 runner_busy` (4.6); a plain Check counts too."""
    inst = ctx.volume()
    inst.kill("TERM")
    inst.write_config(runner={"max_parallel": 2})
    inst.restart()
    try:
        one = start(ctx, "hold", "apply", ["host-a"], values={"hold_seconds": 120})
        two = start(ctx, "hold", "apply", ["host-b"], values={"hold_seconds": 120})
        status, code, body = api_code(lambda: start(ctx, "hold", "apply", ["host-c"], values={"hold_seconds": 5}))
        expect_equal((status, code, body.get("limit")), (409, "runner_busy", 2), "the third run")
        status, code, _ = api_code(lambda: start(ctx, "status", "check", ["host-c"]))
        expect_equal((status, code), (409, "runner_busy"), "a plain Check at the cap")
        inst.client().cancel_run(one.id)
        wait_status(inst, one.id, "canceled", 60)
        third = start(ctx, "status", "apply", ["host-c"])
        expect_equal(finish(ctx, third)["status"], "passed", "a run after a slot is free")
        inst.client().cancel_run(two.id)
    finally:
        inst.kill("TERM")
        inst.options.pop("runner", None)
        inst.write_config()
        inst.restart()


@scenario("volume.prefix_proxy", GROUP)
def prefix_proxy(ctx):
    """The page works behind a proxy that removes the prefix `/pupitre`: the shell, a static file and the API (5.2, 5.28)."""
    from urllib.parse import urljoin
    import re

    inst = ctx.volume()
    client = inst.client()
    with PrefixProxy("/pupitre", client.address, client.port) as proxy:
        def get(path: str):
            answer = http.client.HTTPConnection("127.0.0.1", proxy.port, timeout=30)
            answer.request("GET", path, headers={"Host": client.host_header})
            response = answer.getresponse()
            body = response.read()
            answer.close()
            return response.status, body

        status, shell = get("/pupitre/")
        expect_equal(status, 200, "the shell below the prefix")
        page = shell.decode()
        expect('<base href="./">' in page, "the shell has the base ./: %r" % page[:300])
        document = "http://example.invalid/pupitre/"
        refs = [r for r in re.findall(r'(?:href|src)="([^"]+)"', page) if not r.startswith("data:") and r != "./"]
        expect(len(refs) > 5, "the shell names its static files")
        for ref in refs:
            url = urljoin(urljoin(document, "./"), ref)
            expect(url.startswith("http://example.invalid/pupitre/static/"), "%s resolves below the prefix: %s" % (ref, url))
            path = url[len("http://example.invalid"):]
            expect_equal(get(path)[0], 200, "static file %s" % path)
        css = "/pupitre/static/%s/css/tokens.css" % re.search(r'name="pupitre-build" content="([0-9a-f]{12})"', page).group(1)
        expect_equal(get(css)[0], 200, css)
        status, session = get("/pupitre/api/session")
        expect_equal(status, 200, "the API through the prefix")
        expect("mode" in session.decode(), "the session answer is the document of 5.8")
        # The old failure: a page that asks `/static/...` at the root gets 404 from the proxy, which has no route there.
        expect_equal(get("/static/x/css/tokens.css")[0], 404, "a path outside the prefix")
        expect_equal(proxy.misses, ["GET /static/x/css/tokens.css"], "the only request outside the prefix is the probe")
