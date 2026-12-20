CREATE TABLE works (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    citation_key TEXT NOT NULL UNIQUE,
    kind TEXT NOT NULL,
    title TEXT NOT NULL,
    year INTEGER,
    container_title TEXT,
    doi TEXT
) STRICT;

CREATE TABLE authors (
    work_id INTEGER NOT NULL REFERENCES works(id),
    position INTEGER NOT NULL,
    family TEXT,
    given_name TEXT,
    organization TEXT,
    PRIMARY KEY (work_id, position),
    CHECK ((family IS NOT NULL AND given_name IS NOT NULL AND organization IS NULL)
        OR (family IS NULL AND given_name IS NULL AND organization IS NOT NULL))
) STRICT;
