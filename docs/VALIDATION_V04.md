# V0.4 validation checkpoint

- 161d411 (CI 53070737865): all three platforms green (portable SDK, persistent queue, local control).
- d49bd48 (CI 53071081126): async supervision tests, Clippy, Python tests and Linux stress pass on all applicable runners; rustfmt only failed and exact changes were applied.
- 8565cbb (CI 53071418892): Linux/macOS fully green, including native candidate artifact upload. Windows passed formatting, Clippy, Rust tests and actual named-pipe reconnect/manifest authorization test; Python package fixture failed only when simulating Unix tar executable permissions on Windows. The follow-up explicitly encodes tar permissions independently of host chmod; verify exact head.
- Same-user Windows reconnect is demonstrated. Cross-account/remote denial, separately installed SCM service, code signing and production security review are still outstanding.
- Keep main unchanged until the exact corrected candidate is green. V0.5 desktop seed has its own branch.
