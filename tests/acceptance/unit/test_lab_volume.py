# SPDX-License-Identifier: MIT OR Apache-2.0
"""The volume of the laboratory: the source of `import-volume` has no write bit for the group and the other users (2.29)."""
import os
import stat
import tempfile
import unittest

import support  # noqa: F401  (sets the path)
from harness.lab import Lab


class VolumeModeTest(unittest.TestCase):
    def test_the_group_and_the_other_users_cannot_write_the_folder_or_a_file(self):
        with tempfile.TemporaryDirectory() as root:
            folder = os.path.join(root, "volume")
            os.makedirs(os.path.join(folder, "playbooks"))
            script = os.path.join(folder, "playbooks", "site.yml")
            with open(script, "w", encoding="utf-8") as handle:
                handle.write("---\n")
            os.chmod(folder, 0o775)
            os.chmod(os.path.join(folder, "playbooks"), 0o777)
            os.chmod(script, 0o664)
            Lab._remove_group_other_write(folder)
            for path in (folder, os.path.join(folder, "playbooks"), script):
                self.assertEqual(os.stat(path).st_mode & (stat.S_IWGRP | stat.S_IWOTH), 0, path)
                self.assertTrue(os.stat(path).st_mode & stat.S_IWUSR, path)
            self.assertEqual(os.stat(os.path.join(folder, "playbooks")).st_mode & 0o777, 0o755)


if __name__ == "__main__":
    unittest.main()
