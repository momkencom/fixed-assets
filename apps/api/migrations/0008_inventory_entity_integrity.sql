-- Enforce legal-entity membership for all custody and inventory user references.
-- Historical actor membership is retained as a referential dependency: revoke access by
-- deactivating a user rather than deleting a membership that is referenced by audit history.
ALTER TABLE asset_custody_events
  ADD CONSTRAINT asset_custody_custodian_entity_fk
    FOREIGN KEY(custodian_user_id, legal_entity_id)
    REFERENCES user_legal_entities(user_id, legal_entity_id) ON DELETE RESTRICT,
  ADD CONSTRAINT asset_custody_recorder_entity_fk
    FOREIGN KEY(recorded_by, legal_entity_id)
    REFERENCES user_legal_entities(user_id, legal_entity_id) ON DELETE RESTRICT;

ALTER TABLE asset_identifiers
  ADD CONSTRAINT asset_identifiers_creator_entity_fk
    FOREIGN KEY(created_by, legal_entity_id)
    REFERENCES user_legal_entities(user_id, legal_entity_id) ON DELETE RESTRICT;

ALTER TABLE inventory_campaigns
  ADD CONSTRAINT inventory_campaign_creator_entity_fk
    FOREIGN KEY(created_by, legal_entity_id)
    REFERENCES user_legal_entities(user_id, legal_entity_id) ON DELETE RESTRICT;

ALTER TABLE inventory_campaign_expected_assets
  ADD CONSTRAINT inventory_expected_custodian_entity_fk
    FOREIGN KEY(expected_custodian_user_id, legal_entity_id)
    REFERENCES user_legal_entities(user_id, legal_entity_id) ON DELETE RESTRICT;

ALTER TABLE inventory_scan_attempts
  ADD CONSTRAINT inventory_scan_actor_entity_fk
    FOREIGN KEY(scanned_by, legal_entity_id)
    REFERENCES user_legal_entities(user_id, legal_entity_id) ON DELETE RESTRICT,
  ADD CONSTRAINT inventory_scan_custodian_entity_fk
    FOREIGN KEY(observed_custodian_user_id, legal_entity_id)
    REFERENCES user_legal_entities(user_id, legal_entity_id) ON DELETE RESTRICT,
  ADD CONSTRAINT inventory_scan_location_branch_fk
    FOREIGN KEY(observed_location_id, observed_branch_id)
    REFERENCES locations(id, branch_id) ON DELETE RESTRICT,
  ADD CONSTRAINT inventory_scan_location_requires_branch
    CHECK(observed_location_id IS NULL OR observed_branch_id IS NOT NULL);

-- Resolution records carry the discrepancy entity so the resolver can be constrained
-- to that entity while preserving the original discrepancy identity.
ALTER TABLE inventory_discrepancies
  ADD CONSTRAINT inventory_discrepancies_id_entity_unique UNIQUE(id, legal_entity_id);

ALTER TABLE inventory_discrepancy_resolutions
  ADD COLUMN legal_entity_id UUID;

UPDATE inventory_discrepancy_resolutions r
SET legal_entity_id = d.legal_entity_id
FROM inventory_discrepancies d
WHERE d.id = r.discrepancy_id;

ALTER TABLE inventory_discrepancy_resolutions
  ALTER COLUMN legal_entity_id SET NOT NULL,
  ADD CONSTRAINT inventory_resolution_discrepancy_entity_fk
    FOREIGN KEY(discrepancy_id, legal_entity_id)
    REFERENCES inventory_discrepancies(id, legal_entity_id) ON DELETE RESTRICT,
  ADD CONSTRAINT inventory_resolution_actor_entity_fk
    FOREIGN KEY(resolved_by, legal_entity_id)
    REFERENCES user_legal_entities(user_id, legal_entity_id) ON DELETE RESTRICT;
