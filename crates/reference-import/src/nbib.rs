use crate::record::{FieldsExt, ImportedRecord, person};
use crate::tagged::Fields;
use reference_domain::{Author, ReferenceKind};

pub(super) fn record(raw: &str, fields: Fields<'_>) -> ImportedRecord {
    let mut row = ImportedRecord::new(raw, ReferenceKind::JournalArticle);
    let mut author = None;
    let mut full_name = false;
    for (tag, value) in fields {
        let v = value.as_str();
        if !matches!(tag, "FAU" | "AU" | "CN" | "AD" | "AUID") {
            author = None;
            full_name = false;
        }
        match tag {
            "PMID" if !v.is_empty() => {
                row.work.pmid = Some(value.clone());
                row.source_id = Some(value);
            }
            "TI" => row.work.title = value,
            "AB" => row.work.abstract_text = Some(value),
            "JT" => row.work.container_title = Some(value),
            "TA" => {
                row.field("journal-abbreviation", v);
                row.work.container_title.get_or_insert(value);
            }
            "DP" => row.date(v),
            "FAU" | "AU" | "CN" => {
                if tag == "AU" && full_name {
                    row.attribute("author-abbreviation", v, author);
                } else {
                    author = Some(row.work.authors.len());
                    row.work.authors.push(if tag == "CN" {
                        Author::Organization(value)
                    } else {
                        person(v)
                    });
                }
                full_name = tag == "FAU";
            }
            "AD" | "AUID" => {
                if author.is_none() {
                    row.warn("Unassigned author detail");
                }
                if tag == "AD" {
                    row.attribute("affiliation", v, author);
                } else if let Some(id) = v.strip_prefix("ORCID:") {
                    row.attribute("orcid", id.trim(), author);
                } else {
                    row.attribute("author-id", v, author);
                }
            }
            "LID" | "AID" => {
                if let Some(id) = v.strip_suffix(" [doi]") {
                    row.doi(id);
                } else if let Some(id) = v.strip_suffix(" [pii]") {
                    row.field("pii", id);
                } else {
                    row.field(tag, v);
                }
            }
            "BTI" => {
                row.work.kind = ReferenceKind::Book;
                row.field("book-title", v);
                if row.work.title.is_empty() {
                    row.work.title = value;
                }
            }
            "PT" => {
                if v == "Preprint" {
                    row.work.kind = ReferenceKind::Preprint;
                }
                row.field("publication-type", v);
            }
            _ => {
                if let Some(name) = name(tag) {
                    row.field(name, v);
                } else {
                    row.unmapped(tag, v);
                }
            }
        }
    }
    row
}

// Relationship and administrative tags retain their NLM namespaces and direction.
fn name(tag: &str) -> Option<&str> {
    Some(match tag {
        "DEP" => "epub-date",
        "PHST" => "publication-history",
        "PST" => "publication-status",
        "VI" => "volume",
        "IP" => "issue",
        "PG" => "pages",
        "JID" => "nlm-id",
        "IS" => "issn",
        "ISBN" => "isbn",
        "SO" => "citation",
        "MH" => "mesh",
        "OT" => "keyword",
        "OTO" => "keyword-source",
        "LA" => "language",
        "CI" => "copyright",
        "COIS" | "COI" => "conflict-of-interest",
        "RN" => "substance",
        "NM" => "substance-name",
        "GR" => "grant",
        "GS" => "gene",
        "PMC" => "pmcid",
        "MID" => "nihmsid",
        "PB" => "publisher",
        "PL" => "place",
        "EN" => "edition",
        "TT" => "transliterated-title",
        "CTI" => "chapter-title",
        "VTI" => "volume-title",
        "CP" => "chapter",
        "FED" => "editor",
        "ED" => "editor-abbreviation",
        "FIR" => "investigator",
        "IR" => "investigator-abbreviation",
        "IRAD" => "investigator-affiliation",
        "OAB" => "other-abstract",
        "OABL" => "other-abstract-language",
        "OCI" => "other-copyright",
        "CIN" | "CON" | "CRF" | "CRI" | "DDIN" | "DRIN" | "ECF" | "ECI" | "EFR" | "EIN" | "ORI"
        | "RIN" | "ROF" | "RPF" | "RPI" | "RRI" | "RRF" | "SPIN" | "UIN" | "UOF" | "OWN"
        | "STAT" | "DCOM" | "LR" | "CRDT" | "CTDT" | "DRDT" | "EDAT" | "MHDA" | "PMCR" | "GN"
        | "RF" | "SB" | "SFM" | "FPS" | "PS" | "OID" | "SI" => tag,
        _ => return None,
    })
}
