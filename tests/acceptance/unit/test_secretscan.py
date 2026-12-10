# SPDX-License-Identifier: MIT OR Apache-2.0
"""The search for secrets: it finds each form of a leak and it makes no false finding for a public key."""
import base64
import os
import shutil
import subprocess
import unittest

import support  # noqa: F401  (sets the path)
from harness import secretscan

KEY_TYPES = (("ed25519", ["-t", "ed25519"]), ("ecdsa", ["-t", "ecdsa", "-b", "256"]), ("rsa", ["-t", "rsa", "-b", "2048"]))


@unittest.skipUnless(shutil.which("ssh-keygen"), "ssh-keygen is not installed")
class KeyScanTest(unittest.TestCase):
    def make(self, args, folder):
        path = os.path.join(folder, "k")
        subprocess.run(["ssh-keygen", "-q"] + args + ["-N", "", "-C", "unit", "-f", path], check=True)
        with open(path, encoding="utf-8") as handle:
            plain = handle.read()
        with open(path + ".pub", encoding="utf-8") as handle:
            public = handle.read().strip()
        os.remove(path)
        os.remove(path + ".pub")
        return plain, public

    def test_each_secret_part_is_found_in_each_form(self):
        with support.temp_dir() as folder:
            for name, args in KEY_TYPES:
                plain, public = self.make(args, folder)
                parts = secretscan.key_secrets(plain)
                self.assertTrue(parts, name)
                scan = secretscan.Secrets()
                scan.add_key(name, plain, plain, public)
                for part in parts:
                    self.assertTrue(scan.find("raw", b"prefix " + part + b" suffix"), "%s raw" % name)
                    self.assertTrue(scan.find("hex", part.hex().encode()), "%s hex" % name)
                    for offset in range(3):
                        # The secret sits at any alignment in a longer stream: the base64 text of the stream holds it.
                        stream = os.urandom(offset) + part + os.urandom(7)
                        self.assertTrue(scan.find("base64", base64.b64encode(stream)), "%s base64 offset %d" % (name, offset))

    def test_a_line_of_the_key_file_is_a_finding(self):
        with support.temp_dir() as folder:
            plain, public = self.make(["-t", "ed25519"], folder)
            scan = secretscan.Secrets()
            scan.add_key("ed", plain, plain, public)
            line = [l for l in plain.splitlines() if len(l) >= 40 and not l.startswith("-----")][0]
            self.assertTrue(scan.find("file", ("x" + line + "x").encode()))

    def test_the_public_key_is_no_finding(self):
        with support.temp_dir() as folder:
            for name, args in KEY_TYPES:
                plain, public = self.make(args, folder)
                scan = secretscan.Secrets()
                scan.add_key(name, plain, plain, public)
                self.assertEqual(scan.find("public", public.encode()), [], name)
                self.assertEqual(scan.find("public", public.split()[1].encode()), [], name)

    def test_an_encrypted_key_is_refused_by_the_reader(self):
        with support.temp_dir() as folder:
            path = os.path.join(folder, "k")
            subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "pass-phrase-1", "-f", path], check=True)
            with open(path, encoding="utf-8") as handle:
                text = handle.read()
            with self.assertRaises(secretscan.KeyFormatError):
                secretscan.key_secrets(text)


class TextScanTest(unittest.TestCase):
    def test_a_text_secret_is_found_in_its_forms(self):
        scan = secretscan.Secrets()
        scan.add_text("the vault password", "pa$$w0rd\"quoted-secret")
        self.assertTrue(scan.find("raw", b"x pa$$w0rd\"quoted-secret y"))
        self.assertTrue(scan.find("json", b'{"a": "pa$$w0rd\\"quoted-secret"}'))
        self.assertTrue(scan.find("hex", "pa$$w0rd\"quoted-secret".encode().hex().encode()))
        self.assertEqual(scan.find("other", b"nothing of the secret"), [])

    def test_the_finding_names_the_secret_and_never_shows_it(self):
        scan = secretscan.Secrets()
        scan.add_text("the passphrase", "very-secret-value-1234")
        findings = scan.find("store", b"..very-secret-value-1234..")
        self.assertEqual(findings, ["store: the passphrase"])

    def test_a_short_pattern_is_ignored(self):
        scan = secretscan.Secrets()
        scan.add_text("short", "abc")
        self.assertEqual(scan.items, [])

    def test_find_in_tree_skips_what_the_caller_allows(self):
        scan = secretscan.Secrets()
        scan.add_text("the vault password", "tree-secret-value-1234")
        with support.temp_dir() as folder:
            os.makedirs(os.path.join(folder, "runs", "r1"))
            for name in ("output.log", "other.txt"):
                with open(os.path.join(folder, "runs", "r1", name), "w", encoding="utf-8") as handle:
                    handle.write("a tree-secret-value-1234 b")
            self.assertEqual(len(scan.find_in_tree(folder)), 2)
            self.assertEqual(scan.find_in_tree(folder, skip=("output.log",)), ["runs/r1/other.txt: the vault password"])
            self.assertEqual(scan.find_in_tree(folder, skip=lambda relative: relative.endswith(".log") or relative.endswith(".txt")), [])
            os.symlink(os.path.join(folder, "runs", "r1", "other.txt"), os.path.join(folder, "link"))
            self.assertEqual(len(scan.find_in_tree(folder, skip=("other.txt", "output.log"))), 0)


if __name__ == "__main__":
    unittest.main()
