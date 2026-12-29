# ADR-0002: Proposed fixed-asset posting and balance-sign matrix

- Status: Proposed; **not approved for calculation implementation**
- Date: 2026-12-29
- Related: ADR-0001, Issue #14, branch `feat/8-opening-balance-reconciliation`

## Purpose and boundary

ADR-0001 approves closing-trial-balance imports, a separate opening baseline, asset/book opening accumulated depreciation, effective-dated mapping scope, and like-for-like closing reconciliation. It explicitly leaves debit/credit normalization and event-account treatment for accounting review.

This document makes those remaining decisions reviewable. It does not authorize posting or reconciliation calculations. The matrix below is a proposed conventional double-entry pattern only; each row requires accounting-owner approval before implementation.

## Proposed account-side conventions

The API should preserve source trial-balance debit and credit columns as non-negative amounts. It should not accept a signed net amount whose meaning depends on an undocumented convention.

For a normalized comparison, the accounting owner must select and document one convention:
- **Option A — debit-positive net:** net = debit balance - credit balance. Debit-normal accounts are positive; credit-normal accounts are negative.
- **Option B — natural-side positive:** balances are positive when they are on the account's configured normal side. This requires an authoritative normal-side property for every account and careful treatment of contra accounts.

Recommendation for review: Option A, because it is a deterministic transformation of the source debit/credit columns and does not require guessing a normal side. Account classification and presentation remain separate from arithmetic sign.

Contra-asset accounts retain their actual credit balance in the source data. They must not be silently converted to debit-positive asset balances. Reports may present gross cost and accumulated depreciation separately, but reconciliation must compare account-level balances on the selected convention.

## Proposed event posting matrix (review required)

| Event | Proposed debit | Proposed credit | Required source facts |
|---|---|---|---|
| Period depreciation | Depreciation expense | Accumulated depreciation | Posted depreciation run, book, period, asset allocation |
| Capitalization/addition | Fixed-asset cost | Approved offset account | Posted lifecycle event, capitalized amount, effective date |
| Positive cost adjustment | Fixed-asset cost | Approved offset account | Posted adjustment and amount |
| Negative cost adjustment | Approved offset account | Fixed-asset cost | Posted adjustment and amount |
| Disposal/retirement | Accumulated depreciation removed; proceeds receivable/cash when applicable; loss if required | Gross cost removed; gain if required; proceeds/clearing as approved | Gross cost, accumulated depreciation, proceeds, carrying amount, disposal date |
| Reversal | Exact inverse of the original posted journal lines | Exact inverse of the original posted journal lines | Original source event and exported journal provenance |
| Transfer | No financial journal by default | No financial journal by default | Transfer remains a custody/location event unless accounting policy explicitly requires otherwise |

The disposal row is intentionally a component description, not a complete balancing algorithm. The accounting owner must approve the treatment of proceeds, disposal clearing, gain/loss recognition, partial disposals, and rounding before code is written.

## Multiple-account mappings

The existing mapping record contains one account slot per role. It does not define allocation percentages or split rules.

Proposed safe initial rule for review:
1. One effective mapping set per book/event/date.
2. Each required role resolves to exactly one active account.
3. Missing required roles fail preview; they do not fall back to an arbitrary account.
4. Split mappings are unsupported until a separate allocation model is approved, including percentages/amounts, rounding residual ownership, effective dating, and immutable snapshot behavior.
5. A later mapping change affects later-dated events only; it does not rewrite previously previewed/exported evidence.

The owner must confirm whether this single-account rule is acceptable for the first release.

## Opening balance evidence and migration

Proposed minimum evidence fields, consistent with ADR-0001:
- legal entity, accounting book, GL account, effective/cut-off date, currency;
- source reference and evidence attachment/reference;
- creator and recorded timestamp;
- source debit and credit amounts, stored separately and non-negative;
- idempotency key and immutable payload hash;
- supersession/reversal linkage for corrections.

Asset/book opening accumulated depreciation additionally requires asset identity, book, effective date, currency, source reference/evidence, and the mapped accumulated-depreciation account. The system must reject an opening amount without explicit source evidence; it must never infer it from acquisition date.

Evidence approval hierarchy (signed audited TB, approved migration schedule, fixed-asset register extract, other support) and who may approve it remain owner/accounting-policy decisions.

## Period and currency boundaries

Proposed initial guardrails for review:
- One closing import belongs to one legal entity, one accounting book, one accounting period/closing date, and one currency.
- The closing date must equal the selected accounting period end unless an explicitly approved exception workflow is designed.
- No implicit FX conversion. A cross-currency comparison must fail validation until a rate source, rate date, rate type, and rounding policy are approved.
- An opening baseline must be effective before the first movement included after that baseline; overlapping or duplicate baselines for the same entity/book/account/currency/cut-off are rejected.

## No-double-counting implementation invariant

Opening baseline is the sole historical starting point for the selected cut-off. Subsequent eligible source events are included once. Journal batches are the accounting representation/evidence of those source events, not an additional independent movement stream to add on top of depreciation runs and lifecycle book entries.

The implementation must choose one canonical movement source per event class and retain journal references for traceability. It must not sum both source subledger movements and their exported journal lines.

## Decisions required before calculation code

Please approve or amend each item:
1. Select Option A (debit-positive net = debit - credit) or Option B (natural-side positive).
2. Approve the proposed event posting matrix, including partial/full disposal and proceeds/gain/loss treatment.
3. Confirm single-account mappings for v1 and defer split mappings.
4. Approve the opening-evidence hierarchy and authorized approver roles.
5. Confirm period-end date equality and no implicit FX conversion for v1.

Until these decisions are recorded, implementation may add non-calculating storage/transport only if it does not encode these policies. No IFRS, Yemen/local tax, or other jurisdiction-specific compliance claim is made.
