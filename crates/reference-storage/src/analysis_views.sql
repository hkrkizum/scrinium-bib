-- Extend the CHECK constraint without dropping columns, revisions or
-- the high-water mark of previously deleted views.
CREATE TABLE research_views_next (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id BLOB NOT NULL REFERENCES research_projects(id),
    revision INTEGER NOT NULL DEFAULT 1 CHECK (revision > 0),
    name TEXT NOT NULL CHECK (length(trim(name)) > 0),
    kind TEXT NOT NULL CHECK (kind IN ('table','board','matrix','dashboard','gallery','network','map','themes','duplicates','priority')),
    filter TEXT NOT NULL,
    layout TEXT NOT NULL,
    UNIQUE(project_id, name)
) STRICT;

INSERT INTO research_views_next(id, project_id, revision, name, kind, filter, layout)
    SELECT id, project_id, revision, name, kind, filter, layout FROM research_views;
UPDATE sqlite_sequence SET seq = MAX(seq, COALESCE(
    (SELECT seq FROM sqlite_sequence WHERE name='research_views'), 0))
    WHERE name='research_views_next';
DROP TABLE research_views;
ALTER TABLE research_views_next RENAME TO research_views;
