CREATE TABLE labels (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    kind TEXT NOT NULL CHECK (kind IN ('tag', 'collection')),
    name TEXT NOT NULL,
    UNIQUE (kind, name)
) STRICT;

CREATE TABLE work_labels (
    work_id INTEGER NOT NULL REFERENCES works(id),
    label_id INTEGER NOT NULL REFERENCES labels(id),
    PRIMARY KEY (work_id, label_id)
) STRICT;

CREATE INDEX work_labels_by_label ON work_labels(label_id, work_id);
