# Fixed-asset opening-balance migration runbook

- Status: Implementation available on PR #15; operational acceptance remains subject to CI, review, and migration rehearsal
- Related: Issue #14, ADR-0001, ADR-0002
- Branch: `feat/8-opening-balance-reconciliation`

## Scope

This runbook describes the evidence and sequencing needed to migrate an existing fixed-asset register into the approved closing-trial-balance model. It does not constitute a jurisdiction-specific accounting opinion or claim IFRS/local-tax compliance.

## Required source package

Prepare a controlled migration package per legal entity and accounting book. Keep original source files read-only and record filenames, source-system identifiers, extraction timestamp, preparer, reviewer, and cryptographic hashes in migration workpapers.

The package should contain:

1. **Closing GL trial balance** for the agreed accounting period end, with account code, account name, currency, debit balance, credit balance, and source reference.
2. **Opening GL baseline evidence** for each in-scope mapped fixed-asset account at the approved opening cut-off, separately identifiable from the closing trial balance.
3. **Asset master register** with stable asset tag/identifier, legal entity, category, branch/location, acquisition date, in-service date, gross cost, residual value, useful life, and currency where available.
4. **Asset/book opening schedule** with gross cost and accumulated depreciation per asset and book, effective date, currency, source reference, and GL account association. Do not infer accumulated depreciation from acquisition date or current net book value.
5. **Mapping schedule** showing the book, event role, GL account, effective-from date, and mapping approval evidence.
6. **Exception register** for missing identifiers, unsupported currencies, incomplete evidence, unmapped accounts, duplicate assets, conflicting evidence, and differences between asset-register totals and GL source totals.

## Evidence hierarchy and approval

Use the approved hierarchy, strongest first:

1. Signed audited trial balance.
2. Finance-management-approved opening-balance schedule.
3. Fixed-asset register extract.
4. Other supporting documents, subject to review.

Lower-tier evidence does not override conflicting higher-tier evidence. Record conflicts as exceptions and resolve them before approval. An opening package is approved by a Financial Controller or a formally delegated approver. Retain approver identity, timestamp, evidence tier, source reference, payload hash, and audit event.

## Control sequence

1. Freeze and hash the source package. Do not overwrite source evidence during remediation.
2. Confirm legal entity, accounting book, currency, and opening cut-off with the accounting owner.
3. Reconcile source account codes to the approved effective-dated mapping schedule. List unmapped/import-only accounts as exceptions; do not silently assign them.
4. Validate asset identifiers and entity ownership before loading asset master data.
5. Validate each asset/book opening gross cost and accumulated depreciation against cited source evidence. Route unsupported or missing values to the exception register.
6. Import asset master data using the asset-register import flow. This flow creates asset master records; book balances and opening accumulated depreciation are separate inputs.
7. Create the opening-balance evidence package through `POST /api/gl/opening-balances`. The package carries entity, book, cut-off date, currency, evidence tier/reference, idempotency key, source hash, account balances, and optional asset-level opening accumulated depreciation.
8. Obtain authorized approval through `POST /api/gl/opening-balances/{id}/approve`. Only approved opening packages are eligible reconciliation baselines.
9. Import the closing trial balance through `POST /api/gl/balances/import/closing`. The contract explicitly identifies a period-end closing balance, requires closing date = accounting period end, and rejects implicit FX conversion.
10. Run `POST /api/gl/reconciliation/opening-aware` only after the opening baseline is approved and the effective-dated mapping scope is configured.
11. Review matched, unmatched, and excluded/unmapped account results. Retain import, opening-source, mapping, and reconciliation references.
12. Obtain independent review of exceptions and reconciliation evidence before accepting the migration.

## Minimum acceptance evidence

- Source package manifest and hashes.
- Entity/book/currency/cut-off sign-off.
- Asset-to-book opening schedule with source references.
- GL opening and closing trial-balance source references.
- Effective-dated mapping approval.
- Exception register with disposition and approver.
- Opening and closing import idempotency references.
- Reconciliation result and excluded-account review.
- Reviewer sign-off and timestamp.

## Implementation boundary

PR #15 adds the opening-balance import and approval endpoints, closing-trial-balance import endpoint, opening-aware reconciliation endpoint, migration schema, audit evidence, and unit/PostgreSQL tests. The legacy GL import/reconciliation endpoints remain for compatibility and must not be represented as the approved opening-aware closing-balance workflow.

The opening-aware path uses approved opening balances plus eligible posted depreciation and lifecycle source movements. Exported journal batches are traceability/accounting representation, not an additional movement stream. A missing required mapping or source fact must fail closed; no balancing amount is inferred.

## Accounting and compliance boundary

- Source debit and credit values remain separate and non-negative; normalized net is debit minus credit.
- v1 supports one effective account per required mapping role; split mappings are deferred.
- Closing date must equal accounting period end.
- No implicit FX conversion.
- No IFRS, Yemen/local tax, or other jurisdiction-specific compliance claim is made.
