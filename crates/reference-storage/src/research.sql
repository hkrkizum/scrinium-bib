-- Names are local display values. An enrollment belongs to the persisted
-- report, not a changeable citation label or a row number in another library.
CREATE TABLE research_projects (
    id BLOB PRIMARY KEY DEFAULT (randomblob(16)) CHECK (length(id) = 16),
    name TEXT NOT NULL UNIQUE CHECK (length(trim(name)) > 0),
    objective TEXT NOT NULL
) STRICT;

-- History survives detaching a report. The token reservation also survives a
-- hard purge, without retaining a copy of the bibliography or PDF here.
CREATE TABLE research_events (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id BLOB NOT NULL REFERENCES research_projects(id),
    token BLOB NOT NULL REFERENCES citation_ids(token),
    action TEXT NOT NULL CHECK (action IN ('join', 'remove', 'include', 'exclude', 'hold')),
    note TEXT NOT NULL,
    recorded_at INTEGER NOT NULL DEFAULT (unixepoch()),
    CHECK (action != 'exclude' OR length(trim(note)) > 0),
    CHECK (action NOT IN ('join', 'remove') OR note = '')
) STRICT;

CREATE INDEX research_latest ON research_events(project_id, token, seq DESC);
