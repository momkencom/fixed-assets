# ADR-0002: Proposed fixed-asset posting and balance-sign matrix

- Status: Approved by project owner for v1 implementation (2026-12-29)
- Date: 2026-12-29
- Related: ADR-0001, Issue #14, branch `feat/8-opening-balance-reconciliation`

## Purpose and boundary

ADR-0001 approves closing-trial-balance imports, a separate opening baseline, asset/book opening accumulated depreciation, effective-dated mapping scope, and like-for-like closing reconciliation. This ADR records the owner's subsequent approval of the v1 decisions below.

This document records the approved v1 accounting constraints for implementation. It is not a jurisdiction-specific accounting opinion and does not establish IFRS or Yemen tax compliance.

## Approved account-side conventions

The API should preserve source trial-balance debit and credit columns as non-negative amounts. It should not accept a signed net amount whose meaning depends on an undocumented convention.

Approved: **Option A — debit-positive net**, where net = debit balance - credit balance. Source debit and credit amounts remain separate, non-negative values. Account classification and presentation remain separate from arithmetic sign. Option B is not used in v1.

Contra-asset accounts retain their actual credit balance in the source data. They must not be silently converted to debit-positive asset balances. Reports may present gross cost and accumulated depreciation separately, but reconciliation must compare account-level balances on the selected convention.

## Approved v1 event posting matrix

| Event | Proposed debit | Proposed credit | Required source facts |
|---|---|---|---|
| Period depreciation | Depreciation expense | Accumulated depreciation | Posted depreciation run, book, period, asset allocation |
| Capitalization/addition | Fixed-asset cost | Approved offset account | Posted lifecycle event, capitalized amount, effective date |
| Positive cost adjustment | Fixed-asset cost | Approved offset account | Posted adjustment and amount |
| Negative cost adjustment | Approved offset account | Fixed-asset cost | Posted adjustment and amount |
| Disposal/retirement | Accumulated depreciation removed; proceeds receivable/cash when applicable; loss if required | Gross cost removed; gain if required; proceeds/clearing as approved | Gross cost, accumulated depreciation, proceeds, carrying amount, disposal date |
| Reversal | Exact inverse of the original posted journal lines | Exact inverse of the original posted journal lines | Original source event and exported journal provenance |
| Transfer | No financial journal by default | No financial journal by default | Transfer remains a custody/location event unless accounting policy explicitly requires otherwise |

Approved constraint: the event roles and source facts in the matrix govern v1 mapping/preview. Full and partial disposal must use explicit gross cost removed, accumulated depreciation removed, proceeds when applicable, and resulting gain/loss roles. The implementation must reject incomplete required mapping/data rather than infer missing amounts. Rounding must use the accounting book's configured precision; it must not silently absorb residuals into an arbitrary account. Any scenario that cannot be balanced from approved source facts must fail preview for accounting review.

## Multiple-account mappings

The existing mapping record contains one account slot per role. It does not define allocation percentages or split rules.

Approved v1 rule:
1. One effective mapping set per book/event/date.
2. Each required role resolves to exactly one active account.
3. Missing required roles fail preview; they do not fall back to an arbitrary account.
4. Split mappings are unsupported until a separate allocation model is approved, including percentages/amounts, rounding residual ownership, effective dating, and immutable snapshot behavior.
5. A later mapping change affects later-dated events only; it does not rewrite previously previewed/exported evidence.

Approved: this single-account rule applies to v1. Split mappings are deferred.

## Opening balance evidence and migration

Proposed minimum evidence fields, consistent with ADR-0001:
- legal entity, accounting book, GL account, effective/cut-off date, currency;
- source reference and evidence attachment/reference;
- creator and recorded timestamp;
- source debit and credit amounts, stored separately and non-negative;
- idempotency key and immutable payload hash;
- supersession/reversal linkage for corrections.

Asset/book opening accumulated depreciation additionally requires asset identity, book, effective date, currency, source reference/evidence, and the mapped accumulated-depreciation account. The system must reject an opening amount without explicit source evidence; it must never infer it from acquisition date.

Approved evidence hierarchy, strongest first: (1) signed and audited trial balance; (2) finance-management-approved opening-balance schedule; (3) fixed-asset register extract; (4) other supporting documents. Lower-tier evidence does not override conflicting higher-tier evidence; conflicts require an exception record and resolution before approval. Approval authority: Financial Controller or a formally delegated approver. The system must record approver identity, timestamp, evidence tier, source reference/hash, and immutable audit event. Evidence without an authorized approval is not eligible as an opening baseline.

## Period and currency boundaries

Approved v1 guardrails:
- One closing import belongs to one legal entity, one accounting book, one accounting period/closing date, and one currency.
- The closing date must equal the selected accounting period end unless an explicitly approved exception workflow is designed.
- No implicit FX conversion. A cross-currency comparison must fail validation until a rate source, rate date, rate type, and rounding policy are approved.
- An opening baseline must be effective before the first movement included after that baseline; overlapping or duplicate baselines for the same entity/book/account/currency/cut-off are rejected.

## No-double-counting implementation invariant

Opening baseline is the sole historical starting point for the selected cut-off. Subsequent eligible source events are included once. Journal batches are the accounting representation/evidence of those source events, not an additional independent movement stream to add on top of depreciation runs and lifecycle book entries.

The implementation must choose one canonical movement source per event class and retain journal references for traceability. It must not sum both source subledger movements and their exported journal lines.

## Owner approval record

The project owner approved all five decision groups in chat on 2026-12-29:
1. Option A debit-positive net = debit - credit.
2. The event matrix, with explicit source facts and fail-closed behavior for incomplete disposal/rounding cases.
3. Single-account role mappings in v1; split mappings deferred.
4. The evidence hierarchy and Financial Controller/formally delegated approver authority described above.
5. Closing date must equal accounting period end; no implicit FX conversion in v1.

Implementation must preserve the no-double-counting invariant and fail closed when approved source facts or required mappings are missing. No IFRS, Yemen/local tax, or other jurisdiction-specific compliance claim is made.
