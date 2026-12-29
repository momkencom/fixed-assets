# Fixed-asset opening-balance migration runbook (draft)

- Status: Operational preparation only; not an accounting policy approval
- Related: Issue #14, ADR-0001, ADR-0002
- Branch: `feat/8-opening-balance-reconciliation`

## Scope

This runbook describes the evidence and sequencing needed to migrate an existing fixed-asset register into the approved closing-trial-balance model. It does not calculate opening balances, prescribe debit/credit signs, approve event posting rules, or claim IFRS/local-tax compliance.

## Required source package

Prepare a controlled migration package per legal entity and accounting book. Keep the original source files read-only and record their filenames, source-system identifiers, extraction timestamp, preparer, reviewer, and cryptographic hashes in the migration workpapers.

The package should contain:

1. **Closing GL trial balance** for the agreed cut-off/period end, with account code, account name, currency, debit balance, credit balance, and source reference.
2. **Opening GL baseline evidence** for each in-scope mapped fixed-asset account at the approved opening cut-off, separately identifiable from the closing trial balance.
3. **Asset master register** with stable asset tag/identifier, legal entity, category, branch/location, acquisition date, in-service date, gross cost, residual value, useful life, and currency where available.
4. **Asset/book opening schedule** with gross cost and accumulated depreciation per asset and book, effective date, currency, source reference, and the GL account association. Do not infer accumulated depreciation from acquisition date or current net book value.
5. **Mapping schedule** showing the proposed book, event role, GL account, effective-from date, and evidence of the mapping's approval.
6. **Exception register** for missing asset identifiers, unsupported currencies, incomplete evidence, unmapped accounts, duplicate assets, and differences between asset-register totals and GL source totals.

## Control sequence

1. Freeze and hash the source package. Do not overwrite source evidence during remediation.
2. Confirm legal entity, accounting book, currency, and cut-off date with the accounting owner.
3. Reconcile source account codes to the approved effective-dated mapping schedule. List unmapped/import-only accounts as exceptions; do not silently assign them.
4. Validate asset identifiers and entity ownership before loading asset master data.
5. Validate each asset/book opening gross cost and accumulated depreciation against its cited source evidence. Route unsupported or missing values to the exception register.
6. Import asset master data using the existing asset-register import flow. This flow currently creates asset master records only; it must not be treated as loading book balances or accumulated depreciation.
7. Load book-specific opening values only through a separately designed and approved opening-balance migration contract. Do not seed historical depreciation runs to simulate an opening balance.
8. Import the closing GL trial balance using the explicitly declared closing-balance contract once implemented.
9. Run reconciliation only after the approved opening baseline, mapping scope, and accounting matrix are available. Retain import, opening-source, mapping, and journal references with the result.
10. Obtain independent review of exceptions and reconciliation evidence before treating the migration as accepted.

## Minimum acceptance evidence

- Source package manifest and hashes.
- Entity/book/currency/cut-off sign-off.
- Asset-to-book opening schedule with source references.
- GL opening and closing trial-balance source references.
- Effective-dated mapping approval.
- Exception register with disposition and approver.
- Import/reconciliation idempotency references after the supporting APIs exist.
- Reviewer sign-off and timestamp.

## Known implementation gap

The current asset CSV import creates records in `assets`; it does not create `asset_book_balances` or independently sourced asset/book opening accumulated-depreciation records. The current GL balance import contract also does not yet enforce the approved closing-balance basis or carry a separate opening baseline. Therefore this runbook is preparatory documentation, not a claim that the current application can execute this migration end-to-end.

## Accounting-policy gates

Before opening-balance calculations or reconciliation code are implemented, the accounting owner must resolve the five items in ADR-0002: sign normalization; event posting/disposal treatment; single vs split mappings; evidence hierarchy and authorized approvers; and period/currency guardrails.

No IFRS, Yemen/local tax, or other jurisdiction-specific compliance claim is made by this runbook.
