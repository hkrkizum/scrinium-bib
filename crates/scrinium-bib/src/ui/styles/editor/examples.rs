//! One synthetic work for every bibliography branch. Never mutate the
//! selected manuscript, its order, or its page locators for these previews.
use super::Example;
use reference_citation::{Error, Result};
use reference_domain::{
    Author, Bibliography, CitationKey, MetadataField, Reference, ReferenceId, ReferenceKind as K,
};

impl Example {
    pub(in crate::ui::styles) fn reference(self) -> Result<Reference> {
        let (kind, title, container) = match self.kind {
            "article-journal" => (
                K::JournalArticle,
                "Cataloguing lunar observations",
                "Journal of Fictional Archives",
            ),
            "article-newspaper" => (K::NewspaperArticle, "Archive reopens", "Fictional Daily"),
            "book" => (K::Book, "A handbook of imaginary observatories", ""),
            "chapter" => (
                K::Chapter,
                "Classification of lunar notebooks",
                "Handbook of fictional archives",
            ),
            "paper-conference" => (
                K::ConferencePaper,
                "A new index for lunar notes",
                "Proceedings of the Imaginary Observatory",
            ),
            "thesis" => (K::Thesis, "The history of lunar archives", ""),
            "report" => (K::Report, "Lunar archive annual report", ""),
            "webpage" => (
                K::WebPage,
                "Our archive opening hours",
                "Fictional Archives",
            ),
            "article" => (
                K::Preprint,
                "Reconstructing observatory logs",
                "Fictional Preprints",
            ),
            "manuscript" => (K::Manuscript, "Observatory notebook", ""),
            "software" => (K::ComputerProgram, "Lunar archive viewer", ""),
            "patent" => (K::Patent, "A lunar notebook scanner", ""),
            "legal_case" => (K::Case, "Vale v. Fictional Archives", ""),
            "entry-encyclopedia" => (
                K::EncyclopediaArticle,
                "Moon",
                "Encyclopedia of fictional worlds",
            ),
            "post-weblog" => (K::BlogPost, "A night at the archive", "Observatory blog"),
            "post" => (
                K::SocialMedia,
                "Join the lunar survey",
                "Archive discussion",
            ),
            "motion_picture" => (K::Film, "Return to the observatory", ""),
            "graphic" => (K::Artwork, "Moonrise at the archive", ""),
            "document" => (K::Document, "Observatory operating instructions", ""),
            "song" => (K::Music, "Lunar overture", ""),
            _ => return Err(Error::Invalid("Unknown example type".into())),
        };
        let mut work = Bibliography {
            kind,
            title: title.into(),
            authors: vec![Author::Person {
                family: "Vale".into(),
                given: "Theo".into(),
            }],
            year: Some(2024),
            container_title: None,
            doi: None,
            pmid: None,
            abstract_text: None,
            metadata: Vec::new(),
        };
        if !self.sparse {
            work.container_title = (!container.is_empty()).then(|| container.to_owned());
            work.doi = Some("10.0000/synthetic.2024".into());
            let mut add = |name: &str, value: &str| {
                work.metadata.push(MetadataField {
                    name: name.into(),
                    value: value.into(),
                    author: None,
                })
            };
            add("publication-date", "2024-04-15");
            add("url", "https://example.org/archive");
            add("access-date", "2025-02-15");
            add("place", "Example City");
            match kind {
                K::Thesis => {
                    add("university", "Fictional University");
                    add("degree", "Doctoral thesis");
                }
                K::Report => add("institution", "Imaginary Institute"),
                _ => add("publisher", "Imaginary Press"),
            }
            if kind == K::JournalArticle {
                add("journal-abbreviation", "J Fict Arch");
                add("issn", "0000-0000");
                add("issue", "3");
            }
            if matches!(kind, K::Book | K::Chapter | K::EncyclopediaArticle) {
                add("editor", "Reed, Nina");
                add("translator", "Hale, Clara");
                add("edition", "2");
                add("isbn", "9780000000002");
            }
            if matches!(
                kind,
                K::Book
                    | K::Chapter
                    | K::EncyclopediaArticle
                    | K::JournalArticle
                    | K::ConferencePaper
            ) {
                add("volume", "8");
                add("pages", "142-149");
            }
            if matches!(kind, K::Report | K::Patent | K::Case) {
                add("document-number", "457");
            }
        }
        Ok(Reference {
            id: ReferenceId(-1),
            citation_key: CitationKey::new("sample".to_owned())
                .ok_or_else(|| Error::Invalid("Invalid sample key".into()))?,
            bibliography: work,
        })
    }
}
