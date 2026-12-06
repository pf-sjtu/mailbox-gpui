"""将已验收的 Windows ARM64 release 与本地脱敏运行时打包为一个 exe。

PE 磁盘节结束处依次追加 16 字节标记、u32 LE 索引长度、UTF-8 JSON 索引及文件。
文件按 portable_files.txt 固定顺序连续存放。此格式使用未签名的基础 exe。
"""

import argparse
import hashlib
import json
import os
import struct
import sys
import tempfile
from contextlib import contextmanager
from io import BytesIO
from pathlib import Path

from release_identity import verify_release, write_json


ROOT = Path(__file__).resolve().parents[1]
PAYLOAD_PATHS = tuple(
    (ROOT / "crates/service/src/ai/deid/portable_files.txt").read_text(encoding="utf-8").splitlines()
)
MAGIC = b"MAILBOX-PORT-v1\0"
MAX_INDEX_BYTES = 16_384
MAX_PAYLOAD_BYTES = 2 * 1024**3
ARM64 = 0xAA64
ARM64X = 0xA64E


def encode_json(value):
    return json.dumps(value, ensure_ascii=True, separators=(",", ":")).encode("utf-8")


def read_exact(stream, count):
    data = stream.read(count)
    if len(data) != count:
        raise ValueError("文件已截断")
    return data


def read_pe_header(stream):
    stream.seek(0)
    dos_header = read_exact(stream, 64)
    if dos_header[:2] != b"MZ":
        raise ValueError("无效 Windows PE 文件")
    stream.seek(struct.unpack_from("<I", dos_header, 60)[0])
    header = read_exact(stream, 24)
    if header[:4] != b"PE\0\0":
        raise ValueError("无效 PE 签名")
    machine, sections = struct.unpack_from("<HH", header, 4)
    return machine, sections, struct.unpack_from("<H", header, 20)[0]


def pe_image_end(stream):
    machine, sections, optional_size = read_pe_header(stream)
    if machine != ARM64 or not 1 <= sections <= 96 or optional_size < 70:
        raise ValueError("基础程序必须是有效的 ARM64 PE")
    optional_header = read_exact(stream, optional_size)
    if struct.unpack_from("<H", optional_header, 0)[0] != 0x20B:
        raise ValueError("基础程序必须是 PE32+")
    if struct.unpack_from("<H", optional_header, 68)[0] != 2:
        raise ValueError("基础程序必须使用 Windows GUI 子系统")
    end = stream.tell() + sections * 40
    for _ in range(sections):
        section = read_exact(stream, 40)
        size, start = struct.unpack_from("<II", section, 16)
        if size:
            end = max(end, start + size)
    return end


@contextmanager
def open_payload(source):
    with source.open("rb") if isinstance(source, Path) else BytesIO(source) as stream:
        yield stream


def hash_part(stream, size, destination=None, transport=None):
    digest = hashlib.sha256()
    while size:
        data = read_exact(stream, min(size, 1024 * 1024))
        digest.update(data)
        if destination is not None:
            destination.write(data)
        if transport is not None:
            transport.update(data)
        size -= len(data)
    return digest.hexdigest()


def verify_file_entry(entry, expected_path):
    if not isinstance(entry, dict) or set(entry) != {"path", "size", "sha256"}:
        raise ValueError("单文件索引项格式无效")
    if entry["path"] != expected_path or type(entry["size"]) is not int or entry["size"] <= 0:
        raise ValueError("单文件载荷路径或长度不合法")
    sha256 = entry["sha256"]
    if not isinstance(sha256, str) or len(sha256) != 64 or any(
        char not in "0123456789abcdef" for char in sha256
    ):
        raise ValueError("单文件载荷校验值格式不合法")


def check_bundle(bundle):
    transport = hashlib.sha256()
    with bundle.open("rb") as stream:
        base_bytes = pe_image_end(stream)
        stream.seek(0)
        base_sha256 = hash_part(stream, base_bytes, transport=transport)
        header = read_exact(stream, len(MAGIC) + 4)
        index_size = struct.unpack_from("<I", header, len(MAGIC))[0]
        if not header.startswith(MAGIC) or not 0 < index_size <= MAX_INDEX_BYTES:
            raise ValueError("单文件载荷头无效")
        index_bytes = read_exact(stream, index_size)
        index = json.loads(index_bytes)
        if not isinstance(index, dict) or set(index) != {"format", "files"} or index["format"] != 1:
            raise ValueError("单文件载荷版本无效")
        files = index["files"]
        if not isinstance(files, list) or len(files) != len(PAYLOAD_PATHS):
            raise ValueError("单文件载荷不完整")
        for entry, expected_path in zip(files, PAYLOAD_PATHS, strict=True):
            verify_file_entry(entry, expected_path)
        payload_bytes = sum(entry["size"] for entry in files)
        bundle_bytes = os.fstat(stream.fileno()).st_size
        if payload_bytes > MAX_PAYLOAD_BYTES or stream.tell() + payload_bytes != bundle_bytes:
            raise ValueError("单文件载荷长度不符")
        transport.update(header)
        transport.update(index_bytes)
        for entry in files:
            if hash_part(stream, entry["size"], transport=transport) != entry["sha256"]:
                raise ValueError(f"单文件载荷校验失败: {entry['path']}")
    return {
        "base_bytes": base_bytes,
        "base_sha256": base_sha256,
        "bundle_bytes": bundle_bytes,
        "bundle_sha256": transport.hexdigest(),
        "payload": {entry["path"]: entry["sha256"] for entry in files},
    }


