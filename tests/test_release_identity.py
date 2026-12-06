"""原生诊断必须拒绝与当前源码或最近构建不一致的 release。"""

import hashlib
import json
import runpy
import shutil
import sys
import tempfile
import unittest
from pathlib import Path
from subprocess import CompletedProcess
from unittest.mock import patch


SCRIPTS = Path(__file__).resolve().parents[1] / "scripts"


class ReleaseIdentityTests(unittest.TestCase):
    def setUp(self):
        workspace = tempfile.TemporaryDirectory()
        self.addCleanup(workspace.cleanup)
        self.root = Path(workspace.name)
        self.scripts = self.root / "scripts"
        self.scripts.mkdir()
        self.diagnostics = self.scripts / "run_native_diagnostics.py"
        shutil.copyfile(SCRIPTS / self.diagnostics.name, self.diagnostics)
        self.exe = self.root / "target/release/mailbox-app.exe"
        self.exe.parent.mkdir(parents=True)
        self.exe.write_bytes(b"sample release --diagnostic-sync")
        self.receipts = self.root / "artifacts/reliability"
        self.receipts.mkdir(parents=True)
        (self.root / "Cargo.toml").write_text("[workspace]\n", encoding="utf-8")
        self.manifest = {
            "source_sha256": "0" * 64,
            "binary_sha256": hashlib.sha256(self.exe.read_bytes()).hexdigest(),
            "capabilities": ["--diagnostic-sync", "--diagnostic-receipt"],
            "build_id": "recorded-build",
        }

    def assert_rejected_before_launch(self, expected):
        (self.receipts / "release-manifest.json").write_text(json.dumps(self.manifest), encoding="utf-8")
        with (
            patch.object(sys, "argv", [str(self.diagnostics), "--exe", str(self.exe)]),
            patch.object(sys, "path", [str(SCRIPTS), *sys.path]),
            patch("subprocess.run", side_effect=lambda *a, **kw: self.fail("诊断尝试启动过期 release")) as launch,
            self.assertRaisesRegex(SystemExit, expected),
        ):
            runpy.run_path(str(self.diagnostics), run_name="__main__")
        launch.assert_not_called()

    def write_receipt(self, build_id, status, exit_code):
        (self.receipts / "release-receipt.json").write_text(
            json.dumps([{"build_id": build_id, "status": status, "exit_code": exit_code}]),
            encoding="utf-8",
        )

    def test_matching_binary_and_manifest_do_not_hide_a_new_failed_build(self):
        self.write_receipt("later-build", "failed", 1)
        self.assert_rejected_before_launch("latest release build")

    def test_matching_binary_and_build_do_not_hide_changed_sources(self):
        self.write_receipt("recorded-build", "verified", 0)
        self.assert_rejected_before_launch("current source")

    def test_verified_release_can_launch_but_empty_diagnostic_still_fails(self):
        from scripts.release_identity import source_hash

        self.manifest["source_sha256"] = source_hash(self.root)
        (self.receipts / "release-manifest.json").write_text(json.dumps(self.manifest), encoding="utf-8")
        self.write_receipt("recorded-build", "verified", 0)
        with (
            patch.object(sys, "argv", [str(self.diagnostics), "--exe", str(self.exe)]),
            patch.object(sys, "path", [str(SCRIPTS), *sys.path]),
            patch("subprocess.run", return_value=CompletedProcess([], 0, stdout="")) as launch,
            self.assertRaises(SystemExit) as caught,
        ):
            runpy.run_path(str(self.diagnostics), run_name="__main__")
        launch.assert_called_once()
        self.assertEqual(caught.exception.code, 2)


if __name__ == "__main__":
    unittest.main()
