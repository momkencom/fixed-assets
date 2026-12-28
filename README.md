# Momken Fixed Assets

An independent enterprise fixed-asset management platform focused on controlled asset lifecycle, multi-book depreciation, auditability, and accounting integration.

## Delivery status

- [x] Product and architecture specifications.
- [x] Issue #2 foundation: Rust API, PostgreSQL schema, Argon2id authentication, hashed sessions, RBAC, entity-scoped organization access, Arabic-first React shell and CI workflow.
- [ ] Asset register and opening imports (#3).
- [ ] Accounting books and depreciation engine (#4).
- [ ] Asset lifecycle (#5).
- [ ] Custody and physical inventory (#6).
- [ ] GL, audit reporting and reconciliation (#7).

## Technology

- Web: React + TypeScript + Vite.
- API: Rust + Axum + SQLx.
- Database: PostgreSQL.
- Delivery: Docker Compose and GitHub Actions.
- Languages: Arabic-first RTL and English.

## Local development

1. Copy `.env.example` to `.env` and replace every example secret.
2. Start PostgreSQL: `docker compose up -d postgres`.
3. Export `DATABASE_URL`, `API_PORT`, `WEB_ORIGIN`, `COOKIE_SECURE` and optional bootstrap variables from `.env`.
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

Administration endpoints require an active session and explicit permission. Default roles: `administrator`, `asset_accountant`, `branch_officer`, `auditor`. User access to entities is explicitly assigned and checked server-side.

## Security and readiness

Passwords use Argon2id. Random session tokens are stored only as SHA-256 hashes. Cookies are HttpOnly and SameSite=Lax; enable `COOKIE_SECURE=true` behind HTTPS. Mutating endpoints reject a supplied Origin that differs from `WEB_ORIGIN`. Configure CORS narrowly. Before production, add rate limiting, CSRF protection for all deployment topologies, password reset/rotation, backup/restore drills and an independent security review.

This foundation is not a production-ready accounting system. No IFRS or local tax compliance is claimed.
