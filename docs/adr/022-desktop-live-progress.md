# ADR-022 — Live progress polling for desktop

Observed progress remains best effort, not a durable journal or authoritative
terminal state. A single coalesced latest slot per bounded service entry
retains attempt-local bytes, phase, mode, total (optional) and durable bytes
(optional); it preserves existing external ProgressBus subscribers and does
not accumulate event history. Recovered tasks start with unknown progress.
Forget drops the entry. No extra event queues.

Add a v1 progress operation for one authorized task. It returns the normal
task snapshot with a progress object only if an observation exists. Existing
list/status responses remain byte-schema compatible with older strict SDKs.
The typed synchronous/asynchronous clients parse the new optional observation.
All byte counts are decimal strings on the wire and u64 internally. UI must
use the authoritative task state and not interpret a completed observation as
a durable queue completion. Attempt resets are expected; do not assume progress
is monotonically increasing across retries. No speed/ETA estimate is invented.

The independent desktop model updates one task only while its full list is
fresh. Calls must be serialized with mutations. Real HTTP integration verifies
partial checkpoint bytes and completed observation; child SDK test verifies
wire/typed progress. Hosted CI pending; no pause/resume API yet.
