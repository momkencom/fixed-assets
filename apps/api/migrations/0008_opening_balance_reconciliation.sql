-- Approved opening-balance-aware reconciliation model (ADR-0001 / ADR-0002).
-- Existing historical GL imports remain readable; new imports must declare their book,
-- closing date and currency through the updated API contract.

ALTER TABLE gl_balance_imports
  ADD COLUMN balance_basis VARCHAR(32) NOT NULL DEFAULT 'period_end_closing_trial_balance'
    CHECK (balance_basis = 'period_end_closing_trial_balance'),
  ADD COLUMN accounting_book_id UUID,
  ADD COLUMN closing_date DATE,
  ADD COLUMN currency CHAR(3),
  ADD COLUMN source_payload_sha256 CHAR(64);

ALTER TABLE gl_balance_imports
  ADD CONSTRAINT gl_balance_imports_book_entity_fk
    FOREIGN KEY (accounting_book_id, legal_entity_id)
    REFERENCES accounting_books(id, legal_entity_id) ON DELETE RESTRICT;

CREATE INDEX gl_balance_imports_book_period_idx
  ON gl_balance_imports(accounting_book_id, accounting_period_id, closing_date);

CREATE TABLE opening_balance_imports (
  id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
  legal_entity_id UUID NOT NULL,
  accounting_book_id UUID NOT NULL,
  effective_date DATE NOT NULL,
  currency CHAR(3) NOT NULL CHECK (currency ~ '^[A-Z]{3}$'),
  evidence_tier VARCHAR(40) NOT NULL CHECK (evidence_tier IN (
    'signed_audited_trial_balance',
    'approved_opening_schedule',
    'fixed_asset_register',
    'other_supporting_evidence'
  )),
  source_reference VARCHAR(160) NOT NULL CHECK (length(trim(source_reference)) > 0),
  source_payload_sha256 CHAR(64) NOT NULL CHECK (source_payload_sha256 ~ '^[0-9a-f]{64}$'),
  evidence_reference VARCHAR(500) NOT NULL CHECK (length(trim(evidence_reference)) > 0),
  idempotency_key VARCHAR(120) NOT NULL CHECK (length(trim(idempotency_key)) > 0),
  status VARCHAR(16) NOT NULL DEFAULT 'pending'
    CHECK (status IN ('pending', 'approved', 'rejected', 'superseded')),
  created_by UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
  approved_by UUID REFERENCES users(id) ON DELETE RESTRICT,
  approved_at TIMESTAMPTZ,
  approval_note VARCHAR(500),
  UNIQUE (legal_entity_id, idempotency_key),
  UNIQUE (id, legal_entity_id, accounting_book_id, effective_date, currency),
  FOREIGN KEY (accounting_book_id, legal_entity_id)
    REFERENCES accounting_books(id, legal_entity_id) ON DELETE RESTRICT,
  CHECK (
    (status = 'approved' AND approved_by IS NOT NULL AND approved_at IS NOT NULL)
    OR (status <> 'approved' AND approved_by IS NULL AND approved_at IS NULL)
  )
);

CREATE TABLE opening_balance_accounts (
  id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
  import_id UUID NOT NULL,
  legal_entity_id UUID NOT NULL,
  accounting_book_id UUID NOT NULL,
  effective_date DATE NOT NULL,
  account_id UUID NOT NULL,
  currency CHAR(3) NOT NULL,
  debit_balance NUMERIC(20,4) NOT NULL DEFAULT 0 CHECK (debit_balance >= 0),
  credit_balance NUMERIC(20,4) NOT NULL DEFAULT 0 CHECK (credit_balance >= 0),
  created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
  FOREIGN KEY (import_id, legal_entity_id, accounting_book_id, effective_date, currency)
    REFERENCES opening_balance_imports(id, legal_entity_id, accounting_book_id, effective_date, currency)
    ON DELETE RESTRICT,
  FOREIGN KEY (account_id, legal_entity_id)
    REFERENCES gl_accounts(id, legal_entity_id) ON DELETE RESTRICT,
  FOREIGN KEY (import_id, account_id)
    REFERENCES opening_balance_accounts(import_id, account_id) ON DELETE RESTRICT,
  UNIQUE (import_id, account_id),
  UNIQUE (legal_entity_id, accounting_book_id, account_id, effective_date, currency),
  CHECK (debit_balance = 0 OR credit_balance = 0)
);

