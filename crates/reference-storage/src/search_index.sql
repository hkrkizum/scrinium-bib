-- Keep one normalized copy. Dense literal scans use this table directly,
-- while selective searches use trigram postings to find candidate IDs.
DROP TABLE IF EXISTS temp.search_index;
DROP TABLE IF EXISTS temp.search_fts;
CREATE TEMP TABLE search_index (
    id INTEGER PRIMARY KEY,
    title TEXT NOT NULL,
    authors TEXT,
    container TEXT,
    summary TEXT,
    doi TEXT,
    pmid TEXT
);
-- A covering scan over titles avoids reading abstracts for short terms.
CREATE INDEX temp.search_titles ON search_index(title);
CREATE VIRTUAL TABLE temp.search_fts USING fts5(
    title, authors, container, summary, doi, pmid,
    content='', contentless_delete=1, tokenize='trigram case_sensitive 1'
);
CREATE TEMP TRIGGER search_insert AFTER INSERT ON temp.search_index BEGIN
    INSERT INTO search_fts(rowid, title, authors, container, summary, doi, pmid)
    VALUES (new.id, new.title, new.authors, new.container, new.summary, new.doi, new.pmid);
END;
CREATE TEMP TRIGGER search_delete AFTER DELETE ON temp.search_index BEGIN
    DELETE FROM search_fts WHERE rowid = old.id;
END;