def write_bundle(base, output, payload, *, base_sha256=None):
    if set(payload) != set(PAYLOAD_PATHS):
        raise ValueError("单文件载荷不完整")
    files = []
    for name in PAYLOAD_PATHS:
        with open_payload(payload[name]) as stream:
            stream.seek(0, os.SEEK_END)
            size = stream.tell()
            stream.seek(0)
            files.append({"path": name, "size": size, "sha256": hash_part(stream, size)})
    index = encode_json({"format": 1, "files": files})
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=output.parent, delete=False) as destination:
        pending = Path(destination.name)
        try:
            with base.open("rb") as source:
                base_bytes = pe_image_end(source)
                if base_bytes != os.fstat(source.fileno()).st_size:
                    raise ValueError("基础 exe 必须未签名且不带额外载荷")
                source.seek(0)
                if hash_part(source, base_bytes, destination) != base_sha256 and base_sha256 is not None:
                    raise ValueError("基础 exe 与已验收的发布清单不符")
            destination.write(MAGIC)
            destination.write(struct.pack("<I", len(index)))
            destination.write(index)
            for entry in files:
                with open_payload(payload[entry["path"]]) as stream:
                    if hash_part(stream, entry["size"], destination) != entry["sha256"] or stream.read(1):
                        raise ValueError(f"打包时载荷发生变化: {entry['path']}")
            destination.flush()
            os.fsync(destination.fileno())
            destination.close()
            result = check_bundle(pending)
            pending.replace(output)
            return result
        finally:
            destination.close()
            pending.unlink(missing_ok=True)


def local_runtime(deid_dir, vc_dll_dir):
    windows_dir = os.environ.get("SystemRoot")
    if windows_dir and vc_dll_dir.resolve().is_relative_to(Path(windows_dir).resolve()):
        raise ValueError("请提供官方 VC ARM64 redistributable 目录，不能使用 Windows 系统 DLL")
    crt_names = {"MSVCP140.dll", "MSVCP140_1.dll", "VCRUNTIME140.dll"}
    paths = {}
    for name in PAYLOAD_PATHS:
        if name == "models/manifest.json":
            continue
        path = (vc_dll_dir if name in crt_names else deid_dir) / name
        if not path.is_file():
            raise ValueError(f"缺少单文件运行时组件: {name}")
        if name.lower().endswith((".dll", ".exe")):
            with path.open("rb") as stream:
                compatible = {ARM64, ARM64X} if name in crt_names else {ARM64}
                if read_pe_header(stream)[0] not in compatible:
                    raise ValueError(f"运行时组件必须是 ARM64: {name}")
        paths[name] = path
    source = json.loads((deid_dir / "models/manifest.json").read_text(encoding="utf-8"))
    if not isinstance(source, dict):
        raise ValueError("脱敏模型清单无效")
    version = source.get("model_version")
    hashes = source.get("files")
    if not isinstance(version, str) or not version.strip() or not isinstance(hashes, dict):
        raise ValueError("脱敏模型清单无效")
    selected = {}
    for name, path in paths.items():
        if name.startswith("models/"):
            with path.open("rb") as stream:
                digest = hashlib.file_digest(stream, "sha256").hexdigest()
            if digest != hashes.get(path.name):
                raise ValueError(f"脱敏模型清单校验失败: {name}")
            selected[path.name] = digest
    paths["models/manifest.json"] = encode_json({**source, "files": selected})
    return paths


def main():
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--deid-dir", type=Path, default=ROOT / "target/release/deid")
    parser.add_argument("--vc-dll-dir", type=Path, help="官方 VC ARM64 redistributable CRT DLL 目录")
    parser.add_argument("--check", action="store_true", help="只验收现有单文件和当前正式版本")
    args = parser.parse_args()
    if not args.check and args.vc_dll_dir is None:
        parser.error("打包需要 --vc-dll-dir")
    base = ROOT / "target/release/mailbox-app.exe"
    bundle = ROOT / "target/release/portable/mailbox-app.exe"
    artifacts = ROOT / "artifacts/reliability"
    try:
        release = verify_release(ROOT, base, "--diagnostic-sync")
        assets = json.loads((artifacts / "release-assets.json").read_text(encoding="utf-8"))
        if not assets.get("passed") or assets.get("binary_sha256") != release["binary_sha256"]:
            raise ValueError("基础 exe 的内嵌前端资源尚未通过验收")
        if args.check:
            result = check_bundle(bundle)
        else:
            result = write_bundle(
                base, bundle, local_runtime(args.deid_dir, args.vc_dll_dir),
                base_sha256=release["binary_sha256"],
            )
        if result["base_sha256"] != release["binary_sha256"]:
            raise ValueError("单文件中的基础 exe 与已验收的发布版本不一致")
        report = {**result, "build_id": release["build_id"], "index_assets": assets["index_assets"]}
        write_json(artifacts / "portable-release.json", report)
    except (OSError, ValueError) as error:
        parser.exit(1, f"单文件验收失败: {error}\n")
    print(json.dumps(report, ensure_ascii=True))


if __name__ == "__main__":
    main()
