ALTER TABLE works ADD COLUMN citation_label TEXT;
CREATE INDEX work_citation_labels ON works(citation_label) WHERE citation_label IS NOT NULL;

-- A permanent reservation survives trash and hard deletion. No bibliography
-- or user label is retained here. A missing ID is never silently regenerated.
CREATE TABLE citation_ids (
    work_id INTEGER PRIMARY KEY,
    token BLOB NOT NULL UNIQUE DEFAULT (randomblob(16)) CHECK (length(token) = 16)
) STRICT;

INSERT INTO citation_ids(work_id) SELECT id FROM works;

CREATE TRIGGER issue_citation_id AFTER INSERT ON works BEGIN
    INSERT INTO citation_ids(work_id) VALUES (new.id);
END;
CREATE TRIGGER protect_citation_id_update BEFORE UPDATE ON citation_ids BEGIN
    SELECT RAISE(ABORT, 'Immutable citation identity');
END;
CREATE TRIGGER protect_citation_id_delete BEFORE DELETE ON citation_ids BEGIN
    SELECT RAISE(ABORT, 'Retired citation identities are reserved');
END;
CREATE TRIGGER protect_citation_id_replace BEFORE INSERT ON citation_ids
WHEN EXISTS(SELECT 1 FROM citation_ids WHERE work_id = new.work_id OR token = new.token)
  OR NOT EXISTS(SELECT 1 FROM works WHERE id = new.work_id) BEGIN
    SELECT RAISE(ABORT, 'Citation identity conflict');
END;
CREATE TRIGGER protect_work_id BEFORE UPDATE OF id ON works WHEN new.id != old.id BEGIN
    SELECT RAISE(ABORT, 'Immutable work identity');
END;
