//! Headless distribution check with a fresh catalog and one synthetic article.

use reference_citation::{Cite, RichText, catalog::Catalog, engine::render};
use reference_domain::{
    Author, Bibliography, CitationKey, MetadataField, Reference, ReferenceId, ReferenceKind,
};

const JOURNAL: &str = "Journal of Fictional Archives";
const SHORT: &str = "J Fict Arch";
const TITLE: &str = "Lunar archives";

fn article() -> Result<Reference, &'static str> {
    Ok(Reference {
        id: ReferenceId(1),
        citation_key: CitationKey::new("sample").ok_or("Invalid sample key")?,
        bibliography: Bibliography {
            kind: ReferenceKind::JournalArticle,
            title: TITLE.into(),
            authors: vec![Author::Person {
                family: "Rowan".into(),
                given: "Mira".into(),
            }],
            year: Some(2024),
            container_title: Some(JOURNAL.into()),
            doi: None,
            pmid: None,
            abstract_text: None,
            metadata: [
                ("journal-abbreviation", SHORT),
                ("volume", "8"),
                ("pages", "142-149"),
            ]
            .into_iter()
            .map(|(name, value)| MetadataField {
                name: name.into(),
                value: value.into(),
                author: None,
            })
            .collect(),
        },
    })
}

fn plain(text: &RichText) -> String {
    text.iter().map(|run| run.text.as_str()).collect()
}

fn render_examples() -> Result<usize, &'static str> {
    let temp = tempfile::tempdir().map_err(|_| "Cannot create a test directory")?;
    let catalog = Catalog::open(temp.path().join("styles")).map_err(|_| "Cannot load styles")?;
    let works = [article()?];
    let citations = [vec![Cite {
        id: ReferenceId(1),
        page: None,
    }]];
    let cases = [
        // Resolve the bundled dependent style through its NLM parent.
        ("vancouver-nlm", "(1)", SHORT),
        ("apa", "(Rowan, 2024)", JOURNAL),
        ("american-medical-association", "1", SHORT),
        ("nature", "1", SHORT),
        ("sist02", "(1)", JOURNAL),
        ("elsevier-with-titles", "[1]", SHORT),
    ];
    for (name, expected, journal) in cases {
        let id = format!("http://www.zotero.org/styles/{name}");
        let style = catalog.resolve(&id).map_err(|_| name)?;
        let output = render(&style.xml, "", &works, &citations).map_err(|_| name)?;
        let ([citation], [entry]) = (output.citations.as_slice(), output.bibliography.as_slice())
        else {
            return Err(name);
        };
        let text = plain(entry);
        if plain(citation) != expected
            || !text.contains(TITLE)
            || !text.contains(journal)
            || (expected == "1" && !citation.iter().any(|run| run.superscript))
            || (name == "nature" && !entry.iter().any(|run| run.bold && run.text.contains('8')))
        {
            return Err(name);
        }
    }
    Ok(cases.len())
}

/// Check packaged style and locale resources without opening a user library.
pub(super) fn run() -> Result<(), &'static str> {
    let count = render_examples()?;
    crate::ui::style_clipboard::check_ci().map_err(|_| "Clipboard round trip failed")?;
    println!("Citation style checks passed: {count}");
    Ok(())
}

#[test]
fn offline_catalog_renders_six_styles() {
    assert_eq!(render_examples(), Ok(6));
}
