# Faylink — Project status

Faylink is the provisional name of the independent universal adaptive download engine developed by Nelsius.

## Current state
- Architecture V2 defined in the existing Markdown specification; full V1 and V2 imported.
- Repository created; documentation baseline published (AGENTS.md, ROADMAP, DECISIONS, TEST_STRATEGY, HANDOFF). Implementation not started.
- License and final brand pending.

## Next milestone: v0.1
Establish a Rust workspace, domain and contracts, configuration, automated tests, CI and architecture decision records. Keep the engine independent of UI, SQLite, FFmpeg and external Nelsius services. Use bounded streaming, explicit adapters and versioned contracts. Do not claim performance without benchmarks.

## Roadmap
v0.2 HTTP engine and durable recovery; v0.3 adaptive network controller; v0.4 daemon/API; v0.5 desktop; v0.6 browser integration; v0.7 media/plugins; v0.8 mobile/remote; v0.9 stabilization; v1.0 stable release.
