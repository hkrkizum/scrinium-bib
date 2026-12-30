//! Synthetic references for style previews and publication checks.
use reference_citation::{Error, Result};
use reference_domain::{Author, Bibliography, CitationKey, MetadataField, Reference, ReferenceId};

/// Only these synthetic works are used when no library item is selected.
pub(crate) fn samples(one: Option<usize>) -> Result<Vec<Reference>> {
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
        // The mixed example pairs the existing English and Japanese journals.
        if one.is_some_and(|index| if index == 5 { !matches!(i, 0 | 3) } else { index != i }) {
            continue;
        }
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
