//! Shared query and rendering operations independent of GPUI.
use super::contract::{Filters, Output, Source};
use reference_citation::{
    Cite, Error, Rendered, Result,
    catalog::{Catalog, Resolved, StyleInfo},
    engine,
    output::Document,
};
use reference_domain::{Author, Bibliography, CitationKey, MetadataField, Reference, ReferenceId};

pub(super) fn filtered(
    catalog: &Catalog,
    filters: &Filters,
    query: &str,
    favorites: &[String],
    recent: &[String],
) -> Vec<StyleInfo> {
    let mut styles: Vec<_> = catalog
        .styles()
        .iter()
        .filter(|style| {
            let source = match filters.source {
                Source::All => true,
                Source::Favorites => favorites.contains(&style.id),
                Source::Recent => recent.contains(&style.id),
                Source::Builtin => style.builtin,
                Source::Personal => !style.builtin,
            };
            source
                && style.matches(query)
                && filters
                    .format
                    .as_deref()
                    .is_none_or(|f| style.format.as_deref().unwrap_or_default() == f)
                && filters
                    .language
                    .as_deref()
                    .is_none_or(|l| style.locale.as_deref().unwrap_or_default() == l)
                && filters.subject.as_ref().is_none_or(|s| {
                    if s.is_empty() {
                        style.fields.is_empty()
                    } else {
                        style.fields.contains(s)
                    }
                })
        })
        .cloned()
        .collect();
    if filters.source == Source::Recent {
        styles.sort_by_key(|style| recent.iter().position(|id| id == &style.id));
    }
    styles
}

pub(super) fn pinned(catalog: &Catalog, id: &str, revision: &str) -> Result<Resolved> {
    let resolved = catalog.resolve(id)?;
    if !revision.is_empty() && resolved.revision != revision {
        return Err(Error::Invalid("Style revision changed".into()));
    }
    Ok(resolved)
}

pub(super) fn format(
    xml: &str,
    locale: &str,
    works: &[Reference],
    pages: &[String],
) -> Result<Rendered> {
    format_sites(xml, locale, works, pages, &Default::default())
}

pub(super) fn format_sites(
    xml: &str,
    locale: &str,
    works: &[Reference],
    pages: &[String],
    sites: &crate::papers::Sites,
) -> Result<Rendered> {
    if !pages.is_empty() && pages.len() != works.len() {
        return Err(Error::Invalid("Missing locator rows".into()));
    }
    if !super::manuscript::valid_sites(works, sites) {
        return Err(Error::Invalid("Invalid citation site".into()));
    }
    let distinct = super::manuscript::distinct(works)
        .ok_or_else(|| Error::Invalid("Inconsistent reference versions".into()))?;
    let mut cluster = Vec::new();
    let mut groups = Vec::with_capacity(sites.len() + 1);
    for (i, work) in works.iter().enumerate() {
        if sites.contains(&i) {
            groups.push(std::mem::take(&mut cluster));
        }
        cluster.push(Cite {
            id: work.id,
            page: pages
                .get(i)
                .map(|p| p.trim())
                .filter(|p| !p.is_empty())
                .map(str::to_owned),
        });
    }
    groups.push(cluster);
    engine::render(xml, locale, &distinct, &groups)
}

pub(super) fn document(output: &Rendered, which: Output) -> Result<Document> {
    match which {
        Output::Citation => Document::new(&output.citations, false),
        Output::Bibliography => Document::new(&output.bibliography, output.hanging_indent),
    }
}

pub(super) fn reorder(
    works: &mut [Reference],
    pages: &mut [String],
    from: usize,
    to: usize,
) -> bool {
    if works.len() != pages.len() || from.max(to) >= works.len() || from == to {
        return false;
    }
    let range = from.min(to)..=from.max(to);
    if from < to {
        works[range.clone()].rotate_left(1);
        pages[range].rotate_left(1);
    } else {
        works[range.clone()].rotate_right(1);
        pages[range].rotate_right(1);
    }
    true
}

