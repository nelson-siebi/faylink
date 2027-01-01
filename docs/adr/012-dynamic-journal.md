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
