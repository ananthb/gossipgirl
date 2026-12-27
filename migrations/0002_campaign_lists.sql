-- Keep the original destination for older clients and queued deliveries.
CREATE TABLE issue_outputs (
    issue_id TEXT NOT NULL REFERENCES issues(id) ON DELETE CASCADE,
    output_id TEXT NOT NULL REFERENCES outputs(id) ON DELETE CASCADE,
    PRIMARY KEY (issue_id, output_id)
);

CREATE TABLE digest_outputs (
    digest_id TEXT NOT NULL REFERENCES digests(id) ON DELETE CASCADE,
    output_id TEXT NOT NULL REFERENCES outputs(id) ON DELETE CASCADE,
    PRIMARY KEY (digest_id, output_id)
);

INSERT INTO issue_outputs SELECT id, output_id FROM issues;
INSERT INTO digest_outputs SELECT id, output_id FROM digests;

ALTER TABLE deliveries ADD COLUMN output_id TEXT;
ALTER TABLE deliveries ADD COLUMN lease_until INTEGER;
UPDATE deliveries SET output_id = (SELECT output_id FROM issues WHERE id = deliveries.issue_id);

-- Older Worker versions may still write during the deployment.
CREATE TRIGGER issue_primary_list AFTER INSERT ON issues BEGIN
    INSERT INTO issue_outputs VALUES (NEW.id, NEW.output_id);
END;
CREATE TRIGGER digest_primary_list AFTER INSERT ON digests BEGIN
    INSERT INTO digest_outputs VALUES (NEW.id, NEW.output_id);
END;
