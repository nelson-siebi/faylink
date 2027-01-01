import hashlib
import importlib.util
import json
import tarfile
import tempfile
import unittest
import zipfile
from pathlib import Path

script = Path(__file__).resolve().parents[2] / "scripts" / "package.py"
spec = importlib.util.spec_from_file_location("faylink_package", script)
packager = importlib.util.module_from_spec(spec)
spec.loader.exec_module(packager)


class PackageTests(unittest.TestCase):
    def test_native_archives_and_integrity(self):
        for system in ("windows", "linux", "darwin"):
            with self.subTest(system=system), tempfile.TemporaryDirectory() as directory:
                root = Path(directory)
                binary = root / "binary"
                payload = b"test executable" * 100
                binary.write_bytes(payload)
                archive, checksum = packager.package(
                    binary, root / "out", "a" * 40, system=system, machine="x86_64"
                )
                self.assertEqual(
                    checksum.read_text().split()[0],
                    hashlib.sha256(archive.read_bytes()).hexdigest(),
                )
                executable = "faylink.exe" if system == "windows" else "faylink"
                if system == "windows":
                    with zipfile.ZipFile(archive) as zip_file:
                        meta = json.loads(zip_file.read("BUILD.json"))
                        self.assertEqual(zip_file.read(executable), payload)
                else:
                    with tarfile.open(archive) as tar:
                        meta = json.loads(tar.extractfile("BUILD.json").read())
                        self.assertEqual(tar.extractfile(executable).read(), payload)
                        self.assertEqual(tar.getmember(executable).mode, 0o755)
                        self.assertEqual(tar.getmember("BUILD.json").mode, 0o644)
                self.assertEqual(meta["sha256"], hashlib.sha256(payload).hexdigest())
                self.assertEqual(meta["commit"], "a" * 40)
                self.assertTrue(meta["candidate"])

    def test_desktop_archive_has_bridge_and_launcher(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            binary = root / "engine"
            bridge = root / "bridge"
            binary.write_bytes(b"engine")
            bridge.write_bytes(b"bridge")
            archive, _ = packager.package(
                binary, root / "out", "b" * 40,
                system="linux", machine="x86_64", desktop_bridge=bridge
            )
            with tarfile.open(archive) as tar:
                meta = json.loads(tar.extractfile("BUILD.json").read())
                name = meta["desktop"]["bridge"]
                self.assertEqual(tar.getmember(name).mode, 0o755)
                self.assertEqual(tar.extractfile(name).read(), b"bridge")
                self.assertEqual(meta["desktop"]["bridge_sha256"], hashlib.sha256(b"bridge").hexdigest())
                launcher = tar.extractfile("desktop.py").read()
                self.assertEqual(meta["desktop"]["launcher_sha256"], hashlib.sha256(launcher).hexdigest())

    def test_reject_invalid_commit(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            binary = root / "binary"
            binary.write_bytes(b"fixture")
            with self.assertRaises(ValueError):
                packager.package(binary, root / "dist", "../invalid")


if __name__ == "__main__":
    unittest.main()