CREATE TABLE asset_opening_accumulated_depreciation (
  id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
  import_id UUID NOT NULL,
  legal_entity_id UUID NOT NULL,
  accounting_book_id UUID NOT NULL,
  effective_date DATE NOT NULL,
  asset_id UUID NOT NULL,
  account_id UUID NOT NULL,
  currency CHAR(3) NOT NULL,
  accumulated_depreciation NUMERIC(20,4) NOT NULL CHECK (accumulated_depreciation >= 0),
  source_reference VARCHAR(160) NOT NULL CHECK (length(trim(source_reference)) > 0),
  evidence_reference VARCHAR(500) NOT NULL CHECK (length(trim(evidence_reference)) > 0),
  source_payload_sha256 CHAR(64) NOT NULL CHECK (source_payload_sha256 ~ '^[0-9a-f]{64}$'),
  created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
  FOREIGN KEY (import_id, legal_entity_id, accounting_book_id, effective_date, currency)
    REFERENCES opening_balance_imports(id, legal_entity_id, accounting_book_id, effective_date, currency)
    ON DELETE RESTRICT,
  FOREIGN KEY (asset_id, legal_entity_id)
    REFERENCES assets(id, legal_entity_id) ON DELETE RESTRICT,
  FOREIGN KEY (account_id, legal_entity_id)
    REFERENCES gl_accounts(id, legal_entity_id) ON DELETE RESTRICT,
  UNIQUE (import_id, asset_id, accounting_book_id)
);

CREATE INDEX opening_balance_accounts_scope_idx
  ON opening_balance_accounts(legal_entity_id, accounting_book_id, effective_date, account_id);
CREATE INDEX asset_opening_accum_scope_idx
  ON asset_opening_accumulated_depreciation(legal_entity_id, accounting_book_id, effective_date, asset_id);

-- Pending packages may be corrected by replacing the package through a superseding
-- import. Once approved, both the header and its evidence lines are immutable.
CREATE FUNCTION prevent_approved_opening_balance_mutation() RETURNS trigger
LANGUAGE plpgsql AS $line_guard$
DECLARE package_status VARCHAR(16);
BEGIN
  -- On UPDATE, protect both the source and destination package. Checking only
  -- NEW.import_id would allow evidence to be moved out of an approved package.
  IF TG_OP IN ('UPDATE', 'DELETE') THEN
    SELECT status INTO package_status
      FROM opening_balance_imports WHERE id = OLD.import_id;
    IF package_status = 'approved' THEN
      RAISE EXCEPTION 'approved opening balance evidence is immutable';
    END IF;
  END IF;
  IF TG_OP IN ('INSERT', 'UPDATE') THEN
    SELECT status INTO package_status
      FROM opening_balance_imports WHERE id = NEW.import_id;
    IF package_status = 'approved' THEN
      RAISE EXCEPTION 'approved opening balance evidence is immutable';
    END IF;
  END IF;
  IF TG_OP = 'DELETE' THEN RETURN OLD; END IF;
  RETURN NEW;
END;
$line_guard$;

CREATE FUNCTION prevent_approved_opening_balance_header_mutation() RETURNS trigger
LANGUAGE plpgsql AS $header_guard$
BEGIN
  IF OLD.status = 'approved' THEN
    RAISE EXCEPTION 'approved opening balance package is immutable';
  END IF;
  IF TG_OP = 'DELETE' THEN
    RETURN OLD;
  END IF;
  IF OLD.status <> NEW.status AND NEW.status = 'approved'
     AND (NEW.approved_by IS NULL OR NEW.approved_at IS NULL) THEN
    RAISE EXCEPTION 'approval actor and timestamp are required';
  END IF;
  RETURN NEW;
