CREATE TABLE import_runs (
    batch INTEGER PRIMARY KEY AUTOINCREMENT,
    source TEXT NOT NULL,
    format TEXT NOT NULL,
    digest TEXT NOT NULL,
    started TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    total INTEGER NOT NULL
) STRICT;

CREATE TABLE import_lines (
    batch INTEGER NOT NULL REFERENCES import_runs(batch),
    position INTEGER NOT NULL,
    work_id INTEGER REFERENCES works(id) ON DELETE SET NULL,
    origin TEXT NOT NULL,
    fingerprint TEXT NOT NULL,
    original TEXT,
    decision TEXT NOT NULL,
    attached INTEGER NOT NULL DEFAULT 0,
    missing INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY(batch,position)
) STRICT;

CREATE INDEX import_lookup ON import_lines(origin,batch DESC,position DESC);
CREATE INDEX import_work ON import_lines(work_id);

CREATE TRIGGER clear_import_original AFTER UPDATE OF work_id ON import_lines
WHEN new.work_id IS NULL BEGIN
    UPDATE import_lines SET original=NULL WHERE batch=new.batch AND position=new.position;
END;

CREATE INDEX metadata_name ON work_metadata(name,work_id);
