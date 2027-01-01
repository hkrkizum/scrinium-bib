//! Single-record lookups. Input is never a request URL. Only a validated
//! identifier can become part of the fixed provider endpoint.
#[cfg(test)]
mod tests;
use super::Preview;
use reference_application::identifiers::{doi as normalized_doi, pmid as normalized_pmid};
use reference_import::Format;
use reference_storage::transfer;
use reqwest::{Url, blocking::Client};
use std::{io::Read, path::Path, time::Duration};

const MAX_BYTES: usize = 2 * 1024 * 1024;
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Provider {
    Crossref,
    PubMed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lookup {
    provider: Provider,
    value: String,
}

impl Lookup {
    pub fn parse(input: &str) -> Option<Self> {
        let input = input.trim();
        if input.len() > 512
            || input.contains(char::is_control)
            || reference_domain::public_link::has_credentials(input)
        {
            return None;
        }
        let lower = input.to_ascii_lowercase();
        let pmid = lower
            .strip_prefix("pmid:")
            .map(str::trim)
            .or_else(|| {
                lower
                    .strip_prefix("https://pubmed.ncbi.nlm.nih.gov/")
                    .map(|id| id.strip_suffix('/').unwrap_or(id))
            })
            .unwrap_or(&lower);
        if let Some(pmid) = reference_domain::public_link::numeric_pmid(pmid)
            && (1..=9).contains(&pmid.len())
            && !pmid.starts_with('0')
            && pmid.bytes().all(|c| c.is_ascii_digit())
        {
            return Some(Self {
                provider: Provider::PubMed,
                value: pmid,
            });
        }
        let value = normalized_doi(input);
        let (registrant, suffix) = value.strip_prefix("10.")?.split_once('/')?;
        if !(4..=9).contains(&registrant.len())
            || !registrant.bytes().all(|c| c.is_ascii_digit())
            || !suffix
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._;-/:()+".contains(&c))
            || suffix
                .split('/')
                .any(|part| matches!(part, "" | "." | ".."))
        {
            return None;
        }
        Some(Self {
            provider: Provider::Crossref,
            value,
        })
    }

    pub fn value(&self) -> &str {
        &self.value
    }

    pub fn host(&self) -> &'static str {
        match self.provider {
            Provider::Crossref => "api.crossref.org",
            Provider::PubMed => "eutils.ncbi.nlm.nih.gov",
        }
    }

    pub fn source(&self) -> &'static str {
        match self.provider {
            Provider::Crossref => "Crossref",
            Provider::PubMed => "PubMed",
        }
    }

    pub fn format(&self) -> Format {
        match self.provider {
            Provider::Crossref => Format::Ris,
            Provider::PubMed => Format::Nbib,
        }
    }

    fn url(&self) -> Result<Url> {
        let mut url =
            Url::parse(&format!("https://{}/", self.host())).map_err(|_| "lookup-error")?;
        match self.provider {
            Provider::Crossref => {
                url.path_segments_mut()
                    .map_err(|_| "lookup-error")?
                    .push("works")
                    .extend(self.value.split('/'))
                    .extend(["transform", "application", "x-research-info-systems"]);
            }
            Provider::PubMed => {
                url.set_path("/entrez/eutils/efetch.fcgi");
                url.query_pairs_mut()
                    .append_pair("db", "pubmed")
                    .append_pair("id", &self.value)
                    .append_pair("rettype", "medline")
                    .append_pair("retmode", "text");
            }
        }
        Ok(url)
    }

    fn validate(&self, bytes: &[u8]) -> Result<()> {
        let input = std::str::from_utf8(bytes).map_err(|_| "lookup-invalid")?;
        // Reject multi-record responses before allocating a vector of records.
        let first = match self.provider {
            Provider::Crossref => "TY",
            Provider::PubMed => "PMID",
        };
        let count = input
            .split(['\r', '\n'])
            .filter(|line| {
                line.split_once('-')
                    .is_some_and(|(tag, _)| tag.trim_end() == first)
            })
            .count();
        if count != 1 || input.contains('\0') {
            return Err("lookup-invalid");
        }
        let records =
            reference_import::parse(self.format(), bytes).map_err(|_| "lookup-invalid")?;
        let [record] = records.as_slice() else {
            return Err("lookup-invalid");
        };
        let matches = match self.provider {
            Provider::Crossref => record
                .work
                .doi
                .as_deref()
                .is_some_and(|doi| normalized_doi(doi) == self.value),
            Provider::PubMed => record
                .work
                .pmid
                .as_deref()
                .is_some_and(|id| normalized_pmid(id) == self.value()),
        };
        if !matches
            || record.work.title.trim().is_empty()
            || record.warnings.iter().any(|warning| {
                matches!(
                    warning.as_str(),
                    "Missing RIS end marker" | "Conflicting DOIs" | "Conflicting PMIDs"
                )
            })
        {
            return Err("lookup-invalid");
        }
        Ok(())
    }

    pub(super) fn fetch(&self, db: &Path, template: &str) -> Result<Preview> {
        self.preview(db, template, get)
    }

    /// Inject a transport while keeping source validation mandatory.
    pub fn preview(
        &self,
        db: &Path,
        template: &str,
        fetch: impl FnOnce(Url) -> Result<Vec<u8>>,
    ) -> Result<Preview> {
        let bytes = fetch(self.url()?)?;
        if bytes.len() > MAX_BYTES {
            return Err("lookup-invalid");
        }
        self.validate(&bytes)?;
        transfer::preview_download(
            db,
            bytes,
            reference_import::parser(self.format()),
            self.source(),
            template,
        )
        .map(Preview)
        .map_err(|error| super::import_error(error, "import-read-error"))
    }
}

fn body(status: u16, reader: impl Read) -> Result<Vec<u8>> {
    match status {
        200 => {}
        404 => return Err("lookup-not-found"),
        429 => return Err("lookup-later"),
        _ => return Err("lookup-error"),
    }
    let mut bytes = Vec::new();
    reader
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "lookup-error")?;
    if bytes.len() > MAX_BYTES {
        return Err("lookup-invalid");
    }
    Ok(bytes)
}

fn get(url: Url) -> Result<Vec<u8>> {
    let response = Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(concat!("Scrinium-Bib/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(25))
        .build()
        .map_err(|_| "lookup-error")?
        .get(url)
        .send()
        .map_err(|_| "lookup-error")?;
    body(response.status().as_u16(), response)
}
