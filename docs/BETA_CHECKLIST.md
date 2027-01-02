# Windows/Linux limited beta preparation

## Verified baseline
Commit dcc82d9a057db6097b8461cc013f5809106be9d1, [CI run 53288649934](https://github.com/nelson-siebi/faylink/actions/runs/53288649934), passed both required OS runners. This is a validated development-branch baseline; main promotion remains separate. GitHub Actions artifacts for this exact baseline:
- [Windows x64](https://github.com/nelson-siebi/faylink/actions/runs/53288649934/artifacts/18461809305)
- [Linux x64](https://github.com/nelson-siebi/faylink/actions/runs/53288649934/artifacts/18462690545)

These are unsigned candidate archives, not a public stable release. Artifact expiry and GitHub sign-in may apply. Download the appropriate archive and checksum from the exact CI run; verify SHA-256 and follow INSTALL_CANDIDATE.md. Use only a disposable profile and synthetic/authorized test files. Do not grant elevation or bypass OS trust warnings.

## Manual acceptance before public beta
- [ ] Verify package checksums, installation and removal as ordinary user on physical Windows and Linux systems.
- [ ] Fresh and existing profile: direct HTTP download, strong-validator resume after disconnect/restart, weak/changed source rejection, no overwrite, concurrent priority and rate control.
- [ ] Browser Chrome/Edge/Firefox: exact native registration, manual and opt-in proposal, original browser transfer intact, no cookie/header capture, unregister.
- [ ] Temporary HTTPS URL: masked private entry, no raw URL in disk catalog/queue/logs, same exact URL required on resume, expired URL error, no session cookie harvesting.
- [ ] Optional media/FTP lane: actual authorized clear HLS/DASH playback with known fixtures; FTPS certificate failure and interoperability; interrupted FTP no output; cancellation and close, no conflict with existing destination.
- [x] Hosted synthetic 2 GiB interruption and ten-file concurrent benchmark completed on the validated baseline; [raw benchmark artifact](https://github.com/nelson-siebi/faylink/actions/runs/53288649934/artifacts/18461593222).
- [ ] Repeat performance checks on physical systems and real authorized network sources.
- [ ] Independent security review, dependency audit, signing and origin verification; confirm licenses prior to redistribution.
- [ ] Record OS/version, exact commit, archive checksum, result and diagnostic codes without URLs or secrets; triage blockers before release.

macOS is explicitly deferred. No automatic public release until owner acceptance and required gates. The development branch includes additional experimental features only after its own CI passes.
