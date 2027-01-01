"""Explicit per-user WebExtension native host registration."""
import argparse
import json
import os
import re
from pathlib import Path

HOST = "com.faylink.browser"
FIREFOX_ID = "faylink-browser@local"
PRODUCTS = {
    "chrome": ("Google/Chrome", "google-chrome"),
    "chromium": ("Chromium", "chromium"),
    "edge": ("Microsoft/Edge", "microsoft-edge"),
    "firefox": ("Mozilla", None),
}


def manifest(host, extension_id, browser="chrome"):
    host = Path(host).resolve(strict=True)
    if not host.is_file():
        raise ValueError("host executable required")
    base = {"name": HOST, "description": "Faylink browser link proposal",
            "path": str(host), "type": "stdio"}
    if browser == "firefox":
        if extension_id != FIREFOX_ID:
            raise ValueError("unexpected Firefox extension ID")
        base["allowed_extensions"] = [FIREFOX_ID]
    elif browser in PRODUCTS and re.fullmatch(r"[a-p]{32}", extension_id):
        base["allowed_origins"] = [f"chrome-extension://{extension_id}/"]
    else:
        raise ValueError("invalid Chromium extension ID")
    return base


def register(browser, host, extension_id):
    value = manifest(host, extension_id, browser)
    windows_key, linux_dir = PRODUCTS[browser]
    home = Path.home()
    profile = home / ".faylink"
    profile.mkdir(mode=0o700, exist_ok=True)
    (profile / "browser-inbox").mkdir(mode=0o700, exist_ok=True)
    if os.name == "nt":
        directory = profile / "native-hosts" / browser
    elif browser == "firefox":
        directory = home / ".mozilla" / "native-messaging-hosts"
    else:
        directory = Path(os.getenv("XDG_CONFIG_HOME", home / ".config")) / linux_dir / "NativeMessagingHosts"
    directory.mkdir(mode=0o700, parents=True, exist_ok=True)
    path = directory / f"{HOST}.json"
    if path.exists():
        if json.loads(path.read_text(encoding="utf-8")) != value:
            raise ValueError("existing host registration differs; remove it explicitly first")
    else:
        with path.open("x", encoding="utf-8") as stream:
            json.dump(value, stream, indent=2)
    if os.name == "nt":
        import winreg
        key_name = "Software\\" + windows_key.replace("/", "\\") + "\\NativeMessagingHosts\\" + HOST
        with winreg.CreateKey(winreg.HKEY_CURRENT_USER, key_name) as key:
            try:
                existing, _ = winreg.QueryValueEx(key, "")
            except FileNotFoundError:
                existing = None
            if existing not in (None, str(path)):
                raise ValueError("existing registry value differs; remove it explicitly first")
            winreg.SetValueEx(key, "", 0, winreg.REG_SZ, str(path))
    return path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("browser", choices=PRODUCTS)
    parser.add_argument("extension_id")
    parser.add_argument("host", type=Path)
    args = parser.parse_args()
    try:
        print(register(args.browser, args.host, args.extension_id))
    except (OSError, ValueError):
        parser.exit(1, "Registration failed: verify browser, extension ID, executable and existing registration.\n")


if __name__ == "__main__":
    main()
