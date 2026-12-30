//! Derive all PDF destinations from the verified database, never from paths
//! supplied by an archive manifest. Use only portable filename characters.
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use rusqlite::{Connection, OpenFlags, Row};
use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

use crate::attachments::{local_path, managed_path};
use crate::backup::{sibling, snapshot::Archive};
use crate::{Result, StorageError::Snapshot};

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Pdf {
    pub id: i64,
    pub work: i64,
    pub name: String,
    pub role: String,
    pub external: bool,
    // External originals are exported as metadata, never as catalogue links.
    pub original: Option<String>,
    pub sha256: Option<String>,
    pub relative: String,
    pub bytes: Option<u64>,
}

impl Pdf {
    pub fn original_file(&self, db: &Path) -> Result<Option<PathBuf>> {
        original_file(db, self.external, self.original.as_deref())
    }
}

pub(super) fn original_file(
    db: &Path,
    external: bool,
    name: Option<&str>,
) -> Result<Option<PathBuf>> {
    let Some(name) = name else {
        return Ok(None);
    };
    if external {
        let path = Path::new(name);
        local_path(path)?;
        if !path.is_absolute() {
            return Err(Snapshot);
        }
        Ok(Some(path.into()))
    } else {
        Ok(Some(managed_path(&sibling(db, ".files"), name)?))
    }
}

// Only these three columns are needed for a coverage reminder.
pub(super) struct Source {
    pub external: bool,
    pub original: Option<String>,
    pub sha256: Option<String>,
}

impl Source {
    pub fn read(row: &Row<'_>, offset: usize) -> Result<Self> {
        let external = match row.get_ref(offset)?.as_str().map_err(|_| Snapshot)? {
            "managed" => false,
            "external" => true,
            _ => return Err(Snapshot),
        };
        let original: Option<String> = row.get(offset + 1)?;
        let sha256: Option<String> = row.get(offset + 2)?;
        if original.is_some() && sha256.is_none()
            || external && original.is_none()
            || sha256
                .as_deref()
                .is_some_and(|s| s.len() != 64 || !s.bytes().all(|c| c.is_ascii_hexdigit()))
        {
            return Err(Snapshot);
        }
        Ok(Self {
            external,
            original,
            sha256,
        })
    }
}

pub(super) struct Work {
    id: i64,
    key: String,
    title: String,
    authors: String,
    year: String,
    trashed: bool,
}

pub(super) struct Catalog {
    pub works: Vec<Work>,
    pub pdfs: Vec<Pdf>,
}

