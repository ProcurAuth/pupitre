# SPDX-License-Identifier: MIT OR Apache-2.0
"""The Docker wrapper, with a fake `docker` program: names, labels, cleanup, and the rule that it removes only its own."""
import os
import unittest

import support
from harness import dockerctl


class FakeDockerCase(unittest.TestCase):
    def setUp(self):
        self.tmp = support.temp_dir()
        self.folder = self.tmp.name
        self.log = os.path.join(self.folder, "calls")
        self.old_path = os.environ.get("PATH", "")
        os.environ["PATH"] = self.folder + os.pathsep + self.old_path

    def tearDown(self):
        os.environ["PATH"] = self.old_path
        self.tmp.cleanup()

    def install(self, body: str = "exit 0") -> None:
        support.fake_docker(self.folder, 'echo "$@" >> "%s"\n%s' % (self.log, body))

    def calls(self) -> list:
        with open(self.log, encoding="utf-8") as handle:
            return [line.strip() for line in handle]


class NamesTest(FakeDockerCase):
    def test_the_run_id_has_eight_hexadecimal_characters(self):
        for bad in ("", "1234567", "123456789", "ABCDEF01", "1234567g"):
            with self.assertRaises(ValueError):
                dockerctl.Docker(bad)
        self.assertEqual(dockerctl.Docker("0a1b2c3d").name("host-a"), "pupitre-acc-0a1b2c3d-host-a")

    def test_each_resource_has_the_prefix_and_the_label(self):
        self.install()
        docker = dockerctl.Docker("0a1b2c3d", lambda text: None)
        docker.network_create("net")
        docker.run("one", "image:tag", ["--rm"], ["sleep", "1"])
        docker.run_once("two", "image:tag", [], ["true"])
        calls = self.calls()
        self.assertIn("network create --label pupitre-acc.run=0a1b2c3d --internal pupitre-acc-0a1b2c3d-net", calls)
        self.assertTrue(any(c.startswith("create --name pupitre-acc-0a1b2c3d-one --label pupitre-acc.run=0a1b2c3d") for c in calls))
        self.assertTrue(any(c.startswith("run --rm --name pupitre-acc-0a1b2c3d-two --label pupitre-acc.run=0a1b2c3d") for c in calls))
        self.assertEqual(docker.containers, ["pupitre-acc-0a1b2c3d-one", "pupitre-acc-0a1b2c3d-two"])


class CleanupTest(FakeDockerCase):
    def test_cleanup_removes_only_what_the_wrapper_made(self):
        self.install()
        docker = dockerctl.Docker("0a1b2c3d", lambda text: None)
        docker.containers = ["pupitre-acc-0a1b2c3d-a", "pupitre-acc-0a1b2c3d-b"]
        docker.networks = ["pupitre-acc-0a1b2c3d-net"]
        self.assertEqual(docker.cleanup(), [])
        removed = [c for c in self.calls() if c.startswith("rm ") or c.startswith("network rm")]
        self.assertEqual(removed, ["rm --force --volumes pupitre-acc-0a1b2c3d-b", "rm --force --volumes pupitre-acc-0a1b2c3d-a", "network rm pupitre-acc-0a1b2c3d-net"])
        self.assertFalse(any(c.startswith(("volume prune", "system prune", "image rm", "container prune")) for c in self.calls()))

    def test_cleanup_reports_a_failure_but_not_a_missing_container(self):
        self.install('case "$1" in rm) echo "Error: No such container: x" >&2; exit 1;; network) echo "boom" >&2; exit 1;; esac')
        docker = dockerctl.Docker("0a1b2c3d", lambda text: None)
        docker.containers = ["pupitre-acc-0a1b2c3d-a"]
        docker.networks = ["pupitre-acc-0a1b2c3d-net"]
        problems = docker.cleanup()
        self.assertEqual(len(problems), 1)
        self.assertIn("network", problems[0])

    def test_a_volume_of_a_container_is_removed_with_it(self):
        self.install('case "$1" in inspect) echo \'[{"Type":"volume","Name":"pupitre-acc-vol"}]\';; esac')
        docker = dockerctl.Docker("0a1b2c3d", lambda text: None)
        docker.containers = ["pupitre-acc-0a1b2c3d-a"]
        docker.cleanup()
        self.assertIn("volume rm pupitre-acc-vol", self.calls())

    def test_leftovers_lists_by_label_and_by_name(self):
        self.install('case "$1 $2" in "ps --all") echo abc;; "container inspect") exit 0;; "network inspect") exit 1;; esac')
        docker = dockerctl.Docker("0a1b2c3d", lambda text: None)
        docker.containers = ["pupitre-acc-0a1b2c3d-a"]
        docker.networks = ["pupitre-acc-0a1b2c3d-net"]
        self.assertEqual(docker.leftovers(), ["container abc", "container pupitre-acc-0a1b2c3d-a"])

    def test_a_failed_command_raises_with_its_error(self):
        self.install('echo "bad thing" >&2; exit 3')
        docker = dockerctl.Docker("0a1b2c3d", lambda text: None)
        with self.assertRaises(dockerctl.DockerError) as caught:
            docker.cmd(["ps"])
        self.assertIn("bad thing", str(caught.exception))
        self.assertEqual(docker.cmd(["ps"], check=False).code, 3)

    def test_bytes_output_is_kept_as_it_is(self):
        self.install("printf '\\377\\000ab'")
        result = dockerctl.Docker("0a1b2c3d").cmd(["logs"], text=False)
        self.assertEqual(result.out_bytes, b"\xff\x00ab")


class WaitTest(unittest.TestCase):
    def test_wait_until_returns_the_value(self):
        counter = iter([0, 0, "ready"])
        self.assertEqual(dockerctl.wait_until(lambda: next(counter), 5, step=0.01), "ready")

    def test_wait_until_keeps_waiting_after_an_error_and_times_out(self):
        def boom():
            raise RuntimeError("not yet")

        with self.assertRaises(TimeoutError) as caught:
            dockerctl.wait_until(boom, 0.2, step=0.05, what="a service")
        self.assertIn("a service", str(caught.exception))


if __name__ == "__main__":
    unittest.main()
