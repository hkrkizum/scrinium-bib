-- A clear removes the cell and its sources. Its revision must survive, even
-- for an editor that originally saw no value. Zero means never written.
CREATE TABLE research_observation_revisions (
    project_id BLOB NOT NULL,
    token BLOB NOT NULL REFERENCES citation_ids(token),
    field_id INTEGER NOT NULL,
    revision INTEGER NOT NULL CHECK (revision > 0),
    PRIMARY KEY(project_id, token, field_id),
    FOREIGN KEY(project_id, field_id) REFERENCES research_fields(project_id, id)
) STRICT, WITHOUT ROWID;

INSERT INTO research_observation_revisions
    SELECT project_id,token,field_id,1 FROM research_cells;

CREATE TRIGGER research_cell_created AFTER INSERT ON research_cells BEGIN
    INSERT INTO research_observation_revisions VALUES (new.project_id,new.token,new.field_id,1)
        ON CONFLICT(project_id,token,field_id) DO UPDATE SET revision=revision+1;
END;

CREATE TRIGGER research_cell_revised AFTER UPDATE OF state,raw ON research_cells
WHEN old.state IS NOT new.state OR old.raw IS NOT new.raw BEGIN
    UPDATE research_observation_revisions SET revision=revision+1
        WHERE project_id=new.project_id AND token=new.token AND field_id=new.field_id;
END;

CREATE TRIGGER research_cell_cleared AFTER DELETE ON research_cells BEGIN
    UPDATE research_observation_revisions SET revision=revision+1
        WHERE project_id=old.project_id AND token=old.token AND field_id=old.field_id;
END;

-- Identical sources are deduplicated before insertion. An unchanged value
-- with a new source must still invalidate any outstanding edits.
CREATE TRIGGER research_source_added AFTER INSERT ON research_evidence BEGIN
    UPDATE research_observation_revisions SET revision=revision+1
        WHERE project_id=new.project_id AND token=new.token AND field_id=new.field_id;
END;
