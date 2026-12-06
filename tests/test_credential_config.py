"""凭据维护脚本的版本兼容测试，不访问真实凭据。"""

import sys
import unittest
from pathlib import Path
from unittest.mock import patch

SCRIPTS = Path(__file__).resolve().parents[1] / "scripts"
with patch.object(sys, "path", [str(SCRIPTS), *sys.path]):
    import credential_config as credentials


class CredentialConfigTests(unittest.TestCase):
    def setUp(self):
        self.base = "mailbox/test/oauth_access"
        self.values = {}

    def test_reads_legacy_and_committed_v2_chunks(self):
        for manifest, folder in [("v1:2", ""), ("v2:b:2", "b/")]:
            with self.subTest(manifest=manifest):
                self.values = {
                    self.base: f"mailbox-chunked:{manifest}",
                    f"{self.base}/{folder}c0": "first",
                    f"{self.base}/{folder}c1": "🧪last",
                }
                with patch.object(credentials, "_credential_lock"), patch.object(
                    credentials, "_read_raw", self.values.get
                ):
                    self.assertEqual(credentials.read_secret(self.base), "first🧪last")

    def test_missing_chunk_fails_without_returning_partial_secret(self):
        self.values = {
            self.base: "mailbox-chunked:v2:a:2",
            f"{self.base}/a/c0": "first",
        }
        with patch.object(credentials, "_credential_lock"), patch.object(
            credentials, "_read_raw", self.values.get
        ), self.assertRaises(ValueError):
            credentials.read_secret(self.base)

    def test_short_write_commits_before_cleaning_old_chunks(self):
        self.values = {
            self.base: "mailbox-chunked:v2:b:1",
            f"{self.base}/b/c0": "old",
        }
        operations = []

        def write_raw(target, username, secret):
            operations.append(("write", target))
            self.values[target] = secret

        def delete_raw(target):
            operations.append(("delete", target))
            return self.values.pop(target, None) is not None

        with patch.object(credentials, "_credential_lock"), patch.object(
            credentials, "_write_raw", write_raw
        ), patch.object(credentials, "_read_raw", self.values.get), patch.object(
            credentials, "_delete_raw", delete_raw
        ):
            credentials.write_secret(self.base, "test", "new")
        self.assertEqual(operations[:3], [
            ("write", f"{self.base}/chunks"),
            ("write", self.base),
            ("delete", f"{self.base}/b/c0"),
        ])
        self.assertEqual(self.values, {self.base: "new"})

    def test_post_commit_cleanup_failure_keeps_recovery_index(self):
        self.values = {
            self.base: "mailbox-chunked:v1:1",
            f"{self.base}/c0": "old",
            f"{self.base}/a/c0": "interrupted",
            f"{self.base}/chunks": "0:1:0",
        }

        def write_raw(target, username, secret):
            self.values[target] = secret

        with patch.object(credentials, "_credential_lock"), patch.object(
            credentials, "_write_raw", write_raw
        ), patch.object(credentials, "_read_raw", self.values.get), patch.object(
            credentials, "_delete_raw", side_effect=OSError()
        ):
            credentials.write_secret(self.base, "test", "new")
        self.assertEqual(self.values[self.base], "new")
        self.assertEqual(self.values[f"{self.base}/chunks"], "1:1:0")

    def test_deletion_clears_uncommitted_and_unindexed_legacy_chunks(self):
        self.values = {
            f"{self.base}/c63": "legacy orphan",
            f"{self.base}/a/c3": "interrupted",
            f"{self.base}/chunks": "0:4:0",
            "mailbox/unrelated/oauth_access": "keep",
        }

        def delete_raw(target):
            return self.values.pop(target, None) is not None

        with patch.object(credentials, "_credential_lock"), patch.object(
            credentials, "_read_raw", self.values.get
        ), patch.object(
            credentials, "_write_raw", lambda target, username, value: self.values.__setitem__(target, value)
        ), patch.object(credentials, "_delete_raw", delete_raw):
            self.assertTrue(credentials.delete_secret(self.base))
            self.assertFalse(credentials.delete_secret(self.base))
        self.assertEqual(self.values, {"mailbox/unrelated/oauth_access": "keep"})

    def test_legacy_literal_and_new_escaped_value_are_readable(self):
        self.values[self.base] = "mailbox-chunked:legacy-literal"
        with patch.object(credentials, "_credential_lock"), patch.object(
            credentials, "_read_raw", self.values.get
        ), patch.object(
            credentials, "_write_raw", lambda target, username, value: self.values.__setitem__(target, value)
        ), patch.object(credentials, "_delete_raw", lambda target: self.values.pop(target, None) is not None):
            self.assertEqual(credentials.read_secret(self.base), "mailbox-chunked:legacy-literal")
            for value in ["mailbox-chunked:v1:2", "mailbox-chunked:v2:a:2"]:
                credentials.write_secret(self.base, "test", value)
                self.assertEqual(credentials.read_secret(self.base), value)
