CREATE TABLE gl_accounts (
 id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
 legal_entity_id UUID NOT NULL REFERENCES legal_entities(id) ON DELETE RESTRICT,
 code VARCHAR(40) NOT NULL, name VARCHAR(200) NOT NULL,
 account_type VARCHAR(16) NOT NULL CHECK(account_type IN ('asset','liability','equity','revenue','expense')),
 is_active BOOLEAN NOT NULL DEFAULT TRUE, created_by UUID NOT NULL REFERENCES users(id),
 created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
 UNIQUE(legal_entity_id,code), UNIQUE(id,legal_entity_id)
);

CREATE TABLE asset_gl_mappings (
 id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
 legal_entity_id UUID NOT NULL,
 accounting_book_id UUID NOT NULL,
 event_type VARCHAR(24) NOT NULL CHECK(event_type IN ('depreciation','capitalization','cost_adjustment','disposal','retirement')),
 fixed_asset_account_id UUID,
 accumulated_depreciation_account_id UUID,
 depreciation_expense_account_id UUID,
 offset_account_id UUID,
 proceeds_account_id UUID,
 gain_account_id UUID,
 loss_account_id UUID,
 effective_from DATE NOT NULL,
 is_active BOOLEAN NOT NULL DEFAULT TRUE,
 created_by UUID NOT NULL REFERENCES users(id),
 created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
 FOREIGN KEY(accounting_book_id,legal_entity_id) REFERENCES accounting_books(id,legal_entity_id) ON DELETE RESTRICT,
 FOREIGN KEY(fixed_asset_account_id,legal_entity_id) REFERENCES gl_accounts(id,legal_entity_id),
 FOREIGN KEY(accumulated_depreciation_account_id,legal_entity_id) REFERENCES gl_accounts(id,legal_entity_id),
 FOREIGN KEY(depreciation_expense_account_id,legal_entity_id) REFERENCES gl_accounts(id,legal_entity_id),
 FOREIGN KEY(offset_account_id,legal_entity_id) REFERENCES gl_accounts(id,legal_entity_id),
 FOREIGN KEY(proceeds_account_id,legal_entity_id) REFERENCES gl_accounts(id,legal_entity_id),
 FOREIGN KEY(gain_account_id,legal_entity_id) REFERENCES gl_accounts(id,legal_entity_id),
 FOREIGN KEY(loss_account_id,legal_entity_id) REFERENCES gl_accounts(id,legal_entity_id),
 UNIQUE(accounting_book_id,event_type,effective_from),
 UNIQUE(id,legal_entity_id)
);
CREATE INDEX asset_gl_mapping_lookup_idx ON asset_gl_mappings(accounting_book_id,event_type,effective_from DESC) WHERE is_active;

CREATE TABLE journal_batches (
 id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
 legal_entity_id UUID NOT NULL,
 accounting_book_id UUID NOT NULL,
 accounting_period_id UUID NOT NULL,
 source_type VARCHAR(24) NOT NULL CHECK(source_type IN ('depreciation_run','lifecycle_event')),
 source_id UUID NOT NULL,
 idempotency_key VARCHAR(120) NOT NULL,
 currency CHAR(3) NOT NULL,
 status VARCHAR(16) NOT NULL DEFAULT 'previewed' CHECK(status IN ('previewed','exported')),
 total_debit NUMERIC(20,4) NOT NULL DEFAULT 0,
 total_credit NUMERIC(20,4) NOT NULL DEFAULT 0,
 line_count INTEGER NOT NULL DEFAULT 0,
 snapshot JSONB NOT NULL DEFAULT '{}'::jsonb,
 created_by UUID NOT NULL REFERENCES users(id),
 created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
 exported_by UUID REFERENCES users(id),
 exported_at TIMESTAMPTZ,
 UNIQUE(legal_entity_id,idempotency_key),
 UNIQUE(accounting_book_id,source_type,source_id),
 UNIQUE(id,legal_entity_id),
 FOREIGN KEY(accounting_book_id,legal_entity_id) REFERENCES accounting_books(id,legal_entity_id),
 FOREIGN KEY(accounting_period_id,legal_entity_id) REFERENCES accounting_periods(id,legal_entity_id)
);
CREATE INDEX journal_batches_period_idx ON journal_batches(legal_entity_id,accounting_period_id,status);

