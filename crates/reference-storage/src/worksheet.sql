-- Metadata belongs to the project. Renaming or hiding a field never
-- rewrites observations, including those for detached or retired reports.
CREATE TABLE research_fields (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id BLOB NOT NULL REFERENCES research_projects(id),
    revision INTEGER NOT NULL DEFAULT 1 CHECK (revision > 0),
    name TEXT NOT NULL CHECK (length(trim(name)) > 0),
    kind TEXT NOT NULL CHECK (kind IN ('text','number','single','multiple','date','check','url','reference')),
    unit TEXT NOT NULL,
    choices TEXT NOT NULL,
    description TEXT NOT NULL,
    position INTEGER NOT NULL CHECK (position BETWEEN 0 AND 4294967295),
    hidden INTEGER NOT NULL CHECK (hidden IN (0,1)),
    UNIQUE(project_id, name),
    UNIQUE(project_id, id)
) STRICT;

-- A cleared observation is absent. The other two non-value states are
-- explicit so a count of zero never becomes an unknown measurement.
CREATE TABLE research_cells (
    project_id BLOB NOT NULL,
    token BLOB NOT NULL REFERENCES citation_ids(token),
    field_id INTEGER NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('missing','na','value')),
    raw TEXT,
    CHECK ((state = 'value' AND raw IS NOT NULL AND length(raw) > 0)
           OR (state != 'value' AND raw IS NULL)),
    PRIMARY KEY(project_id, token, field_id),
    FOREIGN KEY(project_id, field_id) REFERENCES research_fields(project_id, id)
) STRICT, WITHOUT ROWID;

CREATE INDEX research_conversion ON research_cells(project_id, field_id);

-- Only layout preferences live here. Removing a view cannot erase data.
CREATE TABLE research_views (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id BLOB NOT NULL REFERENCES research_projects(id),
    revision INTEGER NOT NULL DEFAULT 1 CHECK (revision > 0),
    name TEXT NOT NULL CHECK (length(trim(name)) > 0),
    kind TEXT NOT NULL CHECK (kind IN ('table','board','matrix','dashboard')),
    filter TEXT NOT NULL,
    layout TEXT NOT NULL,
    UNIQUE(project_id, name)
) STRICT;
