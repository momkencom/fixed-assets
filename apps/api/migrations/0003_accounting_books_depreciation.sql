CREATE TABLE accounting_books (
 id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
 legal_entity_id UUID NOT NULL REFERENCES legal_entities(id) ON DELETE RESTRICT,
 code VARCHAR(30) NOT NULL,
 name VARCHAR(160) NOT NULL,
 book_type VARCHAR(20) NOT NULL DEFAULT 'financial' CHECK(book_type IN ('financial','management','tax')),
 currency CHAR(3) NOT NULL,
 is_active BOOLEAN NOT NULL DEFAULT TRUE,
 created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
 UNIQUE(legal_entity_id,code),
 UNIQUE(id,legal_entity_id)
);
CREATE TABLE depreciation_policies (
 id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
 accounting_book_id UUID NOT NULL REFERENCES accounting_books(id) ON DELETE RESTRICT,
 version INTEGER NOT NULL CHECK(version > 0),
 method VARCHAR(30) NOT NULL DEFAULT 'straight_line' CHECK(method='straight_line'),
 convention VARCHAR(24) NOT NULL DEFAULT 'full_month' CHECK(convention IN ('full_month','next_month','daily_prorata')),
 rounding_scale SMALLINT NOT NULL DEFAULT 2 CHECK(rounding_scale BETWEEN 0 AND 4),
 effective_from DATE NOT NULL,
 created_by UUID NOT NULL REFERENCES users(id),
 created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
 UNIQUE(accounting_book_id,version),
 UNIQUE(id,accounting_book_id)
);
ALTER TABLE assets ADD CONSTRAINT assets_id_entity_unique UNIQUE(id, legal_entity_id);
CREATE TABLE asset_book_balances (
 id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
 legal_entity_id UUID NOT NULL,
 asset_id UUID NOT NULL REFERENCES assets(id) ON DELETE RESTRICT,
 accounting_book_id UUID NOT NULL,
 policy_id UUID NOT NULL,
 acquisition_cost NUMERIC(20,4) NOT NULL CHECK(acquisition_cost > 0),
 residual_value NUMERIC(20,4) NOT NULL CHECK(residual_value >= 0 AND residual_value <= acquisition_cost),
 useful_life_months INTEGER NOT NULL CHECK(useful_life_months > 0),
 in_service_date DATE NOT NULL,
 created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
 updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
 FOREIGN KEY(asset_id,legal_entity_id) REFERENCES assets(id,legal_entity_id),
 FOREIGN KEY(accounting_book_id,legal_entity_id) REFERENCES accounting_books(id,legal_entity_id),
 FOREIGN KEY(policy_id,accounting_book_id) REFERENCES depreciation_policies(id,accounting_book_id),
 UNIQUE(asset_id,accounting_book_id),
 UNIQUE(id,accounting_book_id)
);
CREATE TABLE depreciation_runs (
 id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
 legal_entity_id UUID NOT NULL REFERENCES legal_entities(id) ON DELETE RESTRICT,
 accounting_book_id UUID NOT NULL REFERENCES accounting_books(id) ON DELETE RESTRICT,
 accounting_period_id UUID NOT NULL REFERENCES accounting_periods(id) ON DELETE RESTRICT,
 idempotency_key VARCHAR(120) NOT NULL,
 status VARCHAR(16) NOT NULL DEFAULT 'previewed' CHECK(status IN ('previewed','posted')),
 currency CHAR(3) NOT NULL,
 total_depreciation NUMERIC(20,4) NOT NULL DEFAULT 0,
 asset_count INTEGER NOT NULL DEFAULT 0,
 snapshot JSONB NOT NULL,
 created_by UUID NOT NULL REFERENCES users(id),
 created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
 posted_by UUID REFERENCES users(id),
 posted_at TIMESTAMPTZ,
 UNIQUE(legal_entity_id,accounting_book_id,accounting_period_id,idempotency_key),
 UNIQUE(id,accounting_book_id)
);
CREATE TABLE depreciation_run_lines (
 id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
 run_id UUID NOT NULL,
 accounting_book_id UUID NOT NULL,
 asset_id UUID NOT NULL REFERENCES assets(id) ON DELETE RESTRICT,
 policy_id UUID NOT NULL REFERENCES depreciation_policies(id) ON DELETE RESTRICT,
 period_start DATE NOT NULL,
 period_end DATE NOT NULL,
 opening_accumulated_depreciation NUMERIC(20,4) NOT NULL,
 depreciation_amount NUMERIC(20,4) NOT NULL CHECK(depreciation_amount >= 0),
 closing_accumulated_depreciation NUMERIC(20,4) NOT NULL,
 calculation_snapshot JSONB NOT NULL,
 FOREIGN KEY(run_id,accounting_book_id) REFERENCES depreciation_runs(id,accounting_book_id) ON DELETE RESTRICT,
 UNIQUE(run_id,asset_id)
);
CREATE INDEX depreciation_runs_period_idx ON depreciation_runs(accounting_book_id,accounting_period_id,status);
INSERT INTO permissions(name,description) VALUES
 ('accounting:read','View accounting books and depreciation'),
 ('accounting:write','Manage accounting books and depreciation runs')
ON CONFLICT(name) DO NOTHING;
INSERT INTO role_permissions(role_id,permission_id)
 SELECT r.id,p.id FROM roles r CROSS JOIN permissions p
 WHERE r.name IN ('administrator','asset_accountant') AND p.name IN ('accounting:read','accounting:write')
ON CONFLICT DO NOTHING;
INSERT INTO role_permissions(role_id,permission_id)
 SELECT r.id,p.id FROM roles r JOIN permissions p ON p.name='accounting:read'
 WHERE r.name='auditor'
ON CONFLICT DO NOTHING;
