# ADR-001 — Modular foundations

Status: accepted for the initial v0.1 increment.

Context: engine must be usable without any UI or Nelsius service. Avoid premature dependencies and services.

Decision: Cargo workspace with domain and config independent of each other; contracts depends only on domain. No third-party Rust crates yet. Use object-safe boxed futures for async ports and caller-owned bounded buffers. Private fields enforce basic range/config/state invariants. Defaults (16 global workers, 8 per origin, 2 MiB minimum split, 2 s measurement, 64 KiB buffer) are experimental, not performance claims. Config currently typed only; file schema is pending. Cooperative cancellation flag requires future adapters to support bounded timeout or interruption. Domain restore enters Recovering for in-flight states; storage verification and recovery policy belong to engine.

Alternatives: one large crate (simpler but weaker boundaries); microservices (unnecessary for local download); Tokio in domain (coupling). Revisit boxed futures and dependency count after profiling.

Consequences: fast offline foundation builds; more port refinement needed when implementing real adapters. Cargo package publication disabled while branding/API are unstable. MSRV not locked yet; tested toolchain Rust 1.101.0.
