CREATE TABLE asset_custody_events (
 id UUID PRIMARY KEY DEFAULT gen_random_uuid(), legal_entity_id UUID NOT NULL, asset_id UUID NOT NULL,
 custodian_user_id UUID REFERENCES users(id), effective_date DATE NOT NULL, reason TEXT NOT NULL,
 evidence_reference VARCHAR(200), recorded_by UUID NOT NULL REFERENCES users(id), recorded_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
 FOREIGN KEY(asset_id,legal_entity_id) REFERENCES assets(id,legal_entity_id) ON DELETE RESTRICT
);
CREATE INDEX asset_custody_history_idx ON asset_custody_events(legal_entity_id,asset_id,effective_date DESC,recorded_at DESC);
CREATE TABLE asset_identifiers (
 id UUID PRIMARY KEY DEFAULT gen_random_uuid(), legal_entity_id UUID NOT NULL, asset_id UUID NOT NULL,
 identifier_type VARCHAR(12) NOT NULL CHECK(identifier_type IN ('qr','barcode')),
 identifier_value VARCHAR(120) NOT NULL UNIQUE, is_active BOOLEAN NOT NULL DEFAULT TRUE,
 created_by UUID NOT NULL REFERENCES users(id), created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
 FOREIGN KEY(asset_id,legal_entity_id) REFERENCES assets(id,legal_entity_id) ON DELETE RESTRICT
);
CREATE UNIQUE INDEX asset_identifiers_active_type_idx ON asset_identifiers(asset_id,identifier_type) WHERE is_active;
CREATE TABLE inventory_campaigns (
 id UUID PRIMARY KEY DEFAULT gen_random_uuid(), legal_entity_id UUID NOT NULL REFERENCES legal_entities(id) ON DELETE RESTRICT,
 code VARCHAR(40) NOT NULL, name VARCHAR(200) NOT NULL, branch_id UUID NOT NULL, location_id UUID, category_id UUID,
 status VARCHAR(16) NOT NULL DEFAULT 'draft' CHECK(status IN ('draft','active','completed')),
 created_by UUID NOT NULL REFERENCES users(id), created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(), started_at TIMESTAMPTZ, completed_at TIMESTAMPTZ,
 FOREIGN KEY(branch_id,legal_entity_id) REFERENCES branches(id,legal_entity_id),
 FOREIGN KEY(location_id,branch_id) REFERENCES locations(id,branch_id),
 FOREIGN KEY(category_id,legal_entity_id) REFERENCES asset_categories(id,legal_entity_id),
 UNIQUE(legal_entity_id,code), UNIQUE(id,legal_entity_id)
);
CREATE TABLE inventory_campaign_expected_assets (
 campaign_id UUID NOT NULL,
 legal_entity_id UUID NOT NULL,
 asset_id UUID NOT NULL,
 expected_branch_id UUID NOT NULL,
 expected_location_id UUID,
 expected_custodian_user_id UUID,
 captured_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
 PRIMARY KEY(campaign_id,asset_id),
 FOREIGN KEY(campaign_id,legal_entity_id) REFERENCES inventory_campaigns(id,legal_entity_id) ON DELETE RESTRICT,
 FOREIGN KEY(asset_id,legal_entity_id) REFERENCES assets(id,legal_entity_id) ON DELETE RESTRICT,
 FOREIGN KEY(expected_branch_id,legal_entity_id) REFERENCES branches(id,legal_entity_id) ON DELETE RESTRICT,
 FOREIGN KEY(expected_location_id,expected_branch_id) REFERENCES locations(id,branch_id),
 FOREIGN KEY(expected_custodian_user_id) REFERENCES users(id)
);
CREATE INDEX inventory_campaign_expected_assets_idx ON inventory_campaign_expected_assets(campaign_id,asset_id);
CREATE TABLE inventory_scan_attempts (
 id UUID PRIMARY KEY DEFAULT gen_random_uuid(), campaign_id UUID NOT NULL, legal_entity_id UUID NOT NULL,
 client_event_id VARCHAR(120) NOT NULL, raw_identifier VARCHAR(160) NOT NULL, asset_id UUID REFERENCES assets(id) ON DELETE RESTRICT,
 scan_status VARCHAR(16) NOT NULL CHECK(scan_status IN ('captured','unknown','duplicate')),
 observed_branch_id UUID REFERENCES branches(id), observed_location_id UUID REFERENCES locations(id),
 observed_custodian_user_id UUID REFERENCES users(id), scanned_by UUID NOT NULL REFERENCES users(id),
 scanned_at TIMESTAMPTZ NOT NULL DEFAULT NOW(), note TEXT NOT NULL DEFAULT '', UNIQUE(campaign_id,client_event_id),
 FOREIGN KEY(campaign_id,legal_entity_id) REFERENCES inventory_campaigns(id,legal_entity_id) ON DELETE RESTRICT,
 FOREIGN KEY(asset_id,legal_entity_id) REFERENCES assets(id,legal_entity_id) ON DELETE RESTRICT,
 FOREIGN KEY(observed_branch_id,legal_entity_id) REFERENCES branches(id,legal_entity_id) ON DELETE RESTRICT
);
CREATE UNIQUE INDEX inventory_one_valid_scan_per_asset_idx ON inventory_scan_attempts(campaign_id,asset_id) WHERE scan_status='captured' AND asset_id IS NOT NULL;
CREATE TABLE inventory_discrepancies (
 id UUID PRIMARY KEY DEFAULT gen_random_uuid(), campaign_id UUID NOT NULL, legal_entity_id UUID NOT NULL,
 asset_id UUID,
 discrepancy_type VARCHAR(24) NOT NULL CHECK(discrepancy_type IN ('missing','unexpected','moved','custody_mismatch')),
 expected_snapshot JSONB NOT NULL DEFAULT '{}'::jsonb, observed_snapshot JSONB NOT NULL DEFAULT '{}'::jsonb,
 status VARCHAR(12) NOT NULL DEFAULT 'open' CHECK(status IN ('open','resolved')), created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
 UNIQUE(campaign_id,asset_id,discrepancy_type),
 FOREIGN KEY(campaign_id,legal_entity_id) REFERENCES inventory_campaigns(id,legal_entity_id) ON DELETE RESTRICT,
 FOREIGN KEY(asset_id,legal_entity_id) REFERENCES assets(id,legal_entity_id) ON DELETE RESTRICT
);
CREATE TABLE inventory_discrepancy_resolutions (
 id UUID PRIMARY KEY DEFAULT gen_random_uuid(), discrepancy_id UUID NOT NULL REFERENCES inventory_discrepancies(id) ON DELETE RESTRICT,
 resolution VARCHAR(24) NOT NULL, reason TEXT NOT NULL, evidence_reference VARCHAR(200),
 resolved_by UUID NOT NULL REFERENCES users(id), resolved_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
INSERT INTO permissions(name,description) VALUES
 ('custody:read','View asset custody history'),('custody:write','Assign or change asset custody'),
 ('inventory:read','View physical inventory campaigns and results'),('inventory:write','Create campaigns and capture scans'),
 ('inventory:resolve','Resolve inventory discrepancies') ON CONFLICT(name) DO NOTHING;
INSERT INTO role_permissions(role_id,permission_id)
SELECT r.id,p.id FROM roles r CROSS JOIN permissions p
WHERE (r.name IN ('administrator','asset_accountant','branch_officer') AND p.name IN ('custody:read','custody:write','inventory:read','inventory:write','inventory:resolve'))
 OR (r.name='auditor' AND p.name IN ('custody:read','inventory:read')) ON CONFLICT DO NOTHING;

CREATE FUNCTION prevent_inventory_resolution_mutation() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
 RAISE EXCEPTION 'inventory discrepancy resolution history is immutable';
END;
$$;
CREATE TRIGGER inventory_resolutions_immutable
BEFORE UPDATE OR DELETE ON inventory_discrepancy_resolutions
FOR EACH ROW EXECUTE FUNCTION prevent_inventory_resolution_mutation();

CREATE FUNCTION prevent_custody_history_mutation() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
 RAISE EXCEPTION 'custody history is append-only';
END;
$$;
CREATE TRIGGER asset_custody_history_append_only
BEFORE UPDATE OR DELETE ON asset_custody_events
FOR EACH ROW EXECUTE FUNCTION prevent_custody_history_mutation();

CREATE FUNCTION prevent_inventory_scan_mutation() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
 RAISE EXCEPTION 'inventory scan attempts are append-only';
END;
$$;
CREATE TRIGGER inventory_scan_attempts_append_only
BEFORE UPDATE OR DELETE ON inventory_scan_attempts
FOR EACH ROW EXECUTE FUNCTION prevent_inventory_scan_mutation();

CREATE FUNCTION protect_inventory_discrepancy_history() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
 IF TG_OP='DELETE' THEN
  RAISE EXCEPTION 'inventory discrepancy history cannot be deleted';
 END IF;
 IF NEW.campaign_id IS DISTINCT FROM OLD.campaign_id
 OR NEW.legal_entity_id IS DISTINCT FROM OLD.legal_entity_id
 OR NEW.asset_id IS DISTINCT FROM OLD.asset_id
 OR NEW.discrepancy_type IS DISTINCT FROM OLD.discrepancy_type
 OR NEW.expected_snapshot IS DISTINCT FROM OLD.expected_snapshot
 OR NEW.observed_snapshot IS DISTINCT FROM OLD.observed_snapshot
 OR NEW.created_at IS DISTINCT FROM OLD.created_at
 OR OLD.status <> 'open' OR NEW.status <> 'resolved' THEN
  RAISE EXCEPTION 'only open-to-resolved discrepancy transitions are allowed';
 END IF;
 RETURN NEW;
END;
$$;
CREATE TRIGGER inventory_discrepancies_audited_resolution
BEFORE UPDATE OR DELETE ON inventory_discrepancies
FOR EACH ROW EXECUTE FUNCTION protect_inventory_discrepancy_history();
