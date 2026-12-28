# Architecture — initial decisions

## System shape
Start with a modular monolith and a single PostgreSQL source of truth. Keep module boundaries clear in code, but do not introduce distributed services, brokers, or multiple databases before operational needs justify them.

## Proposed components
- `apps/web`: React + TypeScript + Vite, shadcn/ui, Arabic RTL and English.
- `apps/api`: Rust HTTP API and domain/application modules.
- PostgreSQL: transactional persistence, constraints, indexes, and migrations.
- OpenAPI: versioned HTTP contract consumed by the web client.
- Docker: reproducible local and on-premises runtime.

## Backend modules
- identity: users, roles, permissions, sessions.
- organization: legal entities, branches, locations, calendars, periods.
- assets: asset master, categories, components, documents, custodians.
- acquisition: additions, capitalization, opening balances, imports.
- books: accounting books and policy versions.
- depreciation: schedules, calculation engine, runs, approvals.
- lifecycle: transfers, adjustments, impairment/revaluation, retirement.
- physical: inventory campaigns, barcode/QR, custody verification.
- accounting: account mappings, journal preview/export, reconciliation.
- audit: append-only business events and evidence.

## Critical constraints
- Decimal types for money and exact quantities.
- Accounting dates stored as dates; audit timestamps stored in UTC.
- Snapshot depreciation inputs and policy versions for reproducibility.
- Enforce uniqueness and referential integrity in PostgreSQL.
- Make long-running imports and depreciation runs restartable and idempotent.
- Record actor, action, object, effective date, timestamp, correlation ID, and immutable change reference in audit events.
- Enforce authorization at API/service boundaries, never only in the UI.

## Delivery order
1. Repository/tooling and CI baseline.
2. Identity, organization, roles, and accounting periods.
3. Asset register and opening imports.
4. Books and straight-line depreciation with test vectors.
5. Lifecycle, custody, physical inventory, and retirement.
6. Journal integration, reconciliation, reports, and operational hardening.

## Deployment
- Docker Compose for local development and on-premises installation.
- PostgreSQL backups and restore verification before production use.
- GitHub Actions for formatting, tests, lint, and builds.
- Coolify deployment after a repeatable container build exists.