END;
$header_guard$;

CREATE TRIGGER opening_balance_header_immutable
  BEFORE UPDATE OR DELETE ON opening_balance_imports
  FOR EACH ROW EXECUTE FUNCTION prevent_approved_opening_balance_header_mutation();
CREATE TRIGGER opening_balance_accounts_immutable
  BEFORE INSERT OR UPDATE OR DELETE ON opening_balance_accounts
  FOR EACH ROW EXECUTE FUNCTION prevent_approved_opening_balance_mutation();
CREATE TRIGGER asset_opening_accum_immutable
  BEFORE INSERT OR UPDATE OR DELETE ON asset_opening_accumulated_depreciation
  FOR EACH ROW EXECUTE FUNCTION prevent_approved_opening_balance_mutation();

-- Approval evidence is part of the append-only audit trail. The approver, not
-- the original creator, is the actor on an approval transition.
CREATE FUNCTION capture_opening_balance_audit_event() RETURNS trigger
LANGUAGE plpgsql AS $opening_audit$
DECLARE actor UUID;
DECLARE before_data JSONB := '{}'::jsonb;
DECLARE action_name VARCHAR(40) := 'created';
BEGIN
  actor := NEW.created_by;
  IF TG_OP = 'UPDATE' THEN
    before_data := to_jsonb(OLD);
    actor := COALESCE(NEW.approved_by, NEW.created_by);
    IF OLD.status IS DISTINCT FROM NEW.status THEN
      action_name := 'status_changed';
    END IF;
  END IF;
  INSERT INTO audit_events(
    legal_entity_id, actor_id, action, object_type, object_id,
    effective_date, correlation_reference, before_snapshot, after_snapshot
  ) VALUES (
    NEW.legal_entity_id, actor, action_name, 'opening_balance_imports', NEW.id,
    NEW.effective_date, NEW.source_reference, before_data, to_jsonb(NEW)
  );
  RETURN NEW;
END;
$opening_audit$;

CREATE TRIGGER audit_opening_balance_imports
  AFTER INSERT OR UPDATE ON opening_balance_imports
  FOR EACH ROW EXECUTE FUNCTION capture_opening_balance_audit_event();


-- Dedicated approval permission; administrators and Financial Controllers receive it
-- by default. Delegated approver roles can be granted this permission through RBAC.
INSERT INTO permissions(name)
VALUES ('gl:opening_balance:approve')
ON CONFLICT (name) DO NOTHING;

INSERT INTO roles(name, description)
VALUES ('financial_controller', 'Approve fixed-asset opening balance evidence')
ON CONFLICT (name) DO NOTHING;

INSERT INTO role_permissions(role_id, permission_id)
SELECT r.id, p.id
FROM roles r
JOIN permissions p ON p.name = 'gl:opening_balance:approve'
WHERE r.name IN ('administrator', 'financial_controller')
ON CONFLICT DO NOTHING;


-- Idempotent, immutable result container for the opening-aware reconciliation path.
CREATE TABLE opening_aware_reconciliation_runs (
  id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
  legal_entity_id UUID NOT NULL,
  accounting_book_id UUID NOT NULL,
  accounting_period_id UUID NOT NULL,
  gl_import_id UUID NOT NULL,
  baseline_effective_date DATE NOT NULL,
  matched_count INTEGER NOT NULL,
  unmatched_count INTEGER NOT NULL,
  excluded_count INTEGER NOT NULL,
  total_difference NUMERIC(20,4) NOT NULL,
  result JSONB NOT NULL,
  created_by UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
  FOREIGN KEY (accounting_book_id, legal_entity_id)
    REFERENCES accounting_books(id, legal_entity_id) ON DELETE RESTRICT,
  FOREIGN KEY (accounting_period_id, legal_entity_id)
    REFERENCES accounting_periods(id, legal_entity_id) ON DELETE RESTRICT,
  FOREIGN KEY (gl_import_id, legal_entity_id, accounting_period_id)
    REFERENCES gl_balance_imports(id, legal_entity_id, accounting_period_id) ON DELETE RESTRICT,
  UNIQUE (accounting_book_id, accounting_period_id, gl_import_id)
);