CREATE TABLE journal_lines (
 id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
 journal_batch_id UUID NOT NULL,
 legal_entity_id UUID NOT NULL,
 line_number INTEGER NOT NULL,
 account_id UUID NOT NULL,
 asset_id UUID,
 debit NUMERIC(20,4) NOT NULL DEFAULT 0 CHECK(debit>=0),
 credit NUMERIC(20,4) NOT NULL DEFAULT 0 CHECK(credit>=0),
 currency CHAR(3) NOT NULL,
 dimensions JSONB NOT NULL DEFAULT '{}'::jsonb,
 description VARCHAR(240) NOT NULL DEFAULT '',
 FOREIGN KEY(journal_batch_id,legal_entity_id) REFERENCES journal_batches(id,legal_entity_id) ON DELETE RESTRICT,
 FOREIGN KEY(account_id,legal_entity_id) REFERENCES gl_accounts(id,legal_entity_id),
 FOREIGN KEY(asset_id,legal_entity_id) REFERENCES assets(id,legal_entity_id),
 UNIQUE(journal_batch_id,line_number),
 CHECK((debit>0 AND credit=0) OR (credit>0 AND debit=0))
);
CREATE INDEX journal_lines_account_idx ON journal_lines(legal_entity_id,account_id,journal_batch_id);

CREATE TABLE gl_balance_imports (
 id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
 legal_entity_id UUID NOT NULL,
 accounting_period_id UUID NOT NULL,
 source_reference VARCHAR(160) NOT NULL,
 idempotency_key VARCHAR(120) NOT NULL,
 is_finalized BOOLEAN NOT NULL DEFAULT FALSE,
 imported_by UUID NOT NULL REFERENCES users(id),
 imported_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
 UNIQUE(legal_entity_id,idempotency_key),
 UNIQUE(id,legal_entity_id),
 FOREIGN KEY(accounting_period_id,legal_entity_id) REFERENCES accounting_periods(id,legal_entity_id)
);
CREATE TABLE gl_balance_import_lines (
 id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
 import_id UUID NOT NULL,
 legal_entity_id UUID NOT NULL,
 account_id UUID NOT NULL,
 currency CHAR(3) NOT NULL,
 debit_balance NUMERIC(20,4) NOT NULL DEFAULT 0 CHECK(debit_balance>=0),
 credit_balance NUMERIC(20,4) NOT NULL DEFAULT 0 CHECK(credit_balance>=0),
 FOREIGN KEY(import_id,legal_entity_id) REFERENCES gl_balance_imports(id,legal_entity_id) ON DELETE RESTRICT,
 FOREIGN KEY(account_id,legal_entity_id) REFERENCES gl_accounts(id,legal_entity_id),
 UNIQUE(import_id,account_id),
 CHECK((debit_balance=0) OR (credit_balance=0))
);

ALTER TABLE inventory_campaigns
 ADD COLUMN started_by UUID REFERENCES users(id),
 ADD COLUMN completed_by UUID REFERENCES users(id);
ALTER TABLE gl_balance_imports
 ADD CONSTRAINT gl_balance_imports_id_entity_period_unique UNIQUE(id,legal_entity_id,accounting_period_id);
