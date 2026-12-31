-- Derived data only. Never put user observations under this foreign key.
CREATE TABLE pdf_index (
    attachment_id INTEGER PRIMARY KEY REFERENCES attachments(id) ON DELETE CASCADE,
    digest TEXT NOT NULL CHECK(length(digest)=64),
    revision INTEGER NOT NULL,
    state TEXT NOT NULL CHECK(state IN ('processing','ready','protected','blank','failed')),
    pages INTEGER NOT NULL CHECK(pages>=0),
    blank_pages INTEGER NOT NULL CHECK(blank_pages BETWEEN 0 AND pages)
) STRICT;

CREATE TABLE pdf_pages (
    id INTEGER PRIMARY KEY,
    attachment_id INTEGER NOT NULL REFERENCES pdf_index(attachment_id) ON DELETE CASCADE,
    page INTEGER NOT NULL CHECK(page>0),
    raw TEXT NOT NULL,
    folded TEXT NOT NULL,
    UNIQUE(attachment_id,page)
) STRICT;

CREATE VIRTUAL TABLE pdf_fts USING fts5(
    folded, content='pdf_pages', content_rowid='id', tokenize='trigram case_sensitive 1'
);
CREATE TRIGGER pdf_insert AFTER INSERT ON pdf_pages BEGIN
    INSERT INTO pdf_fts(rowid,folded) VALUES(new.id,new.folded);
END;
CREATE TRIGGER pdf_delete AFTER DELETE ON pdf_pages BEGIN
    INSERT INTO pdf_fts(pdf_fts,rowid,folded) VALUES('delete',old.id,old.folded);
END;
