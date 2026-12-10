# SPDX-License-Identifier: MIT OR Apache-2.0
"""The stages of a run that do not need the scenarios: the checks of the configuration files and the smoke test."""
import re

from . import config as cfg

VALID = "the configuration is valid"


def check_configs(lab, report) -> bool:
    """Run `check-config` and `print-config` of the built binary on both profiles (6.16, 6.22, 6.24).

    The files are read in a container that has the mounts of a real instance. Then the stage proves that the check is not
    empty: a file with a known defect stops `check-config` with the exit code 1 and an error that names the key (6.2).
    """
    good = True
    probe = lab.make_instance("cfg", "volume", execute=True)
    for profile in ("volume", "postgres") if lab.pg_files else ("volume",):
        name = "config %s: check-config" % profile
        folder = probe.folder
        text = lab.config_text("cfg", profile, True, {})
        _write(folder, text)
        result = probe.exec(["/opt/pupitre/pupitre", "check-config", "--config", cfg.CONFIG_PATH], check=False)
        if result.code == 0 and VALID in result.out:
            report.ok(name, "exit code 0")
        else:
            good = False
            report.fail(name, "exit code %d\n%s%s" % (result.code, result.out, result.err))
            continue
        shown = probe.exec(["/opt/pupitre/pupitre", "print-config", "--config", cfg.CONFIG_PATH], check=False)
        with open(lab.path("store-key", "store-key"), encoding="utf-8") as handle:
            key = handle.read()
        problems = []
        if shown.code != 0 and profile == "volume":
            problems.append("print-config exit code %d: %s" % (shown.code, shown.err))
        if key in shown.out or key in shown.err:
            problems.append("print-config shows the store key")
        if profile == "volume" and "storage.secret_key = <hidden>" not in shown.out and '"storage.secret_key":"<hidden>"' not in shown.out:
            problems.append("print-config does not hide storage.secret_key")
        if problems:
            good = False
            report.fail("config %s: print-config" % profile, "; ".join(problems))
        else:
            report.ok("config %s: print-config" % profile, "secrets hidden")
    _write(probe.folder, lab.config_text("cfg", "volume", True, {}))
    return check_bad_configs(lab, report, probe) and good


def _write(folder: str, text: str) -> None:
    import os

    with open(os.path.join(folder, "pupitre.hcl"), "w", encoding="utf-8") as handle:
        handle.write(text)


def check_bad_configs(lab, report, probe) -> bool:
    """A file with a known defect stops `check-config` with the exit code 1 (6.2)."""
    base = lab.config_text("cfg", "volume", True, {})
    cases = [
        ("an unknown attribute", base.replace("  ops_listen", "  bogus_key = 1\n  ops_listen", 1), "bogus_key"),
        ("the contradiction C2", base.replace("execute                  = true", "execute                  = false", 1), "execute"),
        ("a secret in clear text", base.replace('secret_key_file = "%s"' % cfg.STORE_KEY_PATH, 'secret_key = "%s"' % ("ab" * 32), 1), "secret_key"),
        ("a relative path", re.sub(r'work_dir( +)= "[^"]*"', r'work_dir\1= "runner"', base, count=1), "work_dir"),
    ]
    good = True
    for label, text, word in cases:
        _write(probe.folder, text)
        result = probe.exec(["/opt/pupitre/pupitre", "check-config", "--config", cfg.CONFIG_PATH], check=False)
        shown = result.out + result.err
        if text == base:
            report.fail("config: " + label, "the test did not change the file")
            good = False
        elif result.code == 1 and word in shown and ("ab" * 32) not in shown:
            report.ok("config: %s stops the start" % label, "exit code 1")
        else:
            good = False
            report.fail("config: %s stops the start" % label, "exit code %d\n%s" % (result.code, shown))
    _write(probe.folder, base)
    return good


def run_smoke(lab, report, ctx) -> bool:
    """Start the host containers and prove the lab: each host takes the key of each test type, with its pinned host key."""
    ctx.hosts()
    report.ok("hosts: systemd and sshd run", ", ".join(lab.host_keys))
    probe = lab.instances.get("cfg")
    good = True
    for host, (kind, blob) in sorted(lab.host_keys.items()):
        out = probe.exec(["ssh-keyscan", "-t", "ed25519", "host-%s.hosts.example.invalid" % host.split("-")[1]], check=False).out
        scanned = [l.split()[1:3] for l in out.splitlines() if l and not l.startswith("#")]
        if scanned != [[kind, blob]]:
            good = False
            report.fail("hosts: the host key of %s is the pinned key" % host, "scanned %r" % scanned)
    if good:
        report.ok("hosts: each host key is the pinned key", "ssh-keyscan from the runner image")
    return good
