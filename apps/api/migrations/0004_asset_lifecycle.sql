-- Asset lifecycle events are append-only once posted.
CREATE TABLE asset_lifecycle_events (
  id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
  legal_entity_id UUID NOT NULL,
  asset_id UUID NOT NULL,
  event_type VARCHAR(24) NOT NULL CHECK (event_type IN ('capitalization','cost_adjustment','transfer','retirement','disposal','reversal')),
  accounting_period_id UUID NOT NULL,
  effective_date DATE NOT NULL,
  status VARCHAR(16) NOT NULL DEFAULT 'draft' CHECK (status IN ('draft','posted')),
  idempotency_key VARCHAR(120) NOT NULL,
  reason TEXT NOT NULL,
  source_reference VARCHAR(160),
  amount NUMERIC(20,4),
  proceeds NUMERIC(20,4),
  disposal_percent NUMERIC(7,4),
  destination_branch_id UUID,
  destination_location_id UUID,
  reversal_of UUID REFERENCES asset_lifecycle_events(id) ON DELETE RESTRICT,
  before_snapshot JSONB NOT NULL,
  after_snapshot JSONB NOT NULL,
  created_by UUID NOT NULL REFERENCES users(id),
  created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
  posted_by UUID REFERENCES users(id),
  posted_at TIMESTAMPTZ,
  UNIQUE (legal_entity_id, idempotency_key),
  UNIQUE (id, legal_entity_id),
  CHECK (amount IS NULL OR amount <> 0),
  CHECK (proceeds IS NULL OR proceeds >= 0),
  CHECK (disposal_percent IS NULL OR (disposal_percent > 0 AND disposal_percent <= 100)),
  CHECK ((event_type = 'reversal') = (reversal_of IS NOT NULL)),
  FOREIGN KEY (asset_id, legal_entity_id) REFERENCES assets(id, legal_entity_id) ON DELETE RESTRICT,
  FOREIGN KEY (accounting_period_id, legal_entity_id) REFERENCES accounting_periods(id, legal_entity_id),
  FOREIGN KEY (destination_branch_id, legal_entity_id) REFERENCES branches(id, legal_entity_id),
  FOREIGN KEY (destination_location_id, destination_branch_id) REFERENCES locations(id, branch_id)
);
CREATE INDEX asset_lifecycle_asset_timeline_idx
  ON asset_lifecycle_events(legal_entity_id, asset_id, effective_date DESC, created_at DESC);
CREATE INDEX asset_lifecycle_period_idx
  ON asset_lifecycle_events(accounting_period_id, status, effective_date);
CREATE UNIQUE INDEX asset_lifecycle_one_posted_reversal_idx
  ON asset_lifecycle_events(reversal_of)
  WHERE reversal_of IS NOT NULL AND status = 'posted';

CREATE TABLE asset_lifecycle_book_entries (
  id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
  event_id UUID NOT NULL,
  legal_entity_id UUID NOT NULL,
  asset_id UUID NOT NULL,
  accounting_book_id UUID NOT NULL,
  cost_before NUMERIC(20,4) NOT NULL,
  cost_delta NUMERIC(20,4) NOT NULL DEFAULT 0,
  cost_after NUMERIC(20,4) NOT NULL,
  accumulated_depreciation_before NUMERIC(20,4) NOT NULL DEFAULT 0,
  accumulated_depreciation_delta NUMERIC(20,4) NOT NULL DEFAULT 0,
  accumulated_depreciation_after NUMERIC(20,4) NOT NULL DEFAULT 0,
  proceeds NUMERIC(20,4) NOT NULL DEFAULT 0,
  carrying_value_delta NUMERIC(20,4) NOT NULL DEFAULT 0,
  snapshot JSONB NOT NULL,
  created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
  FOREIGN KEY (event_id, legal_entity_id) REFERENCES asset_lifecycle_events(id, legal_entity_id) ON DELETE RESTRICT,
  FOREIGN KEY (asset_id, legal_entity_id) REFERENCES assets(id, legal_entity_id) ON DELETE RESTRICT,
  FOREIGN KEY (accounting_book_id, legal_entity_id) REFERENCES accounting_books(id, legal_entity_id) ON DELETE RESTRICT,
  UNIQUE(event_id, accounting_book_id)
);
CREATE INDEX asset_lifecycle_book_entries_asset_idx
  ON asset_lifecycle_book_entries(legal_entity_id, asset_id, accounting_book_id);

CREATE FUNCTION prevent_posted_lifecycle_event_mutation() RETURNS trigger
LANGUAGE plpgsql AS $fn$
BEGIN
  IF OLD.status = 'posted' THEN
    RAISE EXCEPTION 'posted asset lifecycle events are immutable';
  END IF;
  IF TG_OP = 'DELETE' THEN
    RETURN OLD;
  END IF;
  RETURN NEW;
END;
$fn$;
CREATE TRIGGER asset_lifecycle_events_immutable_after_post
BEFORE UPDATE OR DELETE ON asset_lifecycle_events
FOR EACH ROW EXECUTE FUNCTION prevent_posted_lifecycle_event_mutation();

CREATE FUNCTION prevent_posted_lifecycle_entry_mutation() RETURNS trigger
LANGUAGE plpgsql AS $fn$
DECLARE event_status VARCHAR(16);
BEGIN
  IF TG_OP = 'DELETE' THEN
    SELECT status INTO event_status FROM asset_lifecycle_events WHERE id = OLD.event_id;
  ELSE
    SELECT status INTO event_status FROM asset_lifecycle_events WHERE id = NEW.event_id;
  END IF;
  IF event_status = 'posted' THEN
    RAISE EXCEPTION 'book entries of posted lifecycle events are immutable';
  END IF;
  IF TG_OP = 'DELETE' THEN
    RETURN OLD;
  END IF;
  RETURN NEW;
END;
$fn$;
CREATE TRIGGER asset_lifecycle_book_entries_immutable_after_post
BEFORE INSERT OR UPDATE OR DELETE ON asset_lifecycle_book_entries
FOR EACH ROW EXECUTE FUNCTION prevent_posted_lifecycle_entry_mutation();

INSERT INTO permissions(name,description) VALUES
  ('lifecycle:read','View asset lifecycle history'),
  ('lifecycle:write','Create asset lifecycle transaction drafts'),
  ('lifecycle:approve','Approve and post asset lifecycle transactions')
ON CONFLICT(name) DO NOTHING;
INSERT INTO role_permissions(role_id,permission_id)
SELECT r.id,p.id FROM roles r CROSS JOIN permissions p
WHERE r.name IN ('administrator','asset_accountant')
  AND p.name IN ('lifecycle:read','lifecycle:write','lifecycle:approve')
ON CONFLICT DO NOTHING;
INSERT INTO role_permissions(role_id,permission_id)
SELECT r.id,p.id FROM roles r CROSS JOIN permissions p
WHERE r.name='auditor' AND p.name='lifecycle:read'
ON CONFLICT DO NOTHING;
