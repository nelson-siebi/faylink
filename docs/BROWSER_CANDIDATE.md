# Browser link proposal (Chromium family, candidate)

Chrome, Edge and Chromium: load browser/chromium as an unpacked extension
in developer mode, copy the exact 32-letter extension ID, then build the native
host and explicitly register it for your browser and current OS user:

```sh
cargo build --locked -p faylink-desktop-model --bin faylink-browser-host
python scripts/register_browser.py chrome EXTENSION_ID target/debug/faylink-browser-host
```

On Windows append .exe. Other choices: edge, chromium. The registration grants
only that extension origin, with no wildcard. Use the genuine local source;
do not register binaries from untrusted locations. The default desktop profile
is required. Open desktop, right-click a direct HTTP(S) link, choose
"Proposer ce lien à Faylink", then click "Lien navigateur" in desktop and
review the URL and select a new destination. Nothing downloads without that
confirmation. No ordinary browser download is cancelled, no cookies or headers
are captured, and no network listener runs. Unsupported links remain in the
browser. Only one unreviewed proposal at once; the host refuses a second one.

Delete the host manifest and, on Windows, its per-user NativeMessagingHosts
registry key to remove registration; remove the extension in the browser.
The local inbox under ~/.faylink/browser-inbox is trusted user-only data. It
stores one direct URL until review. No query, fragment or credential URLs.
Do not share that directory. No Firefox, automatic cancellation/handoff, streaming, browser
store distribution or real browser UI acceptance yet. A real framed native-host
subprocess test covers rejection and single-slot behavior on Windows/Linux.

## Optional automatic proposals

Open the extension popup and grant the optional Downloads permission. Only new compatible safe, non-incognito HTTP(S) browser downloads are proposed; redirected, extension-originated and secret-bearing links are skipped. The native inbox still accepts one pending offer. The ordinary transfer is never paused, cancelled or changed. Confirm the URL and destination in Faylink only if you want a separate transfer; manually manage the browser copy. Revoke the permission in the popup to disable proposals. No history enumeration, cookies or host-wide permission. Node contract fixtures mock the browser API; browser UX acceptance remains open.

## Firefox candidate

A separate Firefox MV3 manifest shares exactly the Chromium background and
popup code. Build the unpacked pair from the repository:
```sh
python scripts/build_extensions.py --output target/extensions
```
Or use the packaged browser/firefox directory. In Firefox 140+, load its
manifest.json as a temporary add-on via about:debugging. Register the exact
fixed add-on ID (the native host accepts one ID, not a wildcard):
```sh
python scripts/register_browser.py firefox faylink-browser@local target/debug/faylink-browser-host
```
On Windows append .exe; the frozen registration utility can replace Python.
Firefox uses its own per-user manifest and allowed_extensions instead of
allowed_origins. Linux distribution-specific sandboxed browsers may require
additional native messaging configuration. Real Firefox acceptance, signing
and extension-store distribution remain pending; temporary installation is
not persistent after restarting Firefox. No automatic cancellation.

Enable "Ouvrir automatiquement les propositions du navigateur" in desktop to review eligible incoming links when the engine is ready. The dialog still requires explicit destination selection. Disable the setting to keep manual pickup. No browser transfer is paused, deleted or cancelled.
