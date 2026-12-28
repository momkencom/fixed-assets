# Momken Fixed Assets

An independent, enterprise-grade fixed asset management platform designed for controlled asset lifecycle, multi-book depreciation, auditability, and reliable accounting integration.

> Original implementation. Oracle Fixed Assets is only a high-level market reference; no proprietary source, confidential documentation, or branding is reproduced.

## Product goals
- Trusted asset register across legal entities, branches, locations, and custodians.
- Multiple accounting books with independently configured depreciation policies.
- Reproducible depreciation using decimal arithmetic and versioned policy snapshots.
- Controlled acquisitions, capitalization, transfers, impairment, revaluation, and retirement.
- Physical inventory, barcode/QR identification, custody, and audit trails.
- Validated general-ledger imports/exports and reconciliation.
- Arabic-first RTL and English interfaces.
- On-premises and customer-controlled deployment.

## Initial delivery
1. Organization, users, roles, branches, locations, and accounting periods.
2. Asset register, categories, components, and opening-balance import.
3. Asset books and straight-line depreciation with monthly runs.
4. Transfers, custody, physical verification, and retirement.
5. Accounting mappings, journal preview/export, audit history, and core reports.

Advanced depreciation methods, complex lease accounting, AI features, and microservices are deferred until requirements justify them.

## Technology direction
- Web: React + TypeScript, Vite, shadcn/ui.
- API: Rust modular monolith.
- Database: PostgreSQL.
- Contract: OpenAPI.
- Delivery: Docker and GitHub Actions; Coolify-compatible deployment.

See [AGENTS.md](AGENTS.md), [product requirements](docs/PRODUCT.md), and [architecture](docs/ARCHITECTURE.md).

**Status:** Foundation and product specification in progress. Accounting behavior is not production-ready until domain rules, reconciliation, and automated tests are verified.
