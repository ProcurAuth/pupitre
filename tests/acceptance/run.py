#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""The runner of the acceptance tests (8.12). Python standard library only. Docker runs everything.

Use: python3 -I tests/acceptance/run.py --bin PATH [--stage STAGE]... [--scenario NAME]... [--require-server]

Stages: images, configs, smoke, scenarios. The default is all of them.
`--scenario` takes the name of a scenario, a glob such as `volume.*`, or the name of a group (`volume`, `postgres`,
`facts`, `sandbox`). `--list` prints them.
The scenarios need `pupitre serve`. A binary whose `serve` is a stub makes the harness skip the stage `scenarios` with a
message. With `--require-server`, such a binary is a failure.

The run makes only throwaway containers and one private network with the prefix `pupitre-acc-<run>-`. It removes them at
the end, also after an error, and it checks that nothing is left. It leaves the local images `pupitre-acc-host` and
`pupitre-acc-runner` as a build cache. `--remove-images` removes them. `--cleanup RUN` removes what the run RUN left
after a kill of the runner.
"""
import argparse
import os
import secrets
import signal
import sys
import traceback

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)

from harness import stages  # noqa: E402
from harness.dockerctl import Docker  # noqa: E402
from harness.lab import Lab  # noqa: E402
from harness.report import Report  # noqa: E402
import scenarios  # noqa: E402

ALL_STAGES = ("images", "configs", "smoke", "scenarios")


def log(text: str) -> None:
    print("      " + text, file=sys.stderr, flush=True)


def cleanup_run(run_id: str) -> int:
    """Remove the containers and the networks that carry the label of the run `run_id`. Nothing else."""
    docker = Docker(run_id, log)
    label = "label=pupitre-acc.run=%s" % run_id
    containers = docker.cmd(["ps", "--all", "--quiet", "--filter", label], check=False).out.split()
    networks = docker.cmd(["network", "ls", "--quiet", "--filter", label], check=False).out.split()
    for item in containers:
        docker.cmd(["rm", "--force", "--volumes", item], check=False)
    for item in networks:
        docker.cmd(["network", "rm", item], check=False)
    print("removed %d containers and %d networks of the run %s" % (len(containers), len(networks), run_id))
    return 0


def server_is_stub(binary: str) -> bool:
    """True when `serve` of the binary is a stub: it ends at once with a message that holds the word `unimplemented`."""
    import subprocess

    try:
        out = subprocess.run([binary, "serve", "--config", "/nonexistent"], capture_output=True, text=True, timeout=20, check=False)
    except (OSError, subprocess.TimeoutExpired):
        return True
    return "unimplemented" in (out.stdout + out.stderr)


def main(argv: list) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--bin", help="The static binary of Pupitre (scripts/static.sh).")
    parser.add_argument("--stage", action="append", choices=ALL_STAGES, help="A stage to run. Repeat the option for more stages.")
    parser.add_argument("--scenario", action="append", help="A scenario, a glob or a group to run. Repeat the option for more.")
    parser.add_argument("--require-server", action="store_true", help="Fail, do not skip, when `serve` is a stub.")
    parser.add_argument("--remove-images", action="store_true", help="Remove the local images of the harness at the end.")
    parser.add_argument("--cleanup", metavar="RUN", help="Remove what the run RUN left, and stop.")
    parser.add_argument("--list", action="store_true", help="List the scenarios and stop.")
    args = parser.parse_args(argv)

    if args.cleanup:
        return cleanup_run(args.cleanup)
    if args.list:
        for name, group, text in scenarios.catalog():
            print("%-30s %-9s %s" % (name, group, text))
        return 0
    if not args.bin or not os.path.isfile(args.bin):
        parser.error("--bin must name the binary of Pupitre")
    stages_wanted = args.stage or list(ALL_STAGES)
    repo = os.path.dirname(os.path.dirname(HERE))

    def stop(_signal, _frame):
        raise KeyboardInterrupt

    signal.signal(signal.SIGTERM, stop)
    run_id = secrets.token_hex(4)
    report = Report()
    lab = Lab(repo, args.bin, run_id, log)
    ctx = scenarios.Context(lab, args, log)
    print("run %s" % run_id, flush=True)
    try:
        if "scenarios" in stages_wanted and server_is_stub(args.bin):
            message = "serve of the binary is a stub"
            if args.require_server:
                report.fail("scenarios", message + " and --require-server is set")
                stages_wanted = [s for s in stages_wanted if s != "scenarios"]
            else:
                report.skip("scenarios", message)
                stages_wanted = [s for s in stages_wanted if s != "scenarios"]
        if _build(lab, report):
            report.ok("images: build the host and the runner image", "%s, %s" % (lab.host_image, lab.runner_image))
            if any(s in stages_wanted for s in ("configs", "smoke", "scenarios")):
                lab.prepare()
                if "configs" in stages_wanted:
                    stages.check_configs(lab, report)
                if "smoke" in stages_wanted and not report.failed:
                    stages.run_smoke(lab, report, ctx)
                if "scenarios" in stages_wanted and not report.failed:
                    ctx.run(report, args.scenario)
    except KeyboardInterrupt:
        report.fail("run", "interrupted")
    except Exception:  # a defect of the harness or of Docker: report it with the traceback, then clean up
        report.fail("run", traceback.format_exc())
    finally:
        problems = lab.close()
        if problems:
            report.fail("cleanup: no container, volume or network is left", "\n".join(problems))
        else:
            report.ok("cleanup: no container, volume or network is left", "run %s" % run_id)
        if args.remove_images:
            for tag in (lab.host_image, lab.runner_image):
                if tag:
                    lab.docker.remove_image(tag)
    print(report.summary())
    print_table(ctx.table)
    return 1 if report.failed else 0


def print_table(table: list) -> None:
    """The table of the scenarios: name, status and time."""
    if not table:
        return
    print("\nscenarios")
    for name, status, seconds, _detail in table:
        print("  %-34s %-5s %6.0fs" % (name, status, seconds))


def _build(lab: Lab, report: Report) -> bool:
    try:
        lab.build_images()
    except Exception:
        report.fail("images: build the host and the runner image", traceback.format_exc())
        return False
    return True


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
