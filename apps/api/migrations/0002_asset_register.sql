ALTER TABLE branches ADD CONSTRAINT branches_id_entity_unique UNIQUE(id, legal_entity_id);
ALTER TABLE locations ADD CONSTRAINT locations_id_branch_unique UNIQUE(id, branch_id);
CREATE TABLE asset_categories (
 id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
 legal_entity_id UUID NOT NULL REFERENCES legal_entities(id) ON DELETE RESTRICT,
 code VARCHAR(30) NOT NULL,
 name VARCHAR(200) NOT NULL,
 default_useful_life_months INTEGER NOT NULL CHECK(default_useful_life_months > 0),
 created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
 UNIQUE(legal_entity_id, code),
 UNIQUE(id, legal_entity_id)
);
CREATE TABLE assets (
 id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
 legal_entity_id UUID NOT NULL REFERENCES legal_entities(id) ON DELETE RESTRICT,
 category_id UUID NOT NULL,
 branch_id UUID NOT NULL,
 location_id UUID,
 asset_tag VARCHAR(80) NOT NULL,
 name VARCHAR(200) NOT NULL,
 description TEXT NOT NULL DEFAULT '',
 serial_number VARCHAR(120),
 acquisition_date DATE NOT NULL,
 in_service_date DATE NOT NULL,
 acquisition_cost NUMERIC(20,4) NOT NULL CHECK(acquisition_cost > 0),
 residual_value NUMERIC(20,4) NOT NULL DEFAULT 0 CHECK(residual_value >= 0),
 useful_life_months INTEGER NOT NULL CHECK(useful_life_months > 0),
 status VARCHAR(20) NOT NULL DEFAULT 'active' CHECK(status IN ('active','in_storage','retired')),
 created_by UUID NOT NULL REFERENCES users(id),
 created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
 updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
 CHECK(residual_value <= acquisition_cost),
 CHECK(acquisition_date <= in_service_date),
 FOREIGN KEY(category_id, legal_entity_id) REFERENCES asset_categories(id, legal_entity_id),
 FOREIGN KEY(branch_id, legal_entity_id) REFERENCES branches(id, legal_entity_id),
 FOREIGN KEY(location_id, branch_id) REFERENCES locations(id, branch_id),
 UNIQUE(legal_entity_id, asset_tag)
);
CREATE UNIQUE INDEX assets_entity_serial_unique ON assets(legal_entity_id, serial_number) WHERE serial_number IS NOT NULL AND serial_number <> '';
CREATE INDEX assets_register_sort_idx ON assets(legal_entity_id, created_at DESC, id DESC);
CREATE INDEX assets_register_category_idx ON assets(legal_entity_id, category_id);
CREATE INDEX assets_register_branch_idx ON assets(legal_entity_id, branch_id);
CREATE TABLE asset_import_batches (
 id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
 legal_entity_id UUID NOT NULL REFERENCES legal_entities(id) ON DELETE RESTRICT,
 uploaded_by UUID NOT NULL REFERENCES users(id),
 filename VARCHAR(255) NOT NULL,
 status VARCHAR(20) NOT NULL DEFAULT 'previewed' CHECK(status IN ('previewed','completed','failed')),
 total_rows INTEGER NOT NULL DEFAULT 0,
 created_count INTEGER NOT NULL DEFAULT 0,
 skipped_count INTEGER NOT NULL DEFAULT 0,
 rejected_count INTEGER NOT NULL DEFAULT 0,
 created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
 completed_at TIMESTAMPTZ
);
CREATE TABLE asset_import_rows (
 id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
 batch_id UUID NOT NULL REFERENCES asset_import_batches(id) ON DELETE CASCADE,
 row_number INTEGER NOT NULL,
 payload JSONB NOT NULL,
 errors JSONB NOT NULL DEFAULT '[]'::jsonb,
 status VARCHAR(16) NOT NULL CHECK(status IN ('accepted','rejected','created','skipped')),
 UNIQUE(batch_id, row_number)
);
CREATE INDEX asset_import_rows_batch_idx ON asset_import_rows(batch_id, row_number);
INSERT INTO permissions(name,description) VALUES
 ('assets:read','View asset register'),
 ('assets:write','Create and update assets'),
 ('imports:read','View asset import batches'),
 ('imports:write','Preview and confirm asset imports')
ON CONFLICT(name) DO NOTHING;
INSERT INTO role_permissions(role_id,permission_id)
 SELECT r.id,p.id FROM roles r CROSS JOIN permissions p
 WHERE r.name='administrator' AND p.name IN ('assets:read','assets:write','imports:read','imports:write')
ON CONFLICT DO NOTHING;
INSERT INTO role_permissions(role_id,permission_id)
 SELECT r.id,p.id FROM roles r CROSS JOIN permissions p
 WHERE r.name='asset_accountant' AND p.name IN ('assets:read','assets:write','imports:read','imports:write')
ON CONFLICT DO NOTHING;
INSERT INTO role_permissions(role_id,permission_id)
 SELECT r.id,p.id FROM roles r CROSS JOIN permissions p
 WHERE r.name='branch_officer' AND p.name='assets:read'
ON CONFLICT DO NOTHING;
