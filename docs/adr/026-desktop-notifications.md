# ADR-026 — Desktop state-change notifications (candidate)

The queue model derives bounded notifications from authoritative state
transitions, not raw progress events. Initial population and reconnect do not
emit historical notifications; a CompletedPreviously record is not a new
completion. Default policy notifies completion and problems, while pause and
cancel are opt-in. Pending events coalesce per task, and an overflow counter
reports lost delivery events. No URL, credential or path is included.

The delivery mechanism remains a frontend concern: no OS permission prompts,
remote service or network notifications are required by the engine. Tests
cover duplicate suppression, reconnect and overflow. Hosted CI pending.
