-- A record belongs to a report, not a mutable study label or an assessment.
CREATE TABLE research_appraisals (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id BLOB NOT NULL REFERENCES research_projects(id),
    token BLOB NOT NULL REFERENCES citation_ids(token),
    entry_revision INTEGER NOT NULL DEFAULT 1 CHECK(entry_revision>0),
    method TEXT, version TEXT, target TEXT, domain TEXT, judgement TEXT, reason TEXT,
    arm TEXT, timepoint TEXT, outcome TEXT, value TEXT, unit TEXT,
    CHECK (
        (method IS NOT NULL AND version IS NOT NULL AND target IS NOT NULL AND
         domain IS NOT NULL AND judgement IS NOT NULL AND reason IS NOT NULL AND
         arm IS NULL AND timepoint IS NULL AND outcome IS NULL AND value IS NULL AND unit IS NULL)
        OR
        (method IS NULL AND version IS NULL AND target IS NULL AND
         domain IS NULL AND judgement IS NULL AND reason IS NULL AND
         arm IS NOT NULL AND timepoint IS NOT NULL AND outcome IS NOT NULL AND value IS NOT NULL AND unit IS NOT NULL)
    )
) STRICT;
CREATE INDEX research_appraisals_owner ON research_appraisals(project_id, token);

-- An appraisal retains its confirmed page and quote even when a worksheet
-- value is cleared or the shared attachment is later replaced.
CREATE TABLE research_appraisal_sources (
    entry INTEGER PRIMARY KEY REFERENCES research_appraisals(id) ON DELETE CASCADE,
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
    bounds TEXT
) STRICT;
