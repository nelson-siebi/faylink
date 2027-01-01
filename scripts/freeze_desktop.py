"""Produce platform-local standalone launchers using the pinned build dependency."""
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def main():
    out = ROOT / "target" / "frozen"
    for source, name, mode in (
        ("desktop.py", "faylink-desktop", "--windowed"),
        ("install.py", "faylink-setup", "--console"),
        ("register_browser.py", "faylink-register-browser", "--console"),
    ):
        subprocess.run([sys.executable, "-m", "PyInstaller", "--noconfirm",
                        "--clean", "--onefile", mode, "--name", name,
                        "--distpath", str(out), "--workpath", str(out / "work"),
                        "--specpath", str(out / "spec"), str(ROOT / "scripts" / source)],
                       check=True, timeout=240)


if __name__ == "__main__":
    main()
