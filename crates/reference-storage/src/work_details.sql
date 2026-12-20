CREATE TABLE work_details (
    work_id INTEGER PRIMARY KEY REFERENCES works(id) ON DELETE CASCADE,
    pmid TEXT,
    abstract_text TEXT
) STRICT;
