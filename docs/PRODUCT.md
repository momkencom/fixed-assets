# Product Requirements — Momken Fixed Assets

## Vision
Deliver a dependable enterprise fixed-assets subledger as an independent alternative to Oracle Fixed Assets, usable by organizations with local accounting requirements and controlled on-premises deployment.

## Initial assumptions
- One legal entity with multiple branches initially; schema must not block additional entities.
- Yemen-first localization; functional currency defaults to YER but is configurable.
- Arabic-first RTL interface with English localization.
- Username/password authentication with role-based authorization.
- Excel/CSV opening asset import.
- PostgreSQL production database.
- Responsive web application with barcode/QR support.

## Users
- Fixed asset accountant: maintains assets, books, and depreciation.
- Asset custodian: confirms custody and physical existence.
- Branch asset officer: manages branch inventory and transfers.
- Finance controller: reviews journals, reconciliations, and period close.
- Auditor: read-only access to records, approvals, and audit evidence.
- System administrator: manages organization, users, roles, and configuration.

## MVP capabilities
1. Organization and access: legal entity, branches, locations, accounting periods, users, roles, and permissions.
2. Asset foundation: categories, asset register, tags, serial numbers, components, locations, custodians, attachments, and status.
3. Acquisition and opening balances: acquisition details, capitalization date, cost components, source references, and validated spreadsheet imports.
4. Asset books: separate corporate/local/tax book policies and book-specific depreciation attributes.
5. Depreciation: straight-line baseline, monthly schedule, preview, run, approval/posting controls, and reproducible calculation snapshots.
6. Lifecycle: transfer, adjustment, impairment/revaluation foundation, retirement/disposal, and complete transaction history.
7. Physical controls: custody assignment, barcode/QR labels, inventory campaigns, count results, discrepancies, and resolution.
8. Accounting integration: configurable account mappings, balanced journal preview/export, import validation, and subledger-to-GL reconciliation.
9. Reporting: asset register, cost roll-forward, accumulated depreciation, depreciation expense, net book value, additions/disposals, movement, and reconciliation.
10. Audit and approvals: append-only audit trail, maker-checker controls, approval history, and period locks.

## Accounting controls
- Monetary calculations use decimal arithmetic and explicit precision/rounding rules.
- Every depreciation run is identified by book, period, policy version, and unique run ID.
- A run cannot be posted twice; closed periods reject ordinary backdated transactions.
- Posted journal batches balance by ledger and currency.
- Transfers preserve traceable cost and accumulated depreciation.
- Retired assets stop ordinary depreciation according to configured effective-date convention.
- Corrections use reversal/adjustment workflows; posted records are not overwritten.

## Deferred until validated
- Declining-balance and units-of-production depreciation.
- Lease accounting, project/CIP capitalization, componentization automation.
- Automated procurement/AP integrations and external identity providers.
- AI-assisted asset classification, forecasting, or predictive maintenance.
- Microservices and event streaming.

## Non-goals for MVP
- Replacing the general ledger or full ERP.
- Payroll, procurement, inventory valuation, or banking.
- Claiming IFRS or local tax compliance without accountant and jurisdiction-specific validation.

## Acceptance principles
- Every accounting rule has worked examples and edge-case tests.
- Every import reports row-level errors and can be safely retried.
- Every posted transaction is auditable and reconcilable.
- Users cannot access assets or accounting data outside their authorized entity and role.
- Arabic and English layouts remain usable on desktop and mobile.