ALTER TABLE opening_aware_reconciliation_runs
  ADD CONSTRAINT opening_aware_reconciliation_creator_entity_fk
    FOREIGN KEY(created_by, legal_entity_id)
    REFERENCES user_legal_entities(user_id, legal_entity_id) ON DELETE RESTRICT;

CREATE FUNCTION audit_opening_aware_reconciliation_run() RETURNS trigger
LANGUAGE plpgsql AS $audit$
BEGIN
  INSERT INTO audit_events(
    legal_entity_id, actor_id, action, object_type, object_id,
    effective_date, correlation_reference, before_snapshot, after_snapshot
  ) VALUES (
    NEW.legal_entity_id, NEW.created_by, 'created',
    'opening_aware_reconciliation_runs', NEW.id,
    NEW.baseline_effective_date, NEW.gl_import_id::text,
    '{}'::jsonb, to_jsonb(NEW)
  );
  RETURN NEW;
END;
$audit$;

CREATE TRIGGER audit_opening_aware_reconciliation_runs
  AFTER INSERT ON opening_aware_reconciliation_runs
  FOR EACH ROW EXECUTE FUNCTION audit_opening_aware_reconciliation_run();

CREATE FUNCTION prevent_opening_aware_reconciliation_mutation() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
  RAISE EXCEPTION 'opening-aware reconciliation results are immutable';
END;
$$;
CREATE TRIGGER opening_aware_reconciliation_immutable
  BEFORE UPDATE OR DELETE ON opening_aware_reconciliation_runs
  FOR EACH ROW EXECUTE FUNCTION prevent_opening_aware_reconciliation_mutation();


-- Preserve competing evidence values inside a pending package and require an
-- authorized, auditable resolution before that package can be approved.
ALTER TABLE opening_balance_imports
  ADD CONSTRAINT opening_balance_imports_id_entity_book_unique
  UNIQUE (id, legal_entity_id, accounting_book_id);

CREATE TABLE opening_balance_evidence_conflicts (
  id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
  import_id UUID NOT NULL,
  legal_entity_id UUID NOT NULL,
  accounting_book_id UUID NOT NULL,
  account_id UUID NOT NULL,
  candidate_evidence_tier VARCHAR(40) NOT NULL CHECK (candidate_evidence_tier IN (
    'signed_audited_trial_balance',
    'approved_opening_schedule',
    'fixed_asset_register',
    'other_supporting_evidence'
  )),
  candidate_source_reference VARCHAR(160) NOT NULL CHECK (length(trim(candidate_source_reference)) > 0),
  candidate_evidence_reference VARCHAR(500) NOT NULL CHECK (length(trim(candidate_evidence_reference)) > 0),
  candidate_payload_sha256 CHAR(64) NOT NULL CHECK (candidate_payload_sha256 ~ '^[0-9a-f]{64}$'),
  candidate_debit_balance NUMERIC(20,4) NOT NULL DEFAULT 0 CHECK (candidate_debit_balance >= 0),
  candidate_credit_balance NUMERIC(20,4) NOT NULL DEFAULT 0 CHECK (candidate_credit_balance >= 0),
  status VARCHAR(16) NOT NULL DEFAULT 'open' CHECK (status IN ('open','resolved')),
  resolution VARCHAR(32) CHECK (resolution IN ('keep_package_evidence','use_candidate_evidence')),
  resolution_note VARCHAR(500),
  created_by UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
  resolved_by UUID REFERENCES users(id) ON DELETE RESTRICT,
  resolved_at TIMESTAMPTZ,
  FOREIGN KEY (import_id, legal_entity_id, accounting_book_id)
    REFERENCES opening_balance_imports(id, legal_entity_id, accounting_book_id) ON DELETE RESTRICT,
  FOREIGN KEY (account_id, legal_entity_id)
    REFERENCES gl_accounts(id, legal_entity_id) ON DELETE RESTRICT,
  UNIQUE (import_id, account_id),
  CHECK (candidate_debit_balance = 0 OR candidate_credit_balance = 0),
  CHECK (
    (status = 'open' AND resolution IS NULL AND resolved_by IS NULL AND resolved_at IS NULL)
    OR (status = 'resolved' AND resolution IS NOT NULL AND resolved_by IS NOT NULL
        AND resolved_at IS NOT NULL AND length(trim(COALESCE(resolution_note,''))) > 0)
  )
);

