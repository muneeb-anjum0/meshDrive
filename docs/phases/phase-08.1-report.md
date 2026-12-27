# Phase 8.1: Database Correctness and Concurrency

Date: 2026-12-27
Branch: main
Baseline: 4d111c9

## Objective

Investigate the intermittent SQLx row-not-found diagnostic
observed during Phase 8 and improve coordinator database
correctness before frontend development.

## Changes

### Node retirement handling

Updated replica routing to distinguish retired nodes from
missing or invalid database records. A retired node is
treated as unavailable rather than producing an unexpected
SQLx RowNotFound error.

### Repair transaction consistency

Added affected-row validation to repair completion.
An inconsistent upload ledger update now prevents the
repair transaction from committing.

### Database consistency verification

Extended deploy/demo.py to execute read-only SQLite
integrity_check and foreign_key_check assertions after
each successful temporary deployment demonstration.

## Modified files

- crates/meshdrive-coordinator/src/replication.rs
- crates/meshdrive-coordinator/src/replication/recovery.rs
- deploy/demo.py

## Verification

| Check | Result |
| --- | --- |
| Rust formatting | PASS |
| Locked workspace compilation | PASS |
| Strict Clippy | PASS |
| Rust workspace tests | 120 passed |
| Debug build | PASS |
| Release build | PASS |
| Python CLI integration tests | 15 passed |
| Native demonstrations | 3 passed |
| Docker demonstrations | 3 passed |
| Historical compatibility demonstrations | 2 passed |
| SQLite integrity checks | 8 passed |
| SQLite foreign-key checks | 8 passed |
| Git diff validation | PASS |
| Phase 8 hosted CI | PASS |

Two regression tests were added, increasing the Rust
test count from 118 to 120.

## Limitations

The exact cause of the original intermittent diagnostic
was not conclusively established. The identified retirement
race is a plausible explanation.

The diagnostic did not recur in the supplied final
verification runs.

SQLite consistency checks do not prove every application
invariant or exhaustively cover concurrent execution.

Dependency maintenance and the backend security audit
remain separate follow-up phases.

## Conclusion

The implemented corrections passed local regression,
integration and database consistency verification.

Phase 8.1 is ready for publication with the documented
residual uncertainty. Hosted CI for this corrective phase
remains pending publication.
