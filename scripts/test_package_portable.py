"""单文件载荷格式与损坏输入回归。"""

import hashlib
import json
import struct
import tempfile
import unittest
from pathlib import Path

import package_portable


def arm64_gui_exe() -> bytes:
    data = bytearray(512)
    data[:2] = b"MZ"
    struct.pack_into("<I", data, 60, 64)
    struct.pack_into("<4sHHIIIHH", data, 64, b"PE\0\0", 0xAA64, 1, 0, 0, 0, 112, 0)
    struct.pack_into("<H", data, 88, 0x20B)
    struct.pack_into("<H", data, 88 + 68, 2)
    struct.pack_into("<II", data, 200 + 16, 256, 256)
    return bytes(data)


class PortablePackageTest(unittest.TestCase):
    def setUp(self):
        self.portable = package_portable
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.root = Path(self.directory.name)
        self.base = self.root / "base.exe"
        self.base.write_bytes(arm64_gui_exe())
        self.output = self.root / "portable.exe"

    def pack(self):
        payload = {
            path: f"signed fixture input: {path}".encode()
            for path in self.portable.PAYLOAD_PATHS
        }
        self.portable.write_bundle(self.base, self.output, payload)

    def test_uses_exact_base_prefix_and_validates_every_file(self):
        self.pack()
        contents = self.output.read_bytes()
        self.assertEqual(self.base.read_bytes(), contents[:512])
        identity = self.portable.check_bundle(self.output)
        self.assertEqual(512, identity["base_bytes"])
        self.assertEqual(list(self.portable.PAYLOAD_PATHS), list(identity["payload"]))

    def test_rejects_truncation_and_tampering(self):
        self.pack()
        contents = self.output.read_bytes()
        self.output.write_bytes(contents[:-1])
        with self.assertRaisesRegex(ValueError, "载荷长度"):
            self.portable.check_bundle(self.output)
        self.output.write_bytes(contents[:-1] + bytes([contents[-1] ^ 1]))
        with self.assertRaisesRegex(ValueError, "校验失败"):
            self.portable.check_bundle(self.output)

    def test_requires_all_runtime_files(self):
        with self.assertRaisesRegex(ValueError, "完整"):
            self.portable.write_bundle(self.base, self.output, {"deid-server.exe": b"test"})
        self.assertFalse(self.output.exists())

    def test_uses_one_pinned_model_and_accepts_native_hybrid_vc_assets(self):
        vc_dir = self.root / "redist"
        vc_dir.mkdir()
        model_hashes = {"model_256.onnx": "digest-of-unused-bucket"}
        for name in self.portable.PAYLOAD_PATHS:
            if name == "models/manifest.json":
                continue
            if name.startswith("models/"):
                data = name.encode()
                path = self.root / name
                model_hashes[path.name] = hashlib.sha256(data).hexdigest()
            else:
                redist = "/" not in name and name.endswith(".dll")
                path = (vc_dir if redist else self.root) / name
                data = bytearray(arm64_gui_exe())
                if redist:
                    struct.pack_into("<H", data, 68, 0xA64E)
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(data)
        manifest = self.root / "models/manifest.json"
        manifest.write_text(json.dumps({"model_version": "known-v1", "files": model_hashes}), encoding="utf-8")
        payload = self.portable.local_runtime(self.root, vc_dir)
        packed_manifest = json.loads(payload["models/manifest.json"])
        self.assertEqual("known-v1", packed_manifest["model_version"])
        self.assertEqual({"labels.json", "model_128.onnx", "tokenizer.json"}, set(packed_manifest["files"]))
        (self.root / "models/model_128.onnx").write_bytes(b"changed")
        with self.assertRaisesRegex(ValueError, "模型清单校验失败"):
            self.portable.local_runtime(self.root, vc_dir)


if __name__ == "__main__":
    unittest.main()
