# Faylink

Universal adaptive download engine — a Nelsius project, independent and local-first.

**Status:** v0.2 HTTP and durable storage in progress. Faylink is a provisional brand. The repository contains an Apache-2.0 LICENSE.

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

Current crates: `faylink-domain` (ranges, metadata and lifecycle), `faylink-contracts` (runtime-independent ports), `faylink-config` (versioned TOML policy), `faylink-segment` (bounded range leases), `faylink-engine` (pure coordination). The new `faylink-protocol-http` crate implements real HTTP transport. The separate `faylink-storage` crate provides exclusive task sessions, durable SQLite checkpoints and verified no-clobber publication. No composed disk downloader or CLI yet.

Configuration: see [defaults.toml](crates/config/defaults.toml); schema v1 rejects unknown keys and invalid values. See [ADR-002](docs/adr/002-ranged-planning-and-config.md) for planner invariants and limitations.

HTTP tests launch the Python 3 loopback fixture from Cargo. Run `cargo test -p faylink-protocol-http --locked` to verify the transport. See [ADR-003](docs/adr/003-http-adapter.md).

Storage details: [ADR-004](docs/adr/004-storage.md). Requires a current stable Rust with standard-library file locking, and a C compiler for bundled SQLite. Run `cargo test -p faylink-storage --locked`.
