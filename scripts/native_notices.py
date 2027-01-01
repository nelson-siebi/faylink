"""Opt-in best-effort desktop notifications; never include URLs or filenames."""
import os
import queue
import shutil
import subprocess
import sys
import threading

WINDOWS_NOTIFY = r"""
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
$icon = New-Object System.Windows.Forms.NotifyIcon
try {
    $icon.Icon = [System.Drawing.SystemIcons]::Information
    $icon.Visible = $true
    $icon.BalloonTipTitle = 'Faylink'
    $icon.BalloonTipText = $env:FAYLINK_NOTICE_BODY
    $icon.ShowBalloonTip(4000)
    Start-Sleep -Seconds 5
} finally {
    $icon.Dispose()
}
"""


def notice_summary(notices, dropped=0):
    counts = {"Completed": 0, "Failed": 0, "NeedsReview": 0}
    for notice in notices:
        kind = notice.get("kind")
        if kind in counts:
            counts[kind] += 1
    parts = []
    for kind, label in (("Completed", "terminé(s)"), ("Failed", "en échec"), ("NeedsReview", "à vérifier")):
        if counts[kind]:
            parts.append(f"{counts[kind]} téléchargement(s) {label}")
    if dropped:
        parts.append(f"{int(dropped)} notification(s) non affichée(s)")
    return " · ".join(parts)


def child_environment():
    env = os.environ.copy()
    # PyInstaller prepends its private library directory; unrelated native
    # programs should use the original system library search path instead.
    if getattr(sys, "frozen", False) and os.name != "nt":
        original = env.pop("LD_LIBRARY_PATH_ORIG", None)
        if original is None:
            env.pop("LD_LIBRARY_PATH", None)
        else:
            env["LD_LIBRARY_PATH"] = original
    return env


def deliver(body):
    if not body:
        return False
    try:
        if os.name == "nt":
            executable = shutil.which("powershell.exe")
            if not executable:
                return False
            subprocess.run([executable, "-NoProfile", "-NonInteractive", "-Command", WINDOWS_NOTIFY],
                           env=dict(child_environment(), FAYLINK_NOTICE_BODY=body), timeout=10, check=True,
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                           creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
        else:
            executable = shutil.which("notify-send")
            if not executable:
                return False
            subprocess.run([executable, "--app-name=Faylink", "Faylink", body], timeout=5, check=True, env=child_environment(),
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        return True
    except (OSError, subprocess.SubprocessError):
        return False


class NativeNotices:
    def __init__(self):
        self.pending = queue.Queue(maxsize=1)
        threading.Thread(target=self._worker, daemon=True).start()

    def offer(self, notices, dropped=0):
        summary = notice_summary(notices, dropped)
        if not summary:
            return
        try:
            self.pending.put_nowait(summary)
        except queue.Full:
            # In-app notices remain authoritative even if the OS channel is busy.
            pass

    def _worker(self):
        while True:
            deliver(self.pending.get())
