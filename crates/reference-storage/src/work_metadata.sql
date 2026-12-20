CREATE TABLE work_metadata (
    work_id INTEGER NOT NULL REFERENCES works(id) ON DELETE CASCADE,
    position INTEGER NOT NULL CHECK(position >= 0),
    name TEXT NOT NULL CHECK(name != ''),
    value TEXT NOT NULL,
    author INTEGER CHECK(author >= 0),
    PRIMARY KEY (work_id, position),
    FOREIGN KEY (work_id, author) REFERENCES authors(work_id, position)
        DEFERRABLE INITIALLY DEFERRED
) STRICT, WITHOUT ROWID;