CREATE TABLE reconciliation_runs (
 id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
 legal_entity_id UUID NOT NULL,
 accounting_book_id UUID NOT NULL,
 accounting_period_id UUID NOT NULL,
 gl_import_id UUID NOT NULL,
 status VARCHAR(16) NOT NULL DEFAULT 'completed' CHECK(status='completed'),
 is_finalized BOOLEAN NOT NULL DEFAULT FALSE,
 matched_count INTEGER NOT NULL DEFAULT 0,
 unmatched_count INTEGER NOT NULL DEFAULT 0,
 total_difference NUMERIC(20,4) NOT NULL DEFAULT 0,
 created_by UUID NOT NULL REFERENCES users(id),
 created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
 FOREIGN KEY(accounting_book_id,legal_entity_id) REFERENCES accounting_books(id,legal_entity_id),
 FOREIGN KEY(accounting_period_id,legal_entity_id) REFERENCES accounting_periods(id,legal_entity_id),
 FOREIGN KEY(gl_import_id,legal_entity_id,accounting_period_id) REFERENCES gl_balance_imports(id,legal_entity_id,accounting_period_id),
 UNIQUE(id,legal_entity_id)
);
CREATE TABLE reconciliation_lines (
 id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
 run_id UUID NOT NULL,
 legal_entity_id UUID NOT NULL,
 account_id UUID NOT NULL,
 currency CHAR(3) NOT NULL,
 subledger_balance NUMERIC(20,4) NOT NULL,
 gl_balance NUMERIC(20,4) NOT NULL,
 difference NUMERIC(20,4) NOT NULL,
 status VARCHAR(12) NOT NULL CHECK(status IN ('matched','unmatched')),
 source_references JSONB NOT NULL DEFAULT '[]'::jsonb,
 FOREIGN KEY(run_id,legal_entity_id) REFERENCES reconciliation_runs(id,legal_entity_id) ON DELETE RESTRICT,
 FOREIGN KEY(account_id,legal_entity_id) REFERENCES gl_accounts(id,legal_entity_id),
 UNIQUE(run_id,account_id)
);

CREATE TABLE audit_events (
 id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
 legal_entity_id UUID NOT NULL REFERENCES legal_entities(id) ON DELETE RESTRICT,
 actor_id UUID NOT NULL REFERENCES users(id),
 action VARCHAR(40) NOT NULL,
 object_type VARCHAR(80) NOT NULL,
 object_id UUID NOT NULL,
 occurred_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
 effective_date DATE,
 correlation_reference VARCHAR(200),
 before_snapshot JSONB NOT NULL DEFAULT '{}'::jsonb,
 after_snapshot JSONB NOT NULL DEFAULT '{}'::jsonb
);
CREATE INDEX audit_events_entity_time_idx ON audit_events(legal_entity_id,occurred_at DESC);
CREATE INDEX audit_events_object_idx ON audit_events(legal_entity_id,object_type,object_id,occurred_at DESC);

-- Keep audit actors and lifecycle operators scoped to the legal entity they act for.
ALTER TABLE inventory_campaigns
 ADD CONSTRAINT inventory_campaign_started_by_entity_fk
   FOREIGN KEY(started_by,legal_entity_id) REFERENCES user_legal_entities(user_id,legal_entity_id) ON DELETE RESTRICT,
 ADD CONSTRAINT inventory_campaign_completed_by_entity_fk
   FOREIGN KEY(completed_by,legal_entity_id) REFERENCES user_legal_entities(user_id,legal_entity_id) ON DELETE RESTRICT;
ALTER TABLE gl_accounts
 ADD CONSTRAINT gl_accounts_creator_entity_fk
   FOREIGN KEY(created_by,legal_entity_id) REFERENCES user_legal_entities(user_id,legal_entity_id) ON DELETE RESTRICT;
ALTER TABLE asset_gl_mappings
 ADD CONSTRAINT asset_gl_mappings_creator_entity_fk
   FOREIGN KEY(created_by,legal_entity_id) REFERENCES user_legal_entities(user_id,legal_entity_id) ON DELETE RESTRICT;
