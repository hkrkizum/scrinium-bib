CREATE TABLE search_state (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    revision INTEGER NOT NULL
) STRICT;

CREATE TABLE search_dirty (id INTEGER PRIMARY KEY) STRICT;

CREATE TABLE search_index (
    id INTEGER PRIMARY KEY,
    title TEXT NOT NULL,
    authors TEXT,
    container TEXT,
    summary TEXT,
    doi TEXT,
    pmid TEXT
) STRICT;

CREATE INDEX search_sort_year ON works(year DESC, id);
CREATE INDEX search_sort_title ON works(title, id);
CREATE INDEX search_titles ON search_index(title);
CREATE INDEX search_doi_idx ON search_index(doi) WHERE doi IS NOT NULL;
CREATE INDEX search_pmid_idx ON search_index(pmid) WHERE pmid IS NOT NULL;

CREATE VIRTUAL TABLE search_fts USING fts5(
    title, authors, container, summary, doi, pmid,
    content='search_index', content_rowid='id', tokenize='trigram case_sensitive 1'
);

CREATE TRIGGER search_insert AFTER INSERT ON search_index BEGIN
    INSERT INTO search_fts(rowid, title, authors, container, summary, doi, pmid)
    VALUES (new.id, new.title, new.authors, new.container, new.summary, new.doi, new.pmid);
    INSERT INTO search_dirty VALUES (new.id) ON CONFLICT DO NOTHING;
END;

CREATE TRIGGER search_delete AFTER DELETE ON search_index BEGIN
    INSERT INTO search_fts(search_fts, rowid, title, authors, container, summary, doi, pmid)
    VALUES ('delete', old.id, old.title, old.authors, old.container, old.summary, old.doi, old.pmid);
    INSERT INTO search_dirty VALUES (old.id) ON CONFLICT DO NOTHING;
END;

CREATE TRIGGER search_modified AFTER UPDATE ON search_index BEGIN
    UPDATE search_state SET revision = 0;
END;

CREATE TRIGGER search_work_insert AFTER INSERT ON works BEGIN
    INSERT INTO search_dirty VALUES (new.id) ON CONFLICT DO NOTHING;
END;

CREATE TRIGGER search_work_update AFTER UPDATE OF id, title, container_title, doi ON works BEGIN
    INSERT INTO search_dirty VALUES (old.id), (new.id) ON CONFLICT DO NOTHING;
END;

CREATE TRIGGER search_work_delete AFTER DELETE ON works BEGIN
    INSERT INTO search_dirty VALUES (old.id) ON CONFLICT DO NOTHING;
END;

CREATE TRIGGER search_author_insert AFTER INSERT ON authors BEGIN
    INSERT INTO search_dirty VALUES (new.work_id) ON CONFLICT DO NOTHING;
END;

CREATE TRIGGER search_author_update AFTER UPDATE ON authors BEGIN
    INSERT INTO search_dirty VALUES (old.work_id), (new.work_id) ON CONFLICT DO NOTHING;
END;

CREATE TRIGGER search_author_delete AFTER DELETE ON authors BEGIN
    INSERT INTO search_dirty VALUES (old.work_id) ON CONFLICT DO NOTHING;
END;

CREATE TRIGGER search_details_insert AFTER INSERT ON work_details BEGIN
    INSERT INTO search_dirty VALUES (new.work_id) ON CONFLICT DO NOTHING;
END;

CREATE TRIGGER search_details_update AFTER UPDATE ON work_details BEGIN
    INSERT INTO search_dirty VALUES (old.work_id), (new.work_id) ON CONFLICT DO NOTHING;
END;

CREATE TRIGGER search_details_delete AFTER DELETE ON work_details BEGIN
    INSERT INTO search_dirty VALUES (old.work_id) ON CONFLICT DO NOTHING;
END;
