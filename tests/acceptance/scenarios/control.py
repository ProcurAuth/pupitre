# SPDX-License-Identifier: MIT OR Apache-2.0
"""The control of the search for secrets: a planted secret is found in each place that the search reads (8.12)."""
import os
import time

from harness import scan

from .common import expect, scenario

GROUP = "scan"


@scenario("scan.control", GROUP, scan=False)
def control(ctx):
    """The search finds a planted passphrase in a file of the state folder, in a process environment and in a command line, so a clean result is no accident."""
    lab = ctx.lab
    inst = ctx.volume()
    passphrase = lab.keys["ed25519"]["passphrase"]
    clean = scan.scan_instance(lab, inst, ctx.vault_runs)
    expect(clean == [], "the instance is clean before the plant: %r" % clean)
    planted = os.path.join(inst.folder, "runner", "planted.txt")
    with open(planted, "w", encoding="utf-8") as handle:
        handle.write("x " + passphrase + " y")
    try:
        found = scan.scan_instance(lab, inst, ctx.vault_runs)
        expect(any("planted.txt" in item for item in found), "the search misses a secret in a file: %r" % found)
    finally:
        os.remove(planted)
    # One process with the secret in its environment and in its command line.
    lab.docker.cmd(["exec", "--detach", "--env", "PLANTED=" + passphrase, inst.container, "sh", "-c", "sleep 60", passphrase])
    time.sleep(1)
    try:
        found = scan.scan_instance(lab, inst, ctx.vault_runs)
        expect(any("process environments" in item for item in found), "the search misses a secret in an environment: %r" % found)
        expect(any("process command lines" in item for item in found), "the search misses a secret in a command line: %r" % found)
    finally:
        lab.docker.exec(inst.container, ["sh", "-c", "pkill -f 'sleep 60' || true"], check=False)
    expect(scan.scan_instance(lab, inst, ctx.vault_runs) == [], "the instance is clean after the plant")