ALTER TABLE asset_lifecycle_events
 ADD CONSTRAINT lifecycle_event_creator_entity_fk
   FOREIGN KEY(created_by,legal_entity_id) REFERENCES user_legal_entities(user_id,legal_entity_id) ON DELETE RESTRICT,
 ADD CONSTRAINT lifecycle_event_poster_entity_fk
   FOREIGN KEY(posted_by,legal_entity_id) REFERENCES user_legal_entities(user_id,legal_entity_id) ON DELETE RESTRICT;
ALTER TABLE depreciation_runs
 ADD CONSTRAINT depreciation_run_creator_entity_fk
   FOREIGN KEY(created_by,legal_entity_id) REFERENCES user_legal_entities(user_id,legal_entity_id) ON DELETE RESTRICT,
 ADD CONSTRAINT depreciation_run_poster_entity_fk
   FOREIGN KEY(posted_by,legal_entity_id) REFERENCES user_legal_entities(user_id,legal_entity_id) ON DELETE RESTRICT;
ALTER TABLE journal_batches
 ADD CONSTRAINT journal_batch_creator_entity_fk
   FOREIGN KEY(created_by,legal_entity_id) REFERENCES user_legal_entities(user_id,legal_entity_id) ON DELETE RESTRICT,
 ADD CONSTRAINT journal_batch_exporter_entity_fk
   FOREIGN KEY(exported_by,legal_entity_id) REFERENCES user_legal_entities(user_id,legal_entity_id) ON DELETE RESTRICT;
ALTER TABLE gl_balance_imports
 ADD CONSTRAINT gl_balance_importer_entity_fk
   FOREIGN KEY(imported_by,legal_entity_id) REFERENCES user_legal_entities(user_id,legal_entity_id) ON DELETE RESTRICT;
ALTER TABLE reconciliation_runs
 ADD CONSTRAINT reconciliation_creator_entity_fk
   FOREIGN KEY(created_by,legal_entity_id) REFERENCES user_legal_entities(user_id,legal_entity_id) ON DELETE RESTRICT;
ALTER TABLE audit_events
 ADD CONSTRAINT audit_event_actor_entity_fk
   FOREIGN KEY(actor_id,legal_entity_id) REFERENCES user_legal_entities(user_id,legal_entity_id) ON DELETE RESTRICT;



CREATE FUNCTION capture_asset_audit_event() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE row_data JSONB;
DECLARE before_data JSONB := '{}'::jsonb;
DECLARE actor_text TEXT;
DECLARE entity UUID;
DECLARE object UUID;
DECLARE action_name VARCHAR(40);
BEGIN
 IF TG_OP='DELETE' THEN row_data:=to_jsonb(OLD); before_data:=row_data;
 ELSE row_data:=to_jsonb(NEW); END IF;
 IF TG_OP='UPDATE' THEN before_data:=to_jsonb(OLD); END IF;
 entity:=(row_data->>'legal_entity_id')::uuid;
 object:=(row_data->>'id')::uuid;
 actor_text:=COALESCE(row_data->>'exported_by',row_data->>'completed_by',row_data->>'started_by',row_data->>'posted_by',row_data->>'recorded_by',row_data->>'scanned_by',row_data->>'resolved_by',row_data->>'imported_by',row_data->>'created_by');
 IF actor_text IS NULL THEN RAISE EXCEPTION 'audited asset operation must identify its actor'; END IF;
 action_name:=lower(TG_OP);
 IF TG_OP='UPDATE' AND before_data->>'status' IS DISTINCT FROM row_data->>'status' THEN action_name:='status_changed'; END IF;
 INSERT INTO audit_events(legal_entity_id,actor_id,action,object_type,object_id,effective_date,correlation_reference,before_snapshot,after_snapshot)
 VALUES(entity,actor_text::uuid,action_name,TG_TABLE_NAME,object,COALESCE(NULLIF(row_data->>'effective_date','')::date,NULLIF(row_data->>'effective_from','')::date),
        COALESCE(row_data->>'source_reference',row_data->>'idempotency_key',row_data->>'client_event_id'),
        before_data,CASE WHEN TG_OP='DELETE' THEN '{}'::jsonb ELSE row_data END);
 IF TG_OP='DELETE' THEN RETURN OLD; END IF;
 RETURN NEW;
