-- Records are occurrences, not a second copy of library metadata. Immutable
-- citation tokens retain provenance when a report is removed or purged.
CREATE TABLE review_batches (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id BLOB NOT NULL REFERENCES research_projects(id),
    recorded_at INTEGER NOT NULL DEFAULT (unixepoch()),
    source TEXT NOT NULL CHECK(length(trim(source))>0),
    query TEXT NOT NULL,
    date TEXT NOT NULL,
    target TEXT NOT NULL,
    method TEXT NOT NULL,
    model TEXT NOT NULL,
    index_version TEXT NOT NULL,
    duplicate_reason TEXT NOT NULL
) STRICT;
CREATE INDEX review_sources ON review_batches(project_id,id);

CREATE TABLE review_records (
    batch_id INTEGER NOT NULL REFERENCES review_batches(id),
    ordinal INTEGER NOT NULL CHECK(ordinal>=0),
    token BLOB NOT NULL REFERENCES citation_ids(token),
    duplicate INTEGER NOT NULL CHECK(duplicate IN (0,1)),
    PRIMARY KEY(batch_id,ordinal)
) STRICT;

-- The parent uniquely identifies both project and report. Rejoining or
-- changing a title/abstract decision cannot revive a superseded judgment.
CREATE TABLE review_decisions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    first INTEGER NOT NULL REFERENCES research_events(seq),
    recorded_at INTEGER NOT NULL DEFAULT (unixepoch()),
    decision TEXT NOT NULL CHECK(decision IN ('include','exclude','hold','unavailable')),
    reason TEXT NOT NULL,
    note TEXT NOT NULL,
    study TEXT NOT NULL,
    CHECK(decision!='exclude' OR length(trim(reason))>0),
    CHECK(decision='include' OR study='')
) STRICT;
CREATE INDEX review_latest ON review_decisions(first,id DESC);
