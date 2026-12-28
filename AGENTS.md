# Repository instructions

## Product and domain
- Build an original fixed-assets product; do not copy Oracle source, confidential documentation, or protected UI.
- Keep asset identity separate from book-specific balances and depreciation policies.
- Treat accounting calculations as deterministic domain logic, not CRUD.
- Use decimal/fixed-point arithmetic for all monetary values; never binary floating point for posted amounts.
- Preserve posted history. Correct errors through reversals or adjustment transactions, never destructive edits.
- Prevent duplicate depreciation runs and postings with idempotency and period/book controls.
- Enforce legal-entity and role boundaries on the server.

## Engineering
- Prefer a modular monolith until independent scaling or ownership proves microservices are needed.
- Keep dependencies minimal (Ponytail Full).
- Validate all external input and imports; support dry-run, row-level errors, and duplicate detection.
- Make audit events append-only.
- Use database constraints and transactions for critical accounting invariants.
- Never log secrets or unnecessary personal/financial data.

## Quality
- Add tests for depreciation formulas, lifecycle transitions, journal balancing, entity isolation, and idempotency.
- Run focused tests, formatting, lint, type checks, and builds before claiming completion.
- Do not claim accounting compliance without jurisdiction-specific review and evidence.
- Do not merge or deploy without explicit authorization.

## Product defaults
- Arabic-first RTL with English support.
- Functional currency defaults to YER, configurable by legal entity.
- PostgreSQL is the production database.
- On-premises deployment is a first-class target.