END;
$$;
CREATE TRIGGER audit_gl_accounts AFTER INSERT OR UPDATE ON gl_accounts FOR EACH ROW EXECUTE FUNCTION capture_asset_audit_event();
CREATE TRIGGER audit_asset_gl_mappings AFTER INSERT OR UPDATE ON asset_gl_mappings FOR EACH ROW EXECUTE FUNCTION capture_asset_audit_event();
CREATE TRIGGER audit_depreciation_runs AFTER INSERT OR UPDATE ON depreciation_runs FOR EACH ROW EXECUTE FUNCTION capture_asset_audit_event();
CREATE TRIGGER audit_lifecycle_events AFTER INSERT OR UPDATE ON asset_lifecycle_events FOR EACH ROW EXECUTE FUNCTION capture_asset_audit_event();
CREATE TRIGGER audit_custody_events AFTER INSERT ON asset_custody_events FOR EACH ROW EXECUTE FUNCTION capture_asset_audit_event();
CREATE TRIGGER audit_inventory_campaigns AFTER INSERT OR UPDATE ON inventory_campaigns FOR EACH ROW EXECUTE FUNCTION capture_asset_audit_event();
CREATE TRIGGER audit_inventory_scans AFTER INSERT ON inventory_scan_attempts FOR EACH ROW EXECUTE FUNCTION capture_asset_audit_event();
CREATE TRIGGER audit_inventory_resolutions AFTER INSERT ON inventory_discrepancy_resolutions FOR EACH ROW EXECUTE FUNCTION capture_asset_audit_event();
CREATE TRIGGER audit_journal_batches AFTER INSERT OR UPDATE ON journal_batches FOR EACH ROW EXECUTE FUNCTION capture_asset_audit_event();
CREATE TRIGGER audit_gl_imports AFTER INSERT ON gl_balance_imports FOR EACH ROW EXECUTE FUNCTION capture_asset_audit_event();
CREATE TRIGGER audit_reconciliation_runs AFTER INSERT ON reconciliation_runs FOR EACH ROW EXECUTE FUNCTION capture_asset_audit_event();

CREATE FUNCTION prevent_audit_event_mutation() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN RAISE EXCEPTION 'audit events are append-only'; END;
$$;
CREATE TRIGGER audit_events_append_only BEFORE UPDATE OR DELETE ON audit_events FOR EACH ROW EXECUTE FUNCTION prevent_audit_event_mutation();

CREATE FUNCTION protect_exported_journal_lines() RETURNS trigger LANGUAGE plpgsql AS $func$
DECLARE old_status VARCHAR(16);
DECLARE new_status VARCHAR(16);
BEGIN
 IF TG_OP='UPDATE' OR TG_OP='DELETE' THEN
  SELECT status INTO old_status FROM journal_batches WHERE id=OLD.journal_batch_id;
 END IF;
 IF TG_OP='INSERT' OR TG_OP='UPDATE' THEN
  SELECT status INTO new_status FROM journal_batches WHERE id=NEW.journal_batch_id;
 END IF;
 IF old_status='exported' OR new_status='exported' THEN
  RAISE EXCEPTION 'exported journal lines are immutable';
 END IF;
 IF TG_OP='DELETE' THEN RETURN OLD; END IF;
 RETURN NEW;
END;
$func$;
CREATE TRIGGER journal_lines_immutable_after_export BEFORE INSERT OR UPDATE OR DELETE ON journal_lines FOR EACH ROW EXECUTE FUNCTION protect_exported_journal_lines();

