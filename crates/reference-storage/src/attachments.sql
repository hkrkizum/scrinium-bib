CREATE TABLE attachments (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    work_id INTEGER NOT NULL REFERENCES works(id) ON DELETE CASCADE,
    role TEXT NOT NULL CHECK(role IN ('main', 'supplement', 'other')),
    mode TEXT NOT NULL CHECK(mode IN ('managed', 'external')),
    name TEXT NOT NULL,
    path TEXT,
    sha256 TEXT,
    origin TEXT,
    UNIQUE(work_id, role, origin),
    CHECK((path IS NOT NULL AND sha256 IS NOT NULL AND length(sha256) = 64)
        OR (mode = 'managed' AND origin IS NOT NULL AND path IS NULL AND sha256 IS NULL))
) STRICT;

CREATE UNIQUE INDEX managed_paths ON attachments(path) WHERE mode = 'managed';

CREATE TABLE attachment_cleanup (
    path TEXT PRIMARY KEY
) STRICT;
