# Momken Fixed Assets

An independent enterprise fixed-asset management platform focused on controlled asset lifecycle, multi-book depreciation, auditability, and accounting integration.

## Delivery status

- [x] Product and architecture specifications.
- [ ] Issue #2 foundation implementation in review: Rust API, PostgreSQL schema, Argon2id authentication, hashed sessions, RBAC, entity-scoped organization access and Arabic-first React administration shell.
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

## Security and readiness

Passwords use Argon2id. Random session tokens are stored only as SHA-256 hashes. Cookies are HttpOnly and SameSite=Lax; enable `COOKIE_SECURE=true` behind HTTPS. Configure CORS narrowly. Before production, add rate limiting, password reset/rotation, session revocation UI, backup/restore drills and an independent security review.

This foundation is not a production-ready accounting system. No IFRS or local tax compliance is claimed.