CREATE FUNCTION prevent_opening_balance_conflict_rewrite() RETURNS trigger
LANGUAGE plpgsql AS $conflict_guard$
BEGIN
  IF TG_OP = 'DELETE' OR OLD.status = 'resolved' THEN
    RAISE EXCEPTION 'opening balance evidence conflicts are append-only after resolution';
  END IF;
  IF NEW.status <> 'resolved'
     OR NEW.resolution IS NULL
     OR NEW.resolved_by IS NULL
     OR NEW.resolved_at IS NULL
     OR length(trim(COALESCE(NEW.resolution_note,''))) = 0
     OR NEW.import_id IS DISTINCT FROM OLD.import_id
     OR NEW.legal_entity_id IS DISTINCT FROM OLD.legal_entity_id
     OR NEW.accounting_book_id IS DISTINCT FROM OLD.accounting_book_id
     OR NEW.account_id IS DISTINCT FROM OLD.account_id
     OR NEW.candidate_evidence_tier IS DISTINCT FROM OLD.candidate_evidence_tier
     OR NEW.candidate_source_reference IS DISTINCT FROM OLD.candidate_source_reference
     OR NEW.candidate_evidence_reference IS DISTINCT FROM OLD.candidate_evidence_reference
     OR NEW.candidate_payload_sha256 IS DISTINCT FROM OLD.candidate_payload_sha256
     OR NEW.candidate_debit_balance IS DISTINCT FROM OLD.candidate_debit_balance
     OR NEW.candidate_credit_balance IS DISTINCT FROM OLD.candidate_credit_balance
     OR NEW.created_by IS DISTINCT FROM OLD.created_by
     OR NEW.created_at IS DISTINCT FROM OLD.created_at THEN
    RAISE EXCEPTION 'conflict records may only transition once from open to resolved';
  END IF;
  RETURN NEW;
END;
$conflict_guard$;

CREATE FUNCTION capture_opening_balance_conflict_audit_event() RETURNS trigger
LANGUAGE plpgsql AS $conflict_audit$
DECLARE actor UUID;
DECLARE before_data JSONB := '{}'::jsonb;
DECLARE action_name VARCHAR(40) := 'evidence_conflict_recorded';
BEGIN
  actor := NEW.created_by;
  IF TG_OP = 'UPDATE' THEN
    before_data := to_jsonb(OLD);
    actor := NEW.resolved_by;
    action_name := 'evidence_conflict_resolved';
  END IF;
  INSERT INTO audit_events(
    legal_entity_id, actor_id, action, object_type, object_id,
    correlation_reference, before_snapshot, after_snapshot
  ) VALUES (
    NEW.legal_entity_id, actor, action_name, 'opening_balance_evidence_conflicts', NEW.id,
    NEW.candidate_source_reference, before_data, to_jsonb(NEW)
  );
  RETURN NEW;
END;
$conflict_audit$;

CREATE TRIGGER opening_balance_conflicts_append_only
  BEFORE UPDATE OR DELETE ON opening_balance_evidence_conflicts
  FOR EACH ROW EXECUTE FUNCTION prevent_opening_balance_conflict_rewrite();
CREATE TRIGGER audit_opening_balance_conflicts
  AFTER INSERT OR UPDATE ON opening_balance_evidence_conflicts
  FOR EACH ROW EXECUTE FUNCTION capture_opening_balance_conflict_audit_event();
