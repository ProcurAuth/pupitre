# SPDX-License-Identifier: MIT OR Apache-2.0
"""The Python side of the page client: the key policy from the session, the container command, and the line protocol."""
import sys
import unittest

import support
from harness import page_client

SESSION = {"keys": {"types": ["ed25519", "rsa"], "require_passphrase": True, "min_kdf_rounds": 16, "rsa_min_bits": 3072}}


class PolicyTest(unittest.TestCase):
    def test_the_policy_follows_the_session(self):
        self.assertEqual(
            page_client.key_policy(SESSION),
            {"keyTypes": ["ed25519", "rsa"], "requirePassphrase": True, "minKdfRounds": 16, "rsaMinBits": 3072},
        )

    def test_no_rsa_bits_without_the_rsa_type(self):
        session = {"keys": {"types": ["ed25519"], "require_passphrase": False, "min_kdf_rounds": 16, "rsa_min_bits": 2048}}
        self.assertNotIn("rsaMinBits", page_client.key_policy(session))

    def test_the_container_has_no_published_port_and_the_label_of_the_run(self):
        command = page_client.docker_command("pupitre-acc-0a1b2c3d-page", "0a1b2c3d", "image:tag", "net", "/repo", 1000, 1000)
        self.assertEqual(command[:2], ["docker", "run"])
        self.assertNotIn("--publish", command)
        self.assertNotIn("-p", command)
        self.assertIn("pupitre-acc.run=0a1b2c3d", command)
        self.assertIn("/repo:/work:ro", command)
        self.assertEqual(command[-3:], ["image:tag", "node", page_client.SCRIPT])


FAKE_PAGE = r"""
import json, sys
for line in sys.stdin:
    msg = json.loads(line)
    if msg["op"] == "fail":
        print(json.dumps({"id": msg["id"], "ok": False, "code": "bad_key", "message": "no"}), flush=True)
    elif msg["op"] == "event":
        print(json.dumps({"event": "reply", "run": "r1", "n": 1, "host": "h"}), flush=True)
        print(json.dumps({"id": msg["id"], "ok": True}), flush=True)
    else:
        print(json.dumps({"id": msg["id"], "ok": True, "echo": msg}), flush=True)
"""


def stop(page):
    """End the fake process. The real client removes its container with `docker kill`."""
    page._proc.kill()
    page._proc.wait()
    for stream in (page._proc.stdin, page._proc.stdout, page._proc.stderr):
        stream.close()


class ProtocolTest(unittest.TestCase):
    def client(self):
        return page_client.PageClient([sys.executable, "-I", "-c", FAKE_PAGE], "fake").start()

    def test_a_call_gets_its_answer(self):
        page = self.client()
        try:
            result = page.call("ping", value=3)
            self.assertEqual(result["echo"]["value"], 3)
        finally:
            stop(page)

    def test_an_error_answer_raises_page_error(self):
        page = self.client()
        try:
            with self.assertRaises(page_client.PageError) as caught:
                page.call("fail")
            self.assertEqual(caught.exception.code, "bad_key")
        finally:
            stop(page)

    def test_events_are_kept_and_replies_are_listed(self):
        page = self.client()
        try:
            page.call("event")
            event = page.wait_event(lambda e: e.get("event") == "reply", 5)
            self.assertEqual(event["run"], "r1")
            self.assertEqual(len(page.replies("r1")), 1)
            self.assertEqual(page.replies("other"), [])
        finally:
            stop(page)

    def test_wait_event_times_out(self):
        page = self.client()
        try:
            with self.assertRaises(Exception):
                page.wait_event(lambda e: False, 0.3)
        finally:
            stop(page)


if __name__ == "__main__":
    unittest.main()