CREATE FUNCTION protect_journal_batch_state() RETURNS trigger LANGUAGE plpgsql AS $func$
BEGIN
 IF OLD.status='exported' THEN RAISE EXCEPTION 'exported journal batches are immutable'; END IF;
 IF NEW.status<>'exported' OR OLD.status<>'previewed'
 OR NEW.id IS DISTINCT FROM OLD.id
 OR NEW.legal_entity_id IS DISTINCT FROM OLD.legal_entity_id
 OR NEW.accounting_book_id IS DISTINCT FROM OLD.accounting_book_id
 OR NEW.accounting_period_id IS DISTINCT FROM OLD.accounting_period_id
 OR NEW.source_type IS DISTINCT FROM OLD.source_type
 OR NEW.source_id IS DISTINCT FROM OLD.source_id
 OR NEW.idempotency_key IS DISTINCT FROM OLD.idempotency_key
 OR NEW.currency IS DISTINCT FROM OLD.currency
 OR NEW.total_debit IS DISTINCT FROM OLD.total_debit
 OR NEW.total_credit IS DISTINCT FROM OLD.total_credit
 OR NEW.line_count IS DISTINCT FROM OLD.line_count
 OR NEW.snapshot IS DISTINCT FROM OLD.snapshot
 OR NEW.created_by IS DISTINCT FROM OLD.created_by
 OR NEW.created_at IS DISTINCT FROM OLD.created_at
 OR NEW.exported_by IS NULL OR NEW.exported_at IS NULL THEN
  RAISE EXCEPTION 'journal batches may only transition from previewed to exported without changing source or totals';
 END IF;
 RETURN NEW;
END;
$func$;
CREATE TRIGGER journal_batches_export_transition BEFORE UPDATE ON journal_batches FOR EACH ROW EXECUTE FUNCTION protect_journal_batch_state();

INSERT INTO permissions(name,description) VALUES
 ('gl:read','View GL accounts and journal batches'),
 ('gl:write','Manage GL mappings and journal exports'),
 ('audit:read','View immutable audit events'),
 ('reports:read','View fixed asset financial reports'),
 ('reconciliation:write','Import GL balances and run reconciliations')
ON CONFLICT(name) DO NOTHING;
INSERT INTO role_permissions(role_id,permission_id)
SELECT r.id,p.id FROM roles r CROSS JOIN permissions p
WHERE r.name IN ('administrator','asset_accountant') AND p.name IN ('gl:read','gl:write','audit:read','reports:read','reconciliation:write')
ON CONFLICT DO NOTHING;
INSERT INTO role_permissions(role_id,permission_id)
SELECT r.id,p.id FROM roles r CROSS JOIN permissions p
WHERE r.name='auditor' AND p.name IN ('gl:read','audit:read','reports:read')
ON CONFLICT DO NOTHING;

CREATE FUNCTION prevent_journal_batch_delete() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN RAISE EXCEPTION 'journal batches cannot be deleted'; END;
$$;
CREATE TRIGGER journal_batches_no_delete BEFORE DELETE ON journal_batches FOR EACH ROW EXECUTE FUNCTION prevent_journal_batch_delete();

CREATE FUNCTION protect_gl_balance_import_state() RETURNS trigger LANGUAGE plpgsql AS $func$
BEGIN
 IF TG_OP='DELETE' THEN RAISE EXCEPTION 'imported GL balance evidence is immutable'; END IF;
 IF OLD.is_finalized OR NEW.is_finalized IS DISTINCT FROM TRUE
 OR NEW.id IS DISTINCT FROM OLD.id
 OR NEW.legal_entity_id IS DISTINCT FROM OLD.legal_entity_id
 OR NEW.accounting_period_id IS DISTINCT FROM OLD.accounting_period_id
 OR NEW.source_reference IS DISTINCT FROM OLD.source_reference
 OR NEW.idempotency_key IS DISTINCT FROM OLD.idempotency_key
 OR NEW.imported_by IS DISTINCT FROM OLD.imported_by
 OR NEW.imported_at IS DISTINCT FROM OLD.imported_at THEN
  RAISE EXCEPTION 'GL imports may only be finalized once without changing source data';
 END IF;
 RETURN NEW;
