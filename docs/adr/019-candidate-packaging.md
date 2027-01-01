# ADR-019 — Native CI candidate packages

Only after a runner passes its validation steps, build its native release
binary, execute --help as a smoke test, and package the executable with
documentation, the exact commit and architecture in BUILD.json, executable
SHA-256 and archive SHA-256. Linux/macOS use tar.gz with executable permission;
Windows uses ZIP. Artifact retention is 14 days.

These are CI candidates, not signed installers or production releases. No tag
or GitHub Release is created, and success on a single runner does not qualify
the whole milestone. Native CI runner architectures only; cross-built targets
and platform signatures/notarization require further work. SHA-256 detects
corruption but does not authenticate the publisher. No license is added.
