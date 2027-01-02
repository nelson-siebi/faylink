# Faylink

Universal adaptive download engine — a Nelsius project, independent and local-first.

**Status:** v0.2 local runtime (development; Linux/Windows validated). Faylink is a provisional brand. The repository contains an Apache-2.0 LICENSE.

## Start here
- [AI and contributor instructions](AGENTS.md)
- [Architecture V2 (reference)](docs/ARCHITECTURE_V2.md)
- [Project status](docs/PROJECT_STATUS.md)
- [Roadmap](docs/ROADMAP.md)
- [Architecture decisions](docs/DECISIONS.md)
- [Test strategy](docs/TEST_STRATEGY.md)
- [Handoff / reprise](docs/HANDOFF.md)
- [Original Gemini V1 (archive)](docs/archive/SPEC_V1_GEMINI.md)

The engine is intended to be modular, configurable, cross-platform and independent of UI and Nelsius services. No performance results or working releases yet.

## Development

Requires stable Rust and Python 3 for the local HTTP fixture. The domain and segment planner use only the standard library; config uses Serde and TOML. Dependencies are locked in Cargo.lock.

```sh
cargo build --workspace --locked
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
python -m unittest discover -s tests/fixtures -v
```

Current crates: `faylink-domain` (ranges, metadata and lifecycle), `faylink-contracts` (runtime-independent ports), `faylink-config` (versioned TOML policy), `faylink-segment` (bounded range leases), `faylink-engine` (pure coordination). The new `faylink-protocol-http` crate implements real HTTP transport. The separate `faylink-storage` crate provides exclusive task sessions, durable SQLite checkpoints and verified no-clobber publication. The separate `faylink-runtime` crate composes the adapters and coordinator into a local single-task CLI. This is a development increment, not a released downloader. The preceding runtime increment passed Linux, Windows and macOS CI (53022445529); the shared-bandwidth and persistent-queue candidate is still under validation.

Configuration: see [defaults.toml](crates/config/defaults.toml); schema v1 rejects unknown keys and invalid values. See [ADR-002](docs/adr/002-ranged-planning-and-config.md) for planner invariants and limitations.

HTTP tests launch the Python 3 loopback fixture from Cargo. Run `cargo test -p faylink-protocol-http --locked` to verify the transport. See [ADR-003](docs/adr/003-http-adapter.md).

Storage details: [ADR-004](docs/adr/004-storage.md). Requires a current stable Rust with standard-library file locking, and a C compiler for bundled SQLite. Run `cargo test -p faylink-storage --locked`.

## Local CLI (development candidate)

From the repository root, create a trusted workspace distinct from the output directory.
Use an authorized HTTP(S) URL; the output parent must already exist and the destination must not exist.

```sh
cargo run -p faylink-runtime --locked --bin faylink -- --help
cargo run -p faylink-runtime --locked --bin faylink -- 1 https://example.org/file ./file.bin ./.faylink-state
```

The example URL is illustrative. Reuse the same nonzero hexadecimal task ID, exact URL
and workspace to resume a validated ranged transfer; no existing destination is overwritten.
An optional final argument accepts a 64-digit expected SHA-256 from a trusted source.
The CLI prints byte count, resumed bytes and SHA-256; no credentials are logged by the engine.
URLs passed on a command line may be visible to process listings/shell history.

Sources without a strong ranged representation download from offset zero, as one fresh
stream; interruption of a sequential transfer requires restart. See [ADR-005](docs/adr/005-local-runtime.md).
Run `cargo test -p faylink-runtime --locked` for the HTTP-to-disk fixture tests.

## Network policy and batch CLI (development)

Validated on Linux and Windows. Default: bounded automatic reconnect, adaptive connections, 256 KiB durable
checkpoint batches. Use `--no-retry`, `--fixed-workers`, `--checkpoint-bytes N`,
or `--config path/to/network.toml` before positional arguments to tune it.

For multiple downloads, create a UTF-8 TSV file (one task per line: hexadecimal
task ID, URL, destination, workspace, optional SHA-256, tab separated), then run:

```sh
cargo run -p faylink-runtime --locked --bin faylink -- --max-tasks 4 --batch tasks.tsv
```

The scheduler reserves workers under global and per-origin limits; use a single
batch scheduler for these guarantees. Retry partial ranges only with matching
source identity; unvalidated sequential bodies restart from zero.

Reproducible loopback benchmark:

```sh
cargo build --release --locked -p faylink-runtime --bin faylink
python benchmarks/run.py --faylink target/release/faylink --repeats 3
```

On Windows use target/release/faylink.exe. The script detects aria2 if installed
and optionally accepts an external foreground client command; IDM is not installed
or measured by default. See [ADR-006](docs/adr/006-retry-scheduler-adaptive.md).

See [benchmark evidence and raw results](benchmarks/README.md). These are small loopback smoke tests, not claims about internet or competitors.

## Shared bandwidth and persistent queue (development candidate)

Pass `--rate-limit 1048576` for one MiB/s shared application-payload budget.
In TSV, use a sixth column `low`, `normal` or `high` (leave the fifth SHA-256
column blank if not supplied). For durable batch state:

```sh
faylink --queue-state ./queue-state --max-tasks 4 --batch tasks.tsv
```

Rerun the same manifest to recover interrupted tasks and skip recorded completed
ones. Add `--retry-failed` to explicitly retry failed tasks. Unrecorded existing
outputs are flagged for review, not overwritten. Keep the manifest in a trusted
local directory; the database does not store raw URLs or paths.

Large synthetic interruption test:
`python benchmarks/stress.py --faylink target/release/faylink --size-mib 2048`.
Requires roughly 4.25 GiB free disk space, plus normal build files.
See [ADR-007](docs/adr/007-persistent-queue-and-bandwidth.md).

## CI candidate downloads
On successful CI jobs, download the native archive and SHA-256 file from the GitHub Actions run. They are unsigned development candidates, not production installers. BUILD.json contains the exact commit and binary SHA-256. Linux/macOS archives retain executable permissions.

## Desktop candidate
See [Desktop candidate](docs/DESKTOP_CANDIDATE.md) for the optional GUI and build commands. The V0.5 branch is under validation.

### Desktop V0.5 candidates (Windows & Linux)

See [desktop candidate](docs/DESKTOP_CANDIDATE.md), [installation](docs/INSTALL_CANDIDATE.md)
and [browser integration](docs/BROWSER_CANDIDATE.md). Newer development lots
may be on the `v0.5-desktop-seed` branch pending CI; the main branch only advances
to a verified checkpoint. These are unsigned candidates, not production releases.

See [Windows/Linux limited beta checklist](docs/BETA_CHECKLIST.md) for the verified candidate artifacts and remaining release gates.

Optional CLI policy: `--max-resource-bytes N` refuses unknown or larger representation sizes before body transfer. Ordinary HTTP downloads retain existing defaults. Media uses a conservative per-resource allocation; this is not a total disk or network quota.
