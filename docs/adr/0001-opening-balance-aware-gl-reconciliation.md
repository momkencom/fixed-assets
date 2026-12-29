# ADR-0001: Opening-balance-aware fixed-asset GL reconciliation

- Status: Accepted for the reconciliation basis; detailed account/sign policy remains subject to accounting review.
- Date: 2026-12-29
- Related: GitHub Issue #14; implementation branch `feat/8-opening-balance-reconciliation`.

## Context

The existing GL import stores balanced debit/credit amounts but does not identify whether they are closing balances or period movements. Existing reconciliation compares imported amounts with cumulative exported journal movements. Those values are not comparable when the imported trial balance includes a non-zero opening balance.

Migrated asset master data also does not establish historical accumulated depreciation. A depreciation-run opening snapshot is not a substitute for independently sourced migration evidence.

## Approved decision

GL balance imports are **period-end closing trial balances**. They are not period-movement imports. The import contract must identify the balance date, legal entity, currency, and the accounting book/reconciliation context, and enforce the closing-balance basis.

Opening balances are represented separately from current-period activity. Reconciliation must compare like-for-like closing balances, using the approved opening baseline plus eligible subledger activity through the selected closing date. It must never compare a closing GL balance directly with cumulative journal movements alone.

## Required data and invariants

### GL opening baseline

An opening-balance record must be scoped to:
- legal entity;
- accounting book;
- GL account;
- effective/cut-off date;
- currency;
- source reference and supporting evidence;
- creator and recorded timestamp.

Opening records and their evidence are immutable. Corrections are represented by a superseding/reversal record with a traceable relationship; existing evidence is not overwritten.

The system must prevent duplicate opening baselines for the same approved scope and cut-off, and imports/reconciliation requests must be idempotent.

### Asset migration baseline

A migrated asset must be able to carry book-specific opening gross cost and opening accumulated depreciation, with its effective date, currency, source reference/evidence, creator, and relevant GL account association. These are migration facts, not values inferred from acquisition date or reconstructed from a first depreciation run.

The implementation must define a single authoritative path for carrying these amounts into the book subledger so they are not also counted as historical depreciation runs or lifecycle movements.

### Reconciliation scope

For a selected entity, book, and closing date, the comparison set is derived from the effective-dated active asset GL mappings approved for that book and date. Imported accounts outside that set—including unmapped/import-only accounts—must be visible as explicitly excluded/unmapped items with their source balances. They must not silently become fixed-asset subledger accounts.

The mapping resolver must use the mapping effective on the relevant event date. Mapping changes must not retroactively rewrite posted journal evidence.

### Closing-balance equation

At the approved account/sign convention, the conceptual comparison is:

`Expected closing subledger balance = approved opening subledger balance + eligible posted movements through closing date`

`Difference = imported closing GL balance - expected closing subledger balance`

The exact debit/credit normalization and event-to-account treatment must be specified in a separately reviewed accounting-policy matrix before calculation code is implemented. In particular, contra-asset balances, depreciation expense, proceeds, gains/losses, reversals, and multiple event mappings must not be guessed in code.

### No-double-counting rules

- Opening balances are included exactly once as the baseline.
- Only eligible posted movements after the opening cut-off contribute to subsequent movement.
- Posted depreciation runs, lifecycle book entries, and exported journal batches must have explicit provenance and inclusion rules.
- Exported journals are evidence of movements, not a second movement source to add on top of the same depreciation/lifecycle subledger events.
- A source event represented by a posted/exported journal must not be counted twice.
- Replays of the same import or reconciliation request return the same result and do not create duplicate balances or evidence.

## API contract direction

- The GL balance import endpoint is explicitly a closing-trial-balance import.
- Required metadata includes entity, accounting book, closing date/period, currency, source reference, and idempotency key.
- Opening GL balances use a distinct immutable opening-baseline operation/resource; they are not smuggled into a period closing import.
- Asset migration accepts explicit book-specific opening accumulated depreciation and gross-cost facts with evidence; asset-master CSV import remains distinct from book opening-balance migration.
- Reconciliation output identifies matched, unmatched, excluded/unmapped, and missing-baseline accounts and preserves import, opening-source, mapping, and journal references.

Exact field names, validation error codes, and migration mechanics are implementation details to be finalized against the existing API conventions before schema changes.

## Accounting review still required before calculation implementation

This ADR does not invent or approve:
1. debit/credit sign normalization and contra-asset presentation;
2. event-to-account matrix for cost, accumulated depreciation, expense, proceeds, gain/loss, and reversals;
3. whether and how multiple effective mappings split an event;
4. the accepted evidence hierarchy and approval workflow for opening values;
5. period-boundary and currency conversion policy, if cross-currency cases are supported.

These items require explicit accounting-policy review. No IFRS, Yemen/local tax, or other jurisdiction-specific compliance claim is made by this ADR.

## Validation plan

PostgreSQL integration coverage must include:
- non-zero opening GL and asset/book accumulated-depreciation baselines;
- current-period depreciation and lifecycle cost/disposal movements;
- mapped and unmapped/import-only accounts;
- effective-dated mapping changes;
- repeated imports and reconciliation requests;
- reversal and exported-journal provenance;
- assertions that opening balances, posted depreciation, lifecycle entries, and exported journals are not double-counted.

## Consequences

The existing movement-to-import reconciliation cannot be described as closing-trial-balance reconciliation and remains non-production-ready for arbitrary trial balances until the approved baseline model, accounting matrix, schema, implementation, and integration tests are complete.