fn portable(key: &str, id: i64, used: &mut BTreeSet<String>) -> String {
    let mut name = String::new();
    for c in key.nfkc() {
        let c = if c.is_alphanumeric() || matches!(c, '-' | '_') {
            c
        } else {
            '_'
        };
        if name.len() + c.len_utf8() > 48 {
            break;
        }
        name.push(c);
    }
    let upper = name.to_ascii_uppercase();
    if matches!(upper.as_str(), "" | "CON" | "PRN" | "AUX" | "NUL")
        || (upper.len() == 4
            && (upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.ends_with(|c: char| c.is_ascii_digit()))
    {
        name.insert(0, '_');
    }
    while !used.insert(name.to_lowercase()) {
        name.push_str(&format!("_{id}"));
    }
    name
}

impl Catalog {
    pub fn read(path: &Path, include_text: bool) -> Result<Self> {
        let mut db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.pragma_update(None, "trusted_schema", false)?;
        let tx = db.transaction()?;
        crate::migration::verify_snapshot(&tx)?;
        let mut keys = BTreeMap::new();
        let mut used = BTreeSet::new();
        let mut works = Vec::new();
        // Automatic backups and verification need only stable file names and
        // counts. Avoid loading every title and author for these operations.
        let mut query = tx.prepare(if include_text {
            "SELECT w.id,w.citation_key,w.title,coalesce(w.year || '', ''), t.id IS NOT NULL,
             coalesce((SELECT group_concat(coalesce(organization, trim(family || ' ' || given_name)), ', ' ORDER BY position)
                       FROM authors WHERE work_id=w.id),'')
             FROM works w LEFT JOIN trash t ON t.work_id=w.id ORDER BY w.id"
        } else {
            "SELECT w.id,w.citation_key,'','',t.id IS NOT NULL,''
             FROM works w LEFT JOIN trash t ON t.work_id=w.id ORDER BY w.id"
        })?;
        let mut rows = query.query([])?;
        while let Some(row) = rows.next()? {
            let id = row.get(0)?;
            let key: String = row.get(1)?;
            keys.insert(id, portable(&key, id, &mut used));
            works.push(Work {
                id,
                key,
                title: row.get(2)?,
                year: row.get(3)?,
                trashed: row.get(4)?,
                authors: row.get(5)?,
            });
        }
        let digest = crate::attachments::missing::digest_column(&tx)?;
        let mut query = tx.prepare(&format!(
            "SELECT id,work_id,name,role,mode,path,{digest},
             row_number() OVER(PARTITION BY work_id,role ORDER BY id)
             FROM attachments a ORDER BY work_id,id"
        ))?;
        let mut rows = query.query([])?;
        let mut pdfs = Vec::new();
        while let Some(row) = rows.next()? {
            let work = row.get(1)?;
            let key = keys.get(&work).ok_or(Snapshot)?;
            let role: String = row.get(3)?;
            let number: i64 = row.get(7)?;
            let suffix = match role.as_str() {
                "main" if number == 1 => String::new(),
                "main" => format!("_main_{number:02}"),
                "supplement" => format!("_suppl_{number:02}"),
                "other" => format!("_other_{number:02}"),
                _ => return Err(Snapshot),
            };
            let Source {
                external,
                original,
                sha256,
            } = Source::read(row, 4)?;
            if !external && let Some(name) = original.as_deref() {
                managed_path(&sibling(path, ".files"), name)?;
            }
            pdfs.push(Pdf {
                id: row.get(0)?,
                work,
                name: row.get(2)?,
                role,
                external,
                original,
                sha256,
                relative: format!("attachments/{key}/{key}{suffix}.pdf"),
                bytes: None,
            });
        }
        Ok(Self { works, pdfs })
    }

    pub fn trashed(&self) -> u64 {
        self.works.iter().filter(|w| w.trashed).count() as u64
    }
}

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

pub(super) fn readme(archive: &Archive, works: &[Work]) -> Result<String> {
    let s = &archive.stats;
    // Inline the shared favicon so the catalog works offline without another
    // file in the archive. Only this fixed asset goes into the data URL.
    let icon = include_str!("../../../../assets/favicon.svg")
        .trim()
        .replace('%', "%25")
        .replace('#', "%23")
        .replace('"', "%22")
        .replace('<', "%3C")
        .replace('>', "%3E")
        .replace(' ', "%20");
    let mut html = include_str!("readme.html")
        .replace("{icon}", &icon)
        .replace(
            "{date}",
            &time::OffsetDateTime::from_unix_timestamp(s.created)
                .map_err(|_| Snapshot)?
                .to_string(),
        )
        .replace("{app}", env!("CARGO_PKG_VERSION"))
        .replace("{works}", &s.works.to_string())
        .replace("{trash}", &s.trashed.to_string())
        .replace("{managed}", &s.managed.to_string())
        .replace("{external}", &s.external.to_string())
        .replace("{missing}", &s.missing.to_string())
        .replace("{bytes}", &s.bytes.to_string())
        .replace(
            "{type}",
            if s.automatic {
                "automatic"
            } else if s.partial {
                "partial"
            } else {
                "full"
            },
        );
    if !s.automatic {
        let mut files = archive.attachments.iter().peekable();
        html.push_str("<tbody>");
        for work in works {
            html.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>",
                escape(&work.key),
                escape(&work.title),
                escape(&work.authors),
                escape(&work.year),
                if work.trashed {
                    "&#12372;&#12415;&#31665;"
                } else {
                    ""
                }
            ));
            while let Some(pdf) = files.next_if(|p| p.work == work.id) {
                if pdf.bytes.is_some() {
                    html.push_str(&format!(
                        "<a href=\"{}\">{}</a><br>",
                        pdf.relative,
                        escape(&pdf.name)
                    ));
                } else {
                    html.push_str(&format!("{} (&#27424;&#33853;)<br>", escape(&pdf.name)));
                }
            }
            html.push_str("</td></tr>");
        }
        html.push_str("</tbody>");
    }
    html.push_str("</table></section></main></body></html>");
    Ok(html)
}
