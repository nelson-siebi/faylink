"""Tk smoke test with the real engine and bridge; requires a display."""
import os
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))


@unittest.skipUnless(os.getenv("FAYLINK_TEST_DESKTOP_UI") == "1", "requires display and built binaries")
class DesktopUITest(unittest.TestCase):
    def test_new_url_filter_and_shutdown(self):
        import tkinter as tk
        from desktop import Desktop

        suffix = ".exe" if os.name == "nt" else ""
        fixture = subprocess.Popen([sys.executable, str(ROOT / "tests/fixtures/http_server.py"), "--port", "0"],
                                   stdout=subprocess.PIPE, text=True)
        try:
            base = fixture.stdout.readline().strip()
            with tempfile.TemporaryDirectory() as work:
                folder = Path(work)
                manifest = folder / "tasks.tsv"
                manifest.write_bytes(b"")
                destination = folder / "sample.bin"
                root = tk.Tk()
                root.withdraw()
                app = None
                try:
                    app = Desktop(root, SimpleNamespace(
                        manifest=manifest, queue_state=folder / "queue", max_tasks=2,
                        engine=ROOT / f"target/debug/faylink{suffix}",
                        bridge=ROOT / f"target/debug/faylink-desktop-bridge{suffix}"))

                    def until(condition, seconds=25):
                        expires = time.monotonic() + seconds
                        while not condition():
                            self.assertLess(time.monotonic(), expires, "UI did not reach expected state")
                            root.update()
                            time.sleep(0.03)

                    until(lambda: app.fresh and not app.busy)
                    self.assertEqual(len(app.rows), 0)
                    with patch("desktop.simpledialog.askstring", return_value=None) as private_prompt:
                        app.new_download(private=True)
                        self.assertEqual(private_prompt.call_args.kwargs["show"], "*")
                    self.assertEqual(manifest.read_bytes(), b"")
                    with patch("desktop.simpledialog.askstring", return_value=base + "/file"), \
                         patch("desktop.filedialog.asksaveasfilename", return_value=str(destination)):
                        app.new_download()
                    until(lambda: any(row["state"] == "Completed" for row in app.rows.values()))
                    key = next(iter(app.rows))
                    self.assertEqual(destination.read_bytes(), bytes(range(256)) * 32)
                    self.assertEqual(app.tree.item(key, "values")[0], "sample.bin")
                    self.assertEqual(app.tree.item(key, "values")[3], "100%")
                    app.filter.current(1)
                    app.draw_rows()
                    self.assertFalse(app.tree.get_children())
                    app.filter.current(3)
                    app.draw_rows()
                    self.assertEqual(app.tree.get_children(), (key,))
                    app.search.set("missing-name")
                    self.assertFalse(app.tree.get_children())
                    app.search.set("sample")
                    self.assertEqual(app.tree.get_children(), (key,))
                    until(lambda: not app.busy and app.fresh)
                    self.assertEqual(str(app.revoke.cget("state")), "disabled")
                    app.tree.selection_set(key)
                    app.selection()
                    app.action("forget")
                    until(lambda: app.fresh and not app.busy and key not in app.rows)
                    with patch("desktop.messagebox.askyesno", return_value=True):
                        app.revoke_link()
                    self.assertEqual(manifest.read_bytes(), b"")
                    self.assertEqual(destination.read_bytes(), bytes(range(256)) * 32)
                    # Exercise opt-in auto-open through the actual event loop.
                    app.browser_enabled = True
                    app.inbox = folder / "inbox"
                    app.inbox.mkdir()
                    proposed = folder / "proposed.bin"
                    (app.inbox / "pending").write_text(base + "/file")
                    with patch("desktop.simpledialog.askstring", return_value=base + "/file"), \
                         patch("desktop.filedialog.asksaveasfilename", return_value=str(proposed)):
                        app.auto_browser_review.set(True)
                        until(lambda: any(row["state"] == "Completed" for row in app.rows.values()))
                    self.assertEqual(proposed.read_bytes(), bytes(range(256)) * 32)
                    self.assertFalse((app.inbox / "pending").exists())
                    from http_server import HLS_A, HLS_B
                    video = folder / "video.ts"
                    with patch("desktop.simpledialog.askstring", return_value=base + "/hls/index.m3u8"), \
                         patch("desktop.filedialog.asksaveasfilename", return_value=str(video)), \
                         patch("desktop.messagebox.askyesno", return_value=False):
                        app.extra_download()
                    until(lambda: not app.extra.active)
                    self.assertEqual(video.read_bytes(), HLS_A + HLS_B)
                    self.assertIn("Terminé", app.extra_status.cget("text"))
                    self.assertEqual(app.extra.history()[0]["state"], "completed")
                    self.assertEqual(app.extra.history()[0]["bytes"], len(HLS_A + HLS_B))
                    app.search.set("")
                    app.filter.current(0)
                    app.draw_rows()
                    extra_key = f"extra:{app.extra.history()[0]['id']}"
                    self.assertTrue(app.tree.exists(extra_key))
                    app.tree.selection_set(extra_key)
                    app.selection()
                    self.assertEqual(str(app.buttons["pause"].cget("state")), "disabled")
                    self.assertEqual(str(app.buttons["resume"].cget("state")), "disabled")
                    app.close()
                    until(lambda: app.process.poll() is not None, seconds=40)
                    self.assertEqual(app.process.returncode, 0)
                finally:
                    if app:
                        app.extra.close()
                    if app and app.process.poll() is None:
                        app.process.kill()
                        app.process.wait(timeout=5)
                    try:
                        root.destroy()
                    except tk.TclError:
                        pass
        finally:
            fixture.kill()
            fixture.wait(timeout=5)
            fixture.stdout.close()


if __name__ == "__main__":
    unittest.main()
