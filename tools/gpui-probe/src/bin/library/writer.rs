//! One bounded request per process. No UI, startup migration, or document paths.
use crate::styles::projects;
use reference_citation::writer::{self as formatter, Group, Record};
use reference_domain::ReferenceId;
use reference_storage::SqliteStore;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    io::{self, Read},
    path::{Path, PathBuf},
};

#[cfg(test)]
mod tests;

type ResultOf<T> = Result<T, &'static str>;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Request {
    Search {
        query: String,
    },
    Verify {
        token: String,
        library: String,
        works: Vec<Record>,
    },
    Compare {
        library: String,
        works: Vec<Record>,
    },
    Render {
        style: String,
        sources: Vec<Record>,
        sites: Vec<Group>,
    },
}

fn token(path: &Path) -> String {
    format!(
        "{:02x?}",
        Sha256::digest(path.as_os_str().as_encoded_bytes())
    )
}

fn read(path: &Path, works: &[Record]) -> ResultOf<Vec<Record>> {
    if works.is_empty() || works.len() > 10000 {
        return Err("selection");
    }
    let ids = works.iter().map(|w| ReferenceId(w.id)).collect::<Vec<_>>();
    let active = SqliteStore::read_selection(path, &ids).map_err(|_| "missing")?;
    Ok(active.iter().map(Record::from).collect())
}

fn compare(
    db: &Path,
    library: &str,
    works: &[Record],
    catalog: &projects::Catalog,
) -> ResultOf<Value> {
    use std::collections::{BTreeSet, HashMap};
    let identity = SqliteStore::word_identity(db).map_err(|_| "foreign")?;
    if identity != library || works.is_empty() || works.len() > 10000 {
        return Err("foreign");
    }
    let ids = works.iter().map(|w| ReferenceId(w.id)).collect::<Vec<_>>();
    let saved = works.iter().map(|w| (w.id, w)).collect::<HashMap<_, _>>();
    let mut missing = saved.keys().copied().collect::<BTreeSet<_>>();
    if saved.len() != works.len() {
        return Err("selection");
    }
    let mut changed = Vec::new();
    for item in SqliteStore::read_available(db, &ids).map_err(|_| "library")? {
        let record = Record::from(&item);
        missing.remove(&record.id);
        if saved.get(&record.id).copied() != Some(&record) {
            changed.push(record);
        }
    }
    // Match stable IDs, even if the author chose different Quarto aliases.
    // No filenames, uncited works, or project files cross the document boundary.
    let rows=catalog.projects.iter().map(|p|{
        let included=p.ids.iter().map(|id|id.0).collect::<BTreeSet<_>>();
        let outside=saved.keys().filter(|id| !included.contains(*id)).copied().collect::<BTreeSet<_>>();
        let matched=saved.len()-outside.len();
        json!({"name":p.name,"outside":outside,"matched":matched,"unused":included.len()-matched})
    }).collect::<Vec<_>>();
    Ok(json!({"changed":changed,"missing":missing,"projects":rows,"active":catalog.active}))
}

fn respond(db: &Path, input: Value) -> ResultOf<Value> {
    match serde_json::from_value(input).map_err(|_| "request")? {
        Request::Search { query } => {
            let (total, works) = SqliteStore::word_candidates(db, &query).map_err(|_| "library")?;
            let records = works.iter().map(Record::from).collect::<Vec<_>>();
            Ok(json!({"token":token(db),"total":total,"works":records}))
        }
        Request::Verify {
            token: shown,
            library,
            works,
        } => {
            if shown != token(db) || read(db, &works)? != works {
                return Err("changed");
            }
            // Search and Cancel are strictly read-only. First confirmed use
            // assigns the stable Office library identity, shared with Word.
            let identity = if library.is_empty() {
                SqliteStore::bind_word(db).map_err(|_| "library")?
            } else {
                let current = SqliteStore::word_identity(db).map_err(|_| "foreign")?;
                if current != library {
                    return Err("foreign");
                }
                current
            };
            Ok(json!({"library":identity}))
        }
        Request::Compare { library, works } => {
            let catalog = projects::load(db).map_err(|_| "project")?;
            compare(db, &library, &works, &catalog)
        }
        Request::Render {
            style,
            sources,
            sites,
        } => formatter::render(&style, &sources, sites),
    }
}

fn handle() -> ResultOf<Value> {
    let mut bytes = Vec::new();
    io::stdin()
        .lock()
        .take(16 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "input")?;
    if bytes.len() > 16 * 1024 * 1024 {
        return Err("size");
    }
    let input: Value = serde_json::from_slice(&bytes).map_err(|_| "input")?;
    let db = if input["op"] == "render" {
        PathBuf::new()
    } else {
        std::env::var_os("SCRINIUM_WRITER_LIBRARY")
            .map(PathBuf::from)
            .or_else(|| crate::config::recent().into_iter().next())
            .filter(|p| p.is_absolute() && p.is_file())
            .ok_or("library")?
    };
    respond(&db, input)
}

pub(super) fn run() -> io::Result<()> {
    let result = handle().unwrap_or_else(|code| json!({"error":code}));
    serde_json::to_writer(io::stdout().lock(), &result)?;
    Ok(())
}

#[cfg(any(test, debug_assertions))]
pub(super) fn sample(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    use reference_application::Library;
    use reference_domain::{Author, Bibliography, ReferenceKind};
    std::fs::File::create_new(path)?;
    let mut library = Library::new(SqliteStore::open(path)?);
    for key in ["Alpha", "Beta"] {
        let id = library.register(
            key,
            &Bibliography {
                kind: ReferenceKind::JournalArticle,
                title: format!("{key} sample"),
                authors: vec![Author::Person {
                    family: "Vale".into(),
                    given: "Theo".into(),
                }],
                year: Some(2024),
                container_title: Some("Sample Journal".into()),
                abstract_text: None,
                doi: None,
                pmid: None,
                metadata: vec![],
            },
        )?;
        if key == "Alpha"
            && std::env::var_os("SCRINIUM_WRITER_SAMPLE_PROJECT").is_some_and(|f| f == "1")
        {
            let root = std::env::var_os("SCRINIUM_CONFIG_DIR")
                .map(PathBuf::from)
                .ok_or("test config")?;
            if !root.is_absolute() || path.parent() != root.parent() {
                return Err("test directory".into());
            }
            let name = "Draft Alpha";
            projects::create(
                path,
                name,
                &path.with_extension("json"),
                reference_citation::quarto::Format::CslJson,
            )?;
            projects::publish(path, name, &[id])?;
        }
    }
    Ok(())
}
