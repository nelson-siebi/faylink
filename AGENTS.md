# Instructions for AI agents and contributors

Read docs/ARCHITECTURE_V2.md, docs/PROJECT_STATUS.md, docs/ROADMAP.md and docs/DECISIONS.md before changing anything. V1 is historical only. Faylink is the provisional brand; do not hardcode it in domain logic.

Inspect the actual repository and recent commits before work. Do not assume planned features exist. Keep Rust modules independently testable, with explicit contracts and dependency inversion. Prefer a modular monolith and extract libraries only when justified. No mandatory Nelsius ID, Cloud or Chrono dependency. Keep policies configurable with validated defaults; avoid unbounded concurrency and buffers. Never log credentials, bypass DRM or claim unmeasured performance.

For each change: define scope and acceptance tests, implement small coherent changes, run formatting/lint/tests when available, document failures honestly, update PROJECT_STATUS and ROADMAP, record significant decisions in DECISIONS. Preserve existing work; avoid force pushes and destructive changes. Never mark a milestone complete without evidence. Do not add a license without owner approval.

Current next step: v0.1 foundations, not UI or production deployment.
