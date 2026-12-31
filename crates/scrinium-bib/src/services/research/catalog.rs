//! Read only the visible slice. Do not cache PDF bytes with the cards.
use reference_application::pdf::{Attachment, AttachmentRole};
use reference_domain::{Author, ReferenceId, research::ReportId};
use reference_storage::SqliteStore;
use std::path::Path;

pub(crate) struct Card {
    pub work: ReferenceId,
    pub byline: String,
    pub excerpt: String,
    pub file: Option<Attachment>,
}

fn concise(value: &str) -> String {
    let mut chars = value
        .split_whitespace()
        .enumerate()
        .flat_map(|(i, s)| (i > 0).then_some(' ').into_iter().chain(s.chars()));
    let mut result = chars.by_ref().take(159).collect::<String>();
    if let Some(last) = chars.next() {
        result.push(if chars.next().is_some() {
            '\u{2026}'
        } else {
            last
        });
    }
    result
}

pub(crate) fn load(path: &Path, slice: &[(ReferenceId, ReportId)]) -> Option<Vec<Card>> {
    let ids: Vec<_> = slice.iter().map(|&(id, _)| id).collect();
    let papers = SqliteStore::read_selection(path, &ids).ok()?;
    let db = SqliteStore::open_existing(path).ok()?;
    let attachments = db.pdf_attachments(Some(&ids)).ok()?;
    papers
        .into_iter()
        .zip(slice)
        .map(|(paper, &(work, report))| {
            if paper.id != work || ReportId::of(&paper.citation_key) != Some(report) {
                return None;
            }
            let b = paper.bibliography;
            let mut sources = Vec::new();
            if let Some(author) = b.authors.first() {
                let name = match author {
                    Author::Person { family, given } => format!("{family} {given}"),
                    Author::Organization(org) => org.clone(),
                };
                let rest = if b.authors.len() > 1 { " et al." } else { "" };
                sources.push(format!("{}{rest}", name.trim()));
            }
            if let Some(journal) = b.container_title {
                sources.push(journal);
            }
            let file = attachments
                .iter()
                .filter(|f| f.work_id == work)
                .min_by_key(|f| (f.missing, f.role != AttachmentRole::Main))
                .cloned();
            Some(Card {
                work,
                file,
                byline: concise(&sources.join("  /  ")),
                excerpt: concise(b.abstract_text.as_deref().unwrap_or_default()),
            })
        })
        .collect()
}

pub(crate) fn thumbnail(
    path: &Path,
    work: ReferenceId,
    attachment: i64,
) -> Option<(Vec<u8>, String)> {
    let db = SqliteStore::open_existing(path).ok()?;
    let source = db.pdf_source(attachment).ok()?;
    if source.attachment.work_id != work {
        return None;
    }
    Some((db.pdf_bytes(&source).ok()?, source.sha256?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use reference_application::ReferenceStore;
    use reference_domain::{Bibliography, CitationKey, ReferenceKind};
    use reference_storage::AttachmentMode;

    #[test]
    fn gallery_respects_scope_identity_and_readable_main_pdf()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("papers");
        let mut db = SqliteStore::open(&path)?;
        let mut ids = Vec::new();
        for title in ["First", "Other"] {
            let paper = Bibliography {
                kind: ReferenceKind::JournalArticle,
                title: title.into(),
                authors: vec![Author::Organization("Sample team".into())],
                year: Some(2022),
                container_title: Some("Journal".into()),
                doi: None,
                pmid: None,
                abstract_text: Some(format!("\nEarly  \nresults {}", "\u{8a66}".repeat(300))),
                metadata: vec![],
            };
            ids.push(
                db.insert(&CitationKey::new(title).ok_or("key")?, &paper)?
                    .ok_or("id")?,
            );
        }
        let row = |id| {
            SqliteStore::read_selection(&path, &[id])
                .ok()?
                .pop()
                .and_then(|r| ReportId::of(&r.citation_key).map(|report| (r.id, report)))
        };
        let first = row(ids[0]).ok_or("paper")?;
        let other = row(ids[1]).ok_or("paper")?;
        let supplement = dir.path().join("supplement.pdf");
        let main = dir.path().join("main.pdf");
        std::fs::write(&supplement, b"%PDF-1.4\nsupplement\n%%EOF")?;
        std::fs::write(&main, b"%PDF-1.4\nmain\n%%EOF")?;
        let alt = db.attach(
            first.0,
            &supplement,
            AttachmentRole::Supplement,
            AttachmentMode::External,
        )?;
        let pdf = db.attach(
            first.0,
            &main,
            AttachmentRole::Main,
            AttachmentMode::External,
        )?;
        let cards = load(&path, &[first]).ok_or("gallery")?;
        assert_eq!(cards.len(), 1);
        let card = &cards[0];
        assert_eq!(card.work, first.0);
        assert!(card.byline.contains("Sample team") && card.byline.contains("Journal"));
        assert!(card.excerpt.starts_with("Early results "));
        assert_eq!(card.excerpt.chars().count(), 160);
        assert_eq!(card.file.as_ref().map(|f| f.id), Some(pdf.id));
        assert!(load(&path, &[(first.0, other.1)]).is_none());
        std::fs::remove_file(main)?;
        let cards = load(&path, &[other, first]).ok_or("gallery")?;
        assert_eq!(cards[0].work, other.0);
        assert_eq!(cards[0].file, None);
        assert_eq!(cards[1].file.as_ref().map(|f| f.id), Some(alt.id));
        Ok(())
    }
}
