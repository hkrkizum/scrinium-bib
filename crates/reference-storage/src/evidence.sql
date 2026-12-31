-- An attachment can be removed, replaced or restored without its bytes.
-- Provenance belongs to the observation, never to a rebuildable index.
CREATE TABLE research_evidence (
    id INTEGER PRIMARY KEY,
    project_id BLOB NOT NULL,
    token BLOB NOT NULL,
    field_id INTEGER NOT NULL,
    attachment_id INTEGER NOT NULL,
    name TEXT NOT NULL,
    digest TEXT NOT NULL CHECK(length(digest)=64),
    revision INTEGER NOT NULL,
    page INTEGER NOT NULL CHECK(page>0),
    printed TEXT,
    start INTEGER,
    stop INTEGER,
    quote TEXT NOT NULL,
    bounds TEXT,
    CHECK ((start IS NULL AND stop IS NULL) OR
           (start IS NOT NULL AND stop IS NOT NULL AND start>=0 AND stop>start)),
    FOREIGN KEY(project_id,token,field_id)
        REFERENCES research_cells(project_id,token,field_id) ON DELETE CASCADE
) STRICT;
CREATE INDEX research_sources ON research_evidence(project_id,token,field_id);

-- A corrected observation needs its own confirmed sources. A repeated save
-- of the same value may add another source without discarding earlier ones.
CREATE TRIGGER research_changed AFTER UPDATE OF state,raw ON research_cells
WHEN old.state IS NOT new.state OR old.raw IS NOT new.raw BEGIN
    DELETE FROM research_evidence
      WHERE project_id=old.project_id AND token=old.token AND field_id=old.field_id;
END;