END;
$func$;
CREATE FUNCTION protect_gl_balance_import_lines() RETURNS trigger LANGUAGE plpgsql AS $func$
DECLARE finalized BOOLEAN;
BEGIN
 IF TG_OP<>'INSERT' THEN RAISE EXCEPTION 'imported GL balance lines are immutable'; END IF;
 SELECT is_finalized INTO finalized FROM gl_balance_imports WHERE id=NEW.import_id FOR UPDATE;
 IF finalized IS DISTINCT FROM FALSE THEN RAISE EXCEPTION 'cannot add lines to a finalized GL import'; END IF;
 RETURN NEW;
END;
$func$;
CREATE TRIGGER gl_balance_import_lines_append_only BEFORE INSERT OR UPDATE OR DELETE ON gl_balance_import_lines FOR EACH ROW EXECUTE FUNCTION protect_gl_balance_import_lines();
CREATE TRIGGER gl_balance_imports_append_only BEFORE UPDATE OR DELETE ON gl_balance_imports FOR EACH ROW EXECUTE FUNCTION protect_gl_balance_import_state();

CREATE FUNCTION protect_reconciliation_run_state() RETURNS trigger LANGUAGE plpgsql AS $func$
BEGIN
 IF TG_OP='DELETE' THEN RAISE EXCEPTION 'reconciliation results are immutable'; END IF;
 IF OLD.is_finalized OR NEW.is_finalized IS DISTINCT FROM TRUE
 OR NEW.id IS DISTINCT FROM OLD.id
 OR NEW.legal_entity_id IS DISTINCT FROM OLD.legal_entity_id
 OR NEW.accounting_book_id IS DISTINCT FROM OLD.accounting_book_id
 OR NEW.accounting_period_id IS DISTINCT FROM OLD.accounting_period_id
 OR NEW.gl_import_id IS DISTINCT FROM OLD.gl_import_id
 OR NEW.status IS DISTINCT FROM OLD.status
 OR NEW.matched_count IS DISTINCT FROM OLD.matched_count
 OR NEW.unmatched_count IS DISTINCT FROM OLD.unmatched_count
 OR NEW.total_difference IS DISTINCT FROM OLD.total_difference
 OR NEW.created_by IS DISTINCT FROM OLD.created_by
 OR NEW.created_at IS DISTINCT FROM OLD.created_at THEN
  RAISE EXCEPTION 'reconciliation runs may only be finalized once without changing results';
 END IF;
 RETURN NEW;
END;
$func$;
CREATE FUNCTION protect_reconciliation_lines() RETURNS trigger LANGUAGE plpgsql AS $func$
DECLARE finalized BOOLEAN;
BEGIN
 IF TG_OP<>'INSERT' THEN RAISE EXCEPTION 'reconciliation lines are immutable'; END IF;
 SELECT is_finalized INTO finalized FROM reconciliation_runs WHERE id=NEW.run_id FOR UPDATE;
 IF finalized IS DISTINCT FROM FALSE THEN RAISE EXCEPTION 'cannot add lines to a finalized reconciliation'; END IF;
 RETURN NEW;
END;
$func$;
CREATE TRIGGER reconciliation_lines_append_only BEFORE INSERT OR UPDATE OR DELETE ON reconciliation_lines FOR EACH ROW EXECUTE FUNCTION protect_reconciliation_lines();
CREATE TRIGGER reconciliation_runs_append_only BEFORE UPDATE OR DELETE ON reconciliation_runs FOR EACH ROW EXECUTE FUNCTION protect_reconciliation_run_state();

CREATE FUNCTION prevent_asset_gl_mapping_mutation() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN RAISE EXCEPTION 'GL account mappings are versioned and append-only'; END;
$$;
CREATE TRIGGER asset_gl_mappings_append_only BEFORE UPDATE OR DELETE ON asset_gl_mappings FOR EACH ROW EXECUTE FUNCTION prevent_asset_gl_mapping_mutation();
