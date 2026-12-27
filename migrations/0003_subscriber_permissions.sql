-- Existing campaign permissions do not grant access to subscriber records.
ALTER TABLE output_permissions ADD COLUMN can_manage_subscribers INTEGER NOT NULL DEFAULT 0
    CHECK (can_manage_subscribers IN (0, 1));
