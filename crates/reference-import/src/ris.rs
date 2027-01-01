use crate::record::{FieldsExt, ImportedRecord, person};
use crate::tagged::Fields;
use reference_domain::ReferenceKind;

pub(super) fn record(raw: &str, fields: Fields<'_>) -> ImportedRecord {
    let mut row = ImportedRecord::new(raw, ReferenceKind::Other);
    if !matches!(fields.last(), Some(("ER", _))) {
        row.warn("Missing RIS end marker");
    }
    let mut start = None;
    let mut end = None;
    for (tag, value) in fields {
        let v = value.as_str();
        if v.is_empty() && tag != "TY" {
            continue;
        }
        match tag {
            "TY" => {
                row.field("source-type", v);
                row.work.kind = kind(v);
                if row.work.kind == ReferenceKind::Other {
                    row.warn("Check source type");
                }
            }
            "ID" => row.source_id = Some(value),
            "TI" | "T1" | "CT" => row.work.title = value,
            "AU" | "A1" => row.work.authors.push(person(v)),
            "PY" | "Y1" | "DA" => row.date(v),
            "JO" | "JF" | "T2" => row.work.container_title = Some(value),
            "JA" | "J2" => {
                row.field("journal-abbreviation", v);
                row.work.container_title.get_or_insert(value);
            }
            "AB" | "N2" => row.work.abstract_text = Some(value),
            "DO" => row.doi(v),
            "SP" => start = Some(value),
            "EP" => end = Some(value),
            "L1" | "L2" | "L4" => row.attachments.push(value),
            "ER" => {}
            _ => {
                if let Some(name) = name(tag, row.work.kind) {
                    row.field(name, v);
                } else {
                    row.unmapped(tag, v);
                }
            }
        }
    }
    match (start, end) {
        (Some(a), Some(b)) => row.field("pages", &format!("{a}-{b}")),
        (Some(a), None) => row.field("pages", &a),
        (None, Some(b)) => row.field("end-page", &b),
        _ => {}
    }
    row
}

fn name(tag: &str, kind: ReferenceKind) -> Option<&'static str> {
    Some(match tag {
        "A2" | "ED" => "editor",
        "A4" => "translator",
        "KW" => "keyword",
        "VL" => "volume",
        "IS" => "issue",
        "UR" => "url",
        "LA" => "language",
        "PB" => "publisher",
        "CY" | "PP" => "place",
        "SN" if matches!(
            kind,
            ReferenceKind::JournalArticle
                | ReferenceKind::ElectronicArticle
                | ReferenceKind::MagazineArticle
                | ReferenceKind::NewspaperArticle
        ) =>
        {
            "issn"
        }
        "SN" if matches!(
            kind,
            ReferenceKind::Book | ReferenceKind::Chapter | ReferenceKind::ElectronicBook
        ) =>
        {
            "isbn"
        }
        "SN" => "identifier",
        "ET" => "edition",
        "AD" => "affiliation",
        "Y2" => "access-date",
        "AN" => "accession-number",
        "DB" => "database-name",
        "N1" => "notes",
        "LB" => "label",
        "ST" => "short-title",
        "T3" => "series",
        "CN" => "call-number",
        "M3" => "publication-type",
        _ => return None,
    })
}

fn kind(code: &str) -> ReferenceKind {
    use reference_domain::ReferenceKind::*;
    match code {
        "JOUR" | "JFULL" => JournalArticle,
        "EJOUR" => ElectronicArticle,
        "BOOK" => Book,
        "CHAP" => Chapter,
        "EBOOK" => ElectronicBook,
        "ECHAP" => ElectronicBookSection,
        "EDBOOK" => EditedBook,
        "THES" => Thesis,
        "CPAPER" => ConferencePaper,
        "CONF" => ConferenceProceeding,
        "RPRT" => Report,
        "PAT" => Patent,
        "STAND" => Standard,
        "DATA" => Dataset,
        "COMP" => ComputerProgram,
        "NEWS" => NewspaperArticle,
        "MGZN" => MagazineArticle,
        "ELEC" => WebPage,
        "BLOG" => Blog,
        "MAP" => Map,
        "UNPB" => UnpublishedWork,
        "MANSCPT" => Manuscript,
        "GOVDOC" => GovernmentDocument,
        "BILL" => Bill,
        "CASE" => Case,
        "HEAR" => Hearing,
        "STAT" => Statute,
        "FIGURE" => Figure,
        "ADVS" => AudiovisualMaterial,
        "ART" => Artwork,
        "CHART" => ChartOrTable,
        "CLSWK" => ClassicalWork,
        "CTLG" => Catalog,
        "DICT" => Dictionary,
        "ENCYC" => Encyclopedia,
        "EQUA" => Equation,
        "GRANT" => Grant,
        "ICOMM" => PersonalCommunication,
        "MUSIC" => Music,
        "PAMP" => Pamphlet,
        "POD" => Podcast,
        "PRESS" => PressRelease,
        "SER" => Serial,
        "VIDEO" => VideoRecording,
        "GEN" => Document,
        _ => Other,
    }
}
