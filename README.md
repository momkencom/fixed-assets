# Momken Fixed Assets

An independent enterprise fixed-asset management platform focused on controlled asset lifecycle, multi-book depreciation, auditability, and accounting integration.

## Delivery status

- [x] Product and architecture specifications.
- [ ] Issue #2 foundation implementation in review: Rust API, PostgreSQL schema, Argon2id authentication, hashed sessions, RBAC, entity-scoped organization access and Arabic-first React administration shell.
- [ ] Asset register and opening imports (#3).
- [ ] Accounting books and depreciation engine (#4).
- [ ] Asset lifecycle backend implementation (#5, in review).
- [ ] Custody and physical inventory backend implementation (#6, in review).
- [ ] GL, audit reporting and reconciliation backend implementation (#7, in review).

## Technology

- Web: React + TypeScript + Vite.
- API: Rust + Axum + SQLx.
- Database: PostgreSQL.
- Delivery: Docker Compose and GitHub Actions.
- Languages: Arabic-first RTL and English.

## Local development

1. Copy `.env.example` to `.env` and replace every example secret with a long random alphanumeric value.
2. Start PostgreSQL: `docker compose up -d postgres`.
3. Load the variables and set the local database URL in your shell:
   `set -a && . ./.env && set +a`
   `export DATABASE_URL="postgres://fixed_assets:$POSTGRES_PASSWORD@localhost:5432/fixed_assets"`.
4. Run the API from `apps/api` using `cargo run`.
5. Run the web app from `apps/web` using `VITE_API_URL=http://localhost:8080 npm run dev`.

Or run the complete stack with `docker compose up --build`. The bootstrap administrator is created only when both bootstrap variables are set and the username does not already exist. Use a unique strong password and remove bootstrap variables after initial creation.

## API endpoints

- `GET /health`
- `POST /api/auth/login`
- `POST /api/auth/logout`
- `GET /api/auth/me`
- `GET|POST /api/admin/users`
- `GET|POST /api/admin/legal-entities`
- `GET|POST /api/admin/branches`
- `GET|POST /api/admin/accounting-periods`
- `POST /api/admin/accounting-periods/{id}/close`

Administration endpoints require an active session and explicit permission. Default roles: `administrator`, `asset_accountant`, `branch_officer`, `auditor`. User access to entities is explicitly assigned and checked server-side. Mutating API calls require an `Origin` header matching `WEB_ORIGIN`.


## Accounting books and depreciation (Issue #4)

The first accounting iteration adds entity-scoped financial, management and tax books; versioned straight-line depreciation policies; asset-to-book opening balances; deterministic monthly schedule previews; and idempotent preview/post runs. Policies support `full_month`, `next_month` and `daily_prorata` conventions with configurable decimal rounding (0–4 places). A posted run stores immutable input and calculation snapshots and records per-asset opening, period and closing accumulated depreciation. Closed accounting periods reject posting.

API:
- `GET|POST /api/accounting/books`
- `POST /api/accounting/books/{id}/policies`
- `POST /api/accounting/books/{id}/assets`
- `POST /api/depreciation/runs/preview` (book, open period and idempotency key)
- `POST /api/depreciation/runs/{id}/post` (same idempotency key)

This iteration intentionally does not generate general-ledger journals, support declining-balance or units-of-production methods, or claim IFRS/local tax compliance. Policy interpretation and book setup require accountant approval. Depreciation run posting records the approved calculation snapshot; journal integration is Issue #7.

## Security and readiness

Passwords use Argon2id. Random session tokens are stored only as SHA-256 hashes. Cookies are HttpOnly and SameSite=Lax; enable `COOKIE_SECURE=true` behind HTTPS. Configure CORS narrowly. Before production, add rate limiting, password reset/rotation, session revocation UI, backup/restore drills and an independent security review.

This foundation is not a production-ready accounting system. No IFRS or local tax compliance is claimed.

## Asset register and opening imports

The asset register is scoped by legal entity and supports categories, branches, optional locations, asset tags, serial numbers, acquisition/in-service dates, decimal acquisition and residual values, useful life in months, status filters, search and stable pagination.

Opening imports accept CSV, XLSX and XLS files (maximum upload size 5 MB). Uploads are staged for preview; each row reports validation errors and no asset is created until confirmation. Confirmation runs in a database transaction, records created/skipped/rejected counts, and is safe to retry after completion. Duplicate asset tags and serial numbers are checked during preview and protected by database uniqueness constraints at commit time.

Required import columns: `asset_tag`, `name`, `category_code`, `branch_code`, `acquisition_date`, `in_service_date`, `acquisition_cost`, `residual_value`, and `useful_life_months`. Dates use `YYYY-MM-DD`; monetary values are decimal strings. `serial_number` and `description` are optional. Category and branch codes must already exist within the selected legal entity.

A starter file is available at [docs/templates/assets-opening-template.csv](docs/templates/assets-opening-template.csv).

API:
- `GET|POST /api/asset-categories`
- `GET|POST /api/assets`
- `PUT /api/assets/{id}`
- `POST /api/imports/assets/preview` (multipart fields: `legal_entity_id`, `file`)
- `POST /api/imports/assets/{id}/confirm`

The first import iteration stages and validates asset master data only. Opening accumulated depreciation, book-specific balances, historical depreciation schedules, and migration reconciliation remain in later accounting/migration phases.


## Asset lifecycle (Issue #5)

Lifecycle transactions are created as drafts and require the separate `lifecycle:approve` permission to post. The draft creator cannot approve their own event; a different authorized user must post it. Draft creation and posting both validate that the effective date belongs to an open accounting period for the asset's legal entity; posting locks the period and asset rows to prevent races.

Supported event types:
- `capitalization`: positive addition to book cost.
- `cost_adjustment`: positive or negative subsequent cost adjustment, constrained by each book's residual value.
- `transfer`: move the asset to a branch and optional location within the same legal entity.
- `disposal`: partial or full disposal with proceeds and a disposal percentage.
- `retirement`: full retirement.
- `reversal`: reverse a posted event through a new event; posted history is never overwritten, and out-of-sequence reversals are rejected.

Each posted event stores before/after asset snapshots and immutable per-book cost, accumulated-depreciation, proceeds and carrying-value effects. Audit records expose creator, approver/poster, timestamps, effective date, reason and source reference. Idempotency keys are bound to the complete request.

API:
- `POST /api/assets/{id}/lifecycle-events` (create a draft)
- `GET /api/assets/{id}/lifecycle-events` (audit timeline)
- `POST /api/lifecycle-events/{id}/post` (approve and post)

Retirement depreciation cutoff follows the book's convention: `full_month` includes the retirement month, `next_month` stops in the retirement month, and `daily_prorata` accrues through the effective retirement date. Reversed retirement events no longer impose a cutoff.

Lifecycle book entries are a separate immutable subledger. They preserve reconciliation evidence without rewriting opening book balances or posted depreciation snapshots. Cost-basis integration into future depreciation calculations and general-ledger journals remain subsequent accounting work; journal generation/export is Issue #7.


## Custody and physical inventory (Issue #6)

Custody is recorded as an effective-dated append-only history. Assigning a user, changing custody, or clearing custody creates a new event with reason, evidence reference, actor and recorded timestamp. A custodian must be an active user assigned to the same legal entity.

Assets can receive one active QR identifier and one active barcode identifier. Generated identifier values are globally unique and resolve to the asset; the API returns the exact value for label/QR rendering by a client.

Physical inventory campaigns are scoped to a legal entity, responsible branch, and optional location/category. Campaigns transition from draft to active to completed. Active campaigns accept scans and manual tag entry. Each scan carries a client-generated event ID, so offline clients can queue scans and replay them safely after reconnecting. Replays are idempotent; unknown and duplicate identifiers are retained as explicit scan exceptions rather than replacing valid captures.

Completing a campaign reconciles expected assets against captured scans and records missing, unexpected, moved and custody-mismatch discrepancies with expected/observed snapshots. Authorized resolution records the outcome, reason, evidence reference, actor and timestamp. Resolution history is immutable.

API:
- `GET|POST /api/assets/{id}/custody`
- `GET|POST /api/assets/{id}/identifiers`
- `POST /api/inventory-campaigns`
- `GET /api/inventory-campaigns/{id}`
- `POST /api/inventory-campaigns/{id}/start`
- `GET|POST /api/inventory-campaigns/{id}/scans`
- `POST /api/inventory-campaigns/{id}/complete`
- `GET /api/inventory-campaigns/{id}/discrepancies`
- `POST /api/inventory-discrepancies/{id}/resolve`

This increment is API-first. Native mobile applications, camera/scanner hardware integrations, printable label templates and background bulk synchronization are not included; offline-tolerant clients can safely replay individual scan events using their client event IDs.


## GL integration, audit, reports and reconciliation (Issue #7)

The GL layer is an export boundary, not a replacement general ledger. Entity-scoped GL accounts and effective-dated, book-specific mappings drive balanced journal previews for posted depreciation runs and supported lifecycle transactions. Capitalizations/cost adjustments use fixed-asset and offset accounts; disposals/retirements remove gross cost and accumulated depreciation and recognize proceeds plus gain/loss; reversals invert the original journal lines. Transfers remain non-financial events.

Journal batches are previewed before export. Export validates the source period, active accounts, currency consistency, stored totals, line count and exact debit/credit balance. Exported batches and lines are immutable; retries return the same batch and do not duplicate entries. Account mappings are versioned and append-only.

GL trial-balance imports are entity-, period- and currency-scoped, balanced, immutable and idempotent. Reconciliation compares imported account balances with cumulative exported subledger movements through the selected period, and stores matched/unmatched differences plus source journal batch references.

Append-only audit events capture actor, action, object, timestamp, effective date where available, correlation/source reference and before/after snapshots for depreciation, lifecycle, custody, inventory, GL imports, journal exports and reconciliation runs. Auditors receive read-only GL, audit and report permissions.

Financial reports include asset register, cost roll-forward, accumulated depreciation, depreciation expense, net book value, additions/disposals and asset movements. Financial reports are book-scoped and accept legal entity, date range and optional status filters.

API:
- `GET|POST /api/gl/accounts`
- `GET|POST /api/gl/mappings`
- `POST /api/gl/journals/preview`
- `GET /api/gl/journals/{id}`
- `POST /api/gl/journals/{id}/export`
- `POST /api/gl/balances/import`
- `POST /api/gl/reconciliation`
- `GET /api/reports/{report_type}`
- `GET /api/audit-events`

Supported report types: `asset_register`, `cost_roll_forward`, `accumulated_depreciation`, `depreciation_expense`, `net_book_value`, `additions_disposals`, and `asset_movements`.

This increment creates exportable balanced journal batches and reconciliation evidence. It does not write directly into an external ERP/GL, replace the general ledger, or certify jurisdiction-specific compliance. Subledger reconciliation assumes the imported trial balance and exported journal history share the same opening-balance baseline.
