import json
import importlib.util
import platform
import tempfile
import unittest
from pathlib import Path
import shutil

ROOT = Path(__file__).resolve().parents[2]


def module(name):
    spec = importlib.util.spec_from_file_location(name, ROOT / "scripts" / (name + ".py"))
    value = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(value)
    return value


class InstallTest(unittest.TestCase):
    def test_package_install_and_refuse_modified_files(self):
        installer, packager = module("install"), module("package")
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            for name in ("engine", "bridge", "host"):
                (root / name).write_bytes(name.encode())
            archive, _ = packager.package(root / "engine", root / "out", "c" * 40,
                                          system=platform.system().lower(), machine=platform.machine().lower(),
                                          desktop_bridge=root / "bridge", browser_host=root / "host")
            extracted = root / "extracted"
            shutil.unpack_archive(archive, extracted)
            target = installer.install_payload(extracted, root / "versions")
            self.assertEqual((target / "browser/chromium/manifest.json").read_bytes(),
                             (ROOT / "browser/chromium/manifest.json").read_bytes())
            self.assertEqual((target / "browser/firefox/background.js").read_bytes(),
                             (target / "browser/chromium/background.js").read_bytes())
            self.assertEqual(installer.install_payload(extracted, root / "versions"), target)
            (extracted / "desktop.py").write_text("altered")
            with self.assertRaises(ValueError):
                installer.install_payload(extracted, root / "other")
            self.assertFalse((root / "other").exists())

    def test_manifest_path_traversal_rejected(self):
        installer, packager = module("install"), module("package")
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            binary = root / "engine"
            binary.write_bytes(b"fixture")
            archive, _ = packager.package(binary, root / "out", "d" * 40, desktop_bridge=binary)
            extracted = root / "extracted"
            shutil.unpack_archive(archive, extracted)
            manifest = extracted / "BUILD.json"
            metadata = json.loads(manifest.read_text())
            metadata["files"]["../outside"] = "0" * 64
            manifest.write_text(json.dumps(metadata))
            with self.assertRaises(ValueError):
                installer.install_payload(extracted, root / "versions")
            self.assertFalse((root / "versions").exists())

    def test_standalone_package_and_launcher(self):
        installer, packager = module("install"), module("package")
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            import os
            suffix = ".exe" if os.name == "nt" else ""
            for name in ("engine", "bridge", "host"):
                (root / name).write_bytes(name.encode())
            frozen = root / "frozen"
            frozen.mkdir()
            for name in ("faylink-desktop", "faylink-setup", "faylink-register-browser"):
                (frozen / (name + suffix)).write_bytes(name.encode())
            archive, _ = packager.package(root / "engine", root / "out", "e" * 40,
                                          desktop_bridge=root / "bridge", browser_host=root / "host",
                                          frozen_dir=frozen)
            extracted = root / "extracted"
            shutil.unpack_archive(archive, extracted)
            target = installer.install_payload(extracted, root / "versions")
            self.assertEqual(installer.launch_command(target), [str(target / ("faylink-desktop" + suffix))])
            self.assertTrue(installer.load_metadata(target)["desktop"]["standalone"])
            (target / ("faylink-desktop" + suffix)).write_bytes(b"tampered")
            with self.assertRaises(ValueError):
                installer.launch_command(target)
