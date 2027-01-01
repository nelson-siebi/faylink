# ADR-012 — Dynamic queue journal

Status: storage component candidate; service wiring follows.

SQLite journal has bounded records, exclusive owner lock, version check and
FULL synchronous rollback transactions. Only task identifier, SHA-256 binding,
priority and status are persisted (no raw source or destination). The caller
must rebind the same trusted job when reopening a pending task. Interrupted
Running becomes Pending; interrupted Cancelling becomes NeedsReview because
publication may have won the race. Completed/failed/cancelled remain terminal.
Mutations use compare-and-swap status checks. Capacity includes terminal
history; explicit forget removes terminal records only.

## Runtime integration

ServiceHandle::start_persistent opens the journal off the async executor,
rehydrates redacted snapshots and starts parallel dispatch. Submit with the same
task ID and binding reattaches AwaitingSource records; mutable priority is read
from the journal. Changed identity is rejected. Before running, an already
existing output is marked NeedsReview; runtime completion is persisted only
after successful publication. An orderly shutdown leaves non-user-cancelled
work pending for rebinding. User cancellation is durable before signalling the
worker. Forget only deletes terminal metadata, never files. Previous completion
is reported as CompletedPreviously (historical record, not proof the file
still exists). In-memory completion reports are not persisted.

A SHA-256 binding is not encryption and does not provide confidentiality
against guessed inputs. Store the journal in a trusted directory. A separate
authorized resolver/secret store must supply source and path data after restart.
Reattachment order determines FIFO ties. SQLite write failures fail closed,
and a status/output mismatch requires human review. No atomic DB/file commit.
