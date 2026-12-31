# Faylink

Universal adaptive download engine — a Nelsius project, independent and local-first.

**Status:** v0.1 foundations in progress. Faylink is a provisional brand. The repository contains an Apache-2.0 LICENSE.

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

Requires stable Rust and Python 3 for the local HTTP fixture. No third-party Rust dependencies in this increment.

```sh
cargo build --workspace --locked
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
python -m unittest discover -s tests/fixtures -v
```

Current crates: `faylink-domain` (ranges and task lifecycle), `faylink-contracts` (runtime-independent ports), `faylink-config` (validated policy defaults). No working download engine yet.