// Only these synthetic works are used when no library item is selected.
pub(super) fn samples(one: Option<usize>) -> Result<Vec<Reference>> {
    use reference_domain::ReferenceKind as K;
    let fields = |pairs: &[(&str, &str)]| {
        pairs
            .iter()
            .map(|(name, value)| MetadataField {
                name: (*name).into(),
                value: (*value).into(),
                author: None,
            })
            .collect()
    };
    let person = |family: &str, given: &str| Author::Person {
        family: family.into(),
        given: given.into(),
    };
    let mut samples = Vec::new();
    for (i,(kind,title)) in [
        (K::JournalArticle,"Indexing field notes in a simulated lunar archive."),
        (K::Book,"A handbook of imaginary observatories"),
        (K::Chapter,"Classification of lunar notebooks"),
        (K::JournalArticle,"\u{67b6}\u{7a7a}\u{306e}\u{6708}\u{9762}\u{8cc7}\u{6599}\u{3092}\u{5206}\u{985e}\u{3059}\u{308b}"),
        (K::Report,"Synthetic research report"),
    ].into_iter().enumerate(){
        if one.is_some_and(|index|index!=i){continue;}
        let mut work=Bibliography {
            kind,title:title.into(),authors:vec![person("Vale","Theo")],year:Some(2024),
            container_title:None,doi:None,pmid:None,abstract_text:None,metadata:Vec::new()
        };
        match i{
            0=>{
                work.authors=[("Rowan","Mira"),("Finch","Owen"),("Marlow","Iris"),("Vale","Theo"),("Linden","Ada"),("Wren","Jules"),("Hale","Clara"),("Aster","Evan"),("Reed","Nina"),("Bell","Felix")].map(|(f,g)|person(f,g)).to_vec();
                work.container_title=Some("Journal of Fictional Archives".into());
                work.metadata=fields(&[("volume","8"),("pages","142-149"),("publication-date","2024-04-15"),("journal-abbreviation","J Fict Arch")]);
                work.doi=Some("10.0000/example.2024.001".into());
                work.pmid=Some("00000000".into());
            }
            1=>work.metadata=fields(&[("publisher","Imaginary Press"),("place","Example City")]),
            2=>{
                work.container_title=Some("Handbook of fictional archives".into());
                work.metadata=fields(&[("editor","Reed, Nina"),("publisher","Imaginary Press"),("pages","7-12")]);
            }
            3=>{
                work.authors=vec![person("\u{5c71}\u{7530}","\u{592a}\u{90ce}")];
                work.container_title=Some("\u{8a66}\u{9a13}\u{7528}\u{96d1}\u{8a8c}".into());
                work.metadata=fields(&[("language","ja"),("pages","12-17"),("volume","2")]);
            }
            _=>{
                work.authors=vec![Author::Organization("\u{8a66}\u{9a13}\u{7528}\u{7814}\u{7a76}\u{73ed}".into())];
                work.metadata=fields(&[("institution","Imaginary Institute"),("report-number","7")]);
            }
        }
        samples.push(Reference{id:ReferenceId(i as i64+1),citation_key:CitationKey::new(format!("sample{}",i+1)).ok_or_else(||Error::Invalid("Invalid sample".into()))?,bibliography:work});
    }
    Ok(samples)
}

/// The original table order is independent of reordering inside the preview.
#[derive(Default, Clone)]
pub(super) struct Selection {
    generation: u64,
    ids: Vec<ReferenceId>,
    current: Option<ReferenceId>,
}

impl Selection {
    pub(super) fn new(generation: u64, ids: &[ReferenceId], current: Option<ReferenceId>) -> Self {
        Self {
            generation,
            ids: ids.to_vec(),
            current,
        }
    }

    pub(super) fn matches(
        &self,
        generation: u64,
        ids: &[ReferenceId],
        current: Option<ReferenceId>,
    ) -> bool {
        self.generation == generation && self.ids == ids && self.current == current
    }
}
