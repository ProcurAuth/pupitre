# SPDX-License-Identifier: MIT OR Apache-2.0
"""The configuration builder: it writes closed, literal files (part 6) and refuses a wrong profile."""
import re
import unittest

import support  # noqa: F401  (sets the path)
from harness import config as cfg


def attributes(text: str, block: str) -> dict:
    """The attributes of the first block `block { ... }` of a file that `build` wrote."""
    match = re.search(r"^%s \{\n(.*?)^\}" % re.escape(block), text, re.S | re.M)
    assert match, "no block %s" % block
    found = {}
    for line in match.group(1).splitlines():
        key, _, value = line.strip().partition("=")
        if key:
            found[key.strip()] = value.strip()
    return found


class BuildTest(unittest.TestCase):
    def test_both_profiles_have_a_runner_and_the_storage_of_their_profile(self):
        volume = cfg.build("volume", ["a.example.invalid"])
        postgres = cfg.build("postgres", ["a.example.invalid"])
        self.assertIn("sqlite {", volume)
        self.assertNotIn("postgres {", volume)
        self.assertIn("postgres {", postgres)
        self.assertNotIn("sqlite {", postgres)
        self.assertNotIn("lease_ttl", volume)  # C10: the keys exist only in the profile postgres
        self.assertIn("lease_ttl", postgres)
        self.assertIn("input_ttl", postgres)

    def test_a_wrong_profile_is_refused(self):
        with self.assertRaises(ValueError):
            cfg.build("sqlite", [])

    def test_secrets_are_files_never_clear_text(self):
        for profile in ("volume", "postgres"):
            text = cfg.build(profile, ["a.example.invalid"])
            self.assertIn("secret_key_file", text)
            self.assertNotRegex(text, r"(?m)^\s*(secret_key|password|user)\s*=")

    def test_the_overrides_replace_or_add_a_key(self):
        text = cfg.build("volume", ["a.example.invalid"], runner_overrides={"max_parallel": 2, "ssh_kex_policy": "require", "extra_key": 1})
        runner = attributes(text, "runner")
        self.assertEqual(runner["max_parallel"], "2")
        self.assertEqual(runner["ssh_kex_policy"], '"require"')
        self.assertEqual(runner["extra_key"], "1")
        self.assertEqual(text.count("max_parallel"), 1)

    def test_the_sandbox_and_execute_values_apply(self):
        text = cfg.build("volume", ["a.example.invalid"], execute=False, sandbox="none")
        runner = attributes(text, "runner")
        self.assertEqual(runner["execute"], "false")
        self.assertEqual(runner["sandbox"], '"none"')

    def test_an_instance_that_never_runs_has_no_key_of_the_runner_node(self):
        text = cfg.build("postgres", ["a.example.invalid"], execute=False, runner_overrides={"lease_ttl": "20s", "input_ttl": "10s"})
        runner = attributes(text, "runner")
        for key in cfg.RUNNER_NODE_KEYS:
            self.assertNotIn(key, runner)
        self.assertEqual(runner["input_ttl"], '"10s"')
        node = attributes(cfg.build("postgres", ["a.example.invalid"], runner_overrides={"lease_ttl": "20s"}), "runner")
        self.assertEqual(node["lease_ttl"], '"20s"')
        self.assertIn("secrets_dir", node)

    def test_the_allowed_hosts_are_listed(self):
        text = cfg.build("volume", ["one.example.invalid", "two.example.invalid"])
        self.assertIn('allowed_hosts = ["one.example.invalid", "two.example.invalid"]', text)

    def test_every_path_is_absolute_and_the_key_types_are_closed(self):
        text = cfg.build("volume", ["a.example.invalid"])
        for key in ("work_dir", "secrets_dir"):
            self.assertTrue(attributes(text, "runner")[key].startswith('"/'), key)
        self.assertEqual(set(cfg.KEY_TYPES), {"ed25519", "ecdsa-p256", "ecdsa-p384", "rsa"})

    def test_quote_escapes_a_text(self):
        self.assertEqual(cfg.quote('a"b\\c'), '"a\\"b\\\\c"')
        self.assertEqual(cfg.hcl_value(True), "true")
        self.assertEqual(cfg.hcl_value(["x", 1]), '["x", 1]')


if __name__ == "__main__":
    unittest.main()
