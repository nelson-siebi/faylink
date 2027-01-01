"""Build the two WebExtension manifests around one shared implementation."""
import argparse
import json
import shutil
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
COMMON = ("background.js", "popup.html", "popup.js", "icon.png")


def build(output):
    chromium = ROOT / "browser" / "chromium"
    for browser in ("chromium", "firefox"):
        target = output / browser
        target.mkdir(parents=True, exist_ok=False)
        for name in COMMON:
            shutil.copyfile(chromium / name, target / name)
        manifest = ROOT / "browser" / browser / "manifest.json"
        shutil.copyfile(manifest, target / "manifest.json")
        # Refuse drift between the browser manifests' permissions and version.
    chrome, firefox = [json.loads((output / name / "manifest.json").read_text(encoding="utf-8"))
                       for name in ("chromium", "firefox")]
    for key in ("version", "permissions", "optional_permissions", "action"):
        if chrome[key] != firefox[key]:
            raise ValueError("browser manifest mismatch: " + key)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    build(args.output)


if __name__ == "__main__":
    main()
