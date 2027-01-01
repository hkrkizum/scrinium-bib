//! Opt-in retrieval of the public catalog; only IDs ever leave this machine.
use std::{
    fs,
    io::{Read, Write},
    path::Path,
    time::Duration,
};

use reference_citation::{
    Error, Result,
    catalog::{Catalog, ImportPlan},
    public::{INDEX_URL, MAX_INDEX_BYTES, MAX_STYLE_BYTES, Repository},
};
use reqwest::blocking::Client;

fn invalid() -> Error {
    Error::Invalid("Invalid or unavailable public catalog response".into())
}

fn allowed(url: &str) -> bool {
    url == INDEX_URL
        || url
            .strip_prefix("https://www.zotero.org/styles/")
            .is_some_and(|s| {
                s.len() <= 256
                    && s.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
                    && s.bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            })
}

fn bounded(reader: impl Read, limit: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(invalid());
    }
    Ok(bytes)
}

fn client() -> Result<Client> {
    Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(concat!("Scrinium-Bib/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(25))
        .build()
        .map_err(|_| invalid())
}

fn get(client: &Client, url: &str, limit: usize) -> Result<Vec<u8>> {
    if !allowed(url) {
        return Err(invalid());
    }
    let response = client.get(url).send().map_err(|_| invalid())?;
    if !response.status().is_success() {
        return Err(invalid());
    }
    bounded(response, limit)
}

fn store(path: &Path, data: &[u8]) -> Result<Repository> {
    let repository = Repository::parse(data)?;
    let parent = path.parent().ok_or_else(invalid)?;
    fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(data)?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|e| e.error)?;
    Ok(repository)
}

pub fn cached() -> Result<Option<Repository>> {
    match fs::File::open(crate::config::config_dir().join("style-repository.json")) {
        Ok(file) => Repository::parse(&bounded(file, MAX_INDEX_BYTES)?).map(Some),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

pub fn refresh() -> Result<Repository> {
    let client = client()?;
    refresh_with(
        &crate::config::config_dir().join("style-repository.json"),
        |url, limit| get(&client, url, limit),
    )
}

/// Validate the downloaded catalog before replacing a local cache.
pub fn refresh_with(
    path: &Path,
    fetch: impl FnOnce(&str, usize) -> Result<Vec<u8>>,
) -> Result<Repository> {
    store(path, &fetch(INDEX_URL, MAX_INDEX_BYTES)?)
}

pub fn stage(repository: &Repository, catalog: &Catalog, ids: &[String]) -> Result<ImportPlan> {
    let client = client()?;
    let deadline = std::time::Instant::now() + Duration::from_secs(120);
    stage_with(
        repository,
        catalog,
        ids,
        || std::time::Instant::now() > deadline,
        |url, limit| get(&client, url, limit),
    )
}

/// Prepare a bounded import with an injected transport and deadline.
pub fn stage_with(
    repository: &Repository,
    catalog: &Catalog,
    ids: &[String],
    expired: impl Fn() -> bool,
    fetch: impl Fn(&str, usize) -> Result<Vec<u8>>,
) -> Result<ImportPlan> {
    let plan = repository.stage(catalog, ids, |url| {
        if expired() {
            return Err(invalid());
        }
        String::from_utf8(fetch(url, MAX_STYLE_BYTES)?).map_err(|_| invalid())
    })?;
    super::trial(&plan)?;
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_refresh_preserves_the_cache() -> Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path().join("cache");
        fs::write(&path, b"old")?;
        assert!(
            refresh_with(&path, |url, limit| {
                assert_eq!((url, limit), (INDEX_URL, MAX_INDEX_BYTES));
                Ok(vec![0])
            })
            .is_err()
        );
        assert_eq!(fs::read(path)?, b"old");
        Ok(())
    }

    #[test]
    fn explicit_live_repository_check() -> Result<()> {
        if std::env::var("SCRINIUM_TEST_ZOTERO").as_deref() != Ok("1") {
            return Ok(());
        }
        let root = tempfile::tempdir()?;
        let repository = store(
            &root.path().join("index.json"),
            &get(&client()?, INDEX_URL, MAX_INDEX_BYTES)?,
        )?;
        let catalog = Catalog::open(root.path().join("styles"))?;
        let plan = stage(
            &repository,
            &catalog,
            &["http://www.zotero.org/styles/2d-materials".into()],
        )?;
        assert!(!plan.changes.is_empty());
        Ok(())
    }
    #[test]
    fn only_fixed_https_paths_can_leave_the_machine() {
        assert!(allowed(INDEX_URL));
        assert!(allowed("https://www.zotero.org/styles/2d-materials"));
        for value in [
            "https://www.zotero.org/styles/../other",
            "http://www.zotero.org/styles/a",
            "https://www.zotero.org/styles/a?search=title",
            "https://www.zotero.org@localhost/styles/a",
            "https://www.zotero.org/styles/%2e%2e",
            "file:///tmp/a",
        ] {
            assert!(!allowed(value), "{value}");
        }
    }
    #[test]
    fn failed_or_oversized_download_preserves_the_verified_index() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("styles.json");
        let initial=br#"[{"title":"Journal","name":"journal","dependent":0,"categories":{"format":"numeric","fields":["medicine"]},"updated":"2021-02-05 05:27:13","href":"https://www.zotero.org/styles/journal"}]"#;
        store(&path, initial)?;
        assert!(store(&path, b"[]").is_err());
        assert!(store(&path, b"<html>error</html>").is_err());
        assert_eq!(std::fs::read(&path)?, initial);
        assert!(bounded(&b"12345"[..], 4).is_err());
        assert_eq!(bounded(&b"1234"[..], 4)?, b"1234");
        Ok(())
    }
}
