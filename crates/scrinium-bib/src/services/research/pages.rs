//! A location binds physical pages and character offsets to one file revision.
use crate::contracts::research::Failure;
use reference_application::pdf::PdfHit;
use reference_domain::worksheet::Evidence;
use reference_domain::{
    ReferenceId,
    research::{ReportId, ResearchEvent},
    worksheet::FieldId,
};
use reference_storage::SqliteStore;
use std::path::Path;

#[cfg(test)]
mod tests {
    use super::*;
    use reference_application::ReferenceStore;
    use reference_domain::{
        research::ProjectSpec,
        worksheet::{Cell, FieldKind, FieldSpec},
    };
    use reference_storage::{AttachmentMode, AttachmentRole, PdfState};
    #[test]
    fn appraisal_page_survives_worksheet_change_but_rejects_stale_appraisal()
    -> Result<(), Box<dyn std::error::Error>> {
        use reference_domain::appraisal::Appraisal;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("db");
        crate::services::research::samples::seed(&path)?;
        let file = dir.path().join("file.pdf");
        std::fs::write(&file, b"%PDF-1.5\nx\n%%EOF")?;
        let mut db = SqliteStore::open_existing(&path)?;
        let paper = &db.list()?[0];
        let mut lib = Library::new(SqliteStore::open_existing(&path)?);
        let project = lib.start_research_project(
            ProjectSpec::new("Trial", "").ok_or("spec")?,
            &[ReportId::of(&paper.citation_key).ok_or("report")?],
            &[FieldSpec::new("Note", FieldKind::Text)],
            &[],
        )?;
        let member = &lib.research_rows(project.id, None, 1)?[0].latest;
        let field = &lib.research_fields(project.id)?[0];
        let a = db.attach(
            paper.id,
            &file,
            AttachmentRole::Main,
            AttachmentMode::External,
        )?;
        let source = Evidence {
            attachment_id: a.id,
            sha256: db.pdf_source(a.id)?.sha256.ok_or("hash")?,
            page: 3,
            printed_page: None,
            range: Some(1..4),
            quote: "120".into(),
            bounds: None,
        };
        let cell = Cell::Value("120".into());
        lib.save_research_evidence(member, field, &Default::default(), cell.clone(), source)?;
        let link = &lib.research_evidence(member)?[0];
        let data = Appraisal::Measurement {
            group: "All".into(),
            time: "Start".into(),
            outcome: "N".into(),
            value: "120".into(),
            unit: String::new(),
        };
        db.save_appraisal(member, None, &data, Some(link))?;
        let entry = &db.appraisals(member)?[0];
        let place = Place::appraisal(paper.id, entry, link);
        lib.set_research_cell(
            member,
            field,
            &lib.research_observation(member, field)?,
            Cell::Empty,
        )?;
        assert_eq!(
            load(&path, &place, Some(member))?.location(),
            (3, Some(1..4))
        );
        db.delete_appraisal(member, entry)?;
        assert!(load(&path, &place, Some(member))?.stale);
        Ok(())
    }

    #[test]
    fn replacing_a_pdf_after_search_cannot_highlight_unrelated_text()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("db");
        crate::services::research::samples::seed(&path)?;
        let file = dir.path().join("file.pdf");
        std::fs::write(&file, b"%PDF-1.5\nx\n%%EOF")?;
        let mut db = SqliteStore::open_existing(&path)?;
        let id = db.list()?[0].id;
        let a = db.attach(id, &file, AttachmentRole::Main, AttachmentMode::External)?;
        let src = db.pdf_source(a.id)?;
        db.index_pdf(
            &src,
            PdfState::Ready,
            &["".into(), "120 participants".into()],
        )?;
        let target = Place::hit(0, &db.search_pdf("participants", None, 1)?[0]);
        let found = load(&path, &target, None)?;
        assert_eq!(found.location(), (2, Some(4..16)));
        assert!(!found.stale);
        let card = Place::thumbnail(id, a.id, src.sha256.ok_or("digest")?, 2);
        let page = load(&path, &card, None)?;
        assert_eq!(page.location(), (2, None));
        assert!(page.target.hit.is_none() && page.target.mark.is_none());
        std::fs::write(file, b"%PDF-1.5\ny\n%%EOF")?;
        let replaced = load(&path, &target, None)?;
        assert!(replaced.stale);
        assert_eq!(replaced.location(), (1, None));
        let changed = load(&path, &card, None)?;
        assert!(changed.stale);
        assert_eq!(changed.location(), (1, None));
        Ok(())
    }
}

use reference_application::pdf::{Attachment, PdfSource};
use reference_application::{AppraisalStore, Library};
use reference_domain::worksheet::SavedEvidence;
use std::{ops::Range, sync::Arc};

#[derive(Clone)]
pub(crate) struct Place {
    pub work: ReferenceId,
    pub field: Option<FieldId>,
    pub attachment: Option<i64>,
    pub mark: Option<Evidence>,
    pub hit: Option<usize>,
    appraisal: Option<(i64, i64)>,
    thumbnail: Option<(String, usize)>,
}

impl Place {
    pub(crate) fn paper(work: ReferenceId, field: Option<FieldId>) -> Self {
        Self {
            work,
            field,
            attachment: None,
            mark: None,
            hit: None,
            appraisal: None,
            thumbnail: None,
        }
    }
    pub(crate) fn file(work: ReferenceId, id: i64) -> Self {
        Self {
            attachment: Some(id),
            ..Self::paper(work, None)
        }
    }
    pub(crate) fn thumbnail(work: ReferenceId, id: i64, digest: String, page: usize) -> Self {
        Self {
            thumbnail: Some((digest, page)),
            ..Self::file(work, id)
        }
    }
    pub(crate) fn hit(index: usize, h: &PdfHit) -> Self {
        let mark = Evidence {
            attachment_id: h.attachment_id,
            sha256: h.sha256.clone(),
            page: h.page,
            printed_page: None,
            range: Some(h.range.clone()),
            quote: h.quote.clone(),
            bounds: None,
        };
        Self {
            hit: Some(index),
            mark: Some(mark),
            ..Self::file(h.work_id, h.attachment_id)
        }
    }
    pub(crate) fn appraisal(
        work: ReferenceId,
        entry: &reference_domain::appraisal::Entry,
        link: &SavedEvidence,
    ) -> Self {
        Self {
            mark: Some(link.source.clone()),
            appraisal: Some((entry.id, entry.revision)),
            ..Self::file(work, link.source.attachment_id)
        }
    }
    pub(crate) fn evidence(work: ReferenceId, link: &SavedEvidence) -> Self {
        Self {
            mark: Some(link.source.clone()),
            field: Some(link.field),
            ..Self::file(work, link.source.attachment_id)
        }
    }
}

pub(crate) struct Material {
    pub title: String,
    pub target: Place,
    pub sources: Vec<Attachment>,
    pub active: Option<PdfSource>,
    pub evidence: Vec<SavedEvidence>,
    pub stale: bool,
    pub bytes: Option<Arc<[u8]>>,
}
impl Material {
    pub(crate) fn location(&self) -> (usize, Option<Range<usize>>) {
        if let Some((_, page)) = &self.target.thumbnail
            && !self.stale
        {
            return (*page, None);
        }
        if let Some(mark) = &self.target.mark
            && !self.stale
        {
            (mark.page, mark.range.clone())
        } else {
            (1, None)
        }
    }
}
pub(crate) fn load(
    path: &Path,
    where_to: &Place,
    member: Option<&ResearchEvent>,
) -> Result<Material, Failure> {
    let work = where_to.work;
    let mut target = where_to.clone();
    let paper = SqliteStore::read_selection(path, &[work])
        .map_err(|_| Failure::Stale)?
        .pop()
        .ok_or(Failure::Stale)?;
    if let Some(event) = member
        && ReportId::of(&paper.citation_key) != Some(event.report)
    {
        return Err(Failure::Stale);
    }
    let db = SqliteStore::open_existing(path).map_err(|_| Failure::Storage)?;
    let sources = db
        .pdf_attachments(Some(&[work]))
        .map_err(|_| Failure::Storage)?;
    let evidence = if let Some(event) = member {
        Library::new(SqliteStore::open_existing(path).map_err(|_| Failure::Storage)?)
            .research_evidence(event)?
    } else {
        vec![]
    };
    if target.attachment.is_none()
        && let Some(field) = target.field
        && let Some(link) = evidence.iter().find(|e| e.field == field && !e.stale)
    {
        target = Place::evidence(work, link);
    }
    let active = if let Some(id) = target.attachment {
        sources.iter().find(|a| a.id == id)
    } else {
        sources
            .iter()
            .find(|a| !a.missing && a.role == reference_storage::AttachmentRole::Main)
            .or_else(|| sources.iter().find(|a| !a.missing))
            .or_else(|| sources.first())
    }
    .map(|a| db.pdf_source(a.id))
    .transpose()
    .map_err(|_| Failure::Stale)?;
    if active
        .as_ref()
        .is_some_and(|s| s.attachment.work_id != work)
    {
        return Err(Failure::Stale);
    }
    let stale = if let Some((digest, _)) = &target.thumbnail {
        active.as_ref().and_then(|a| a.sha256.as_ref()) != Some(digest)
    } else if let Some(mark) = &target.mark {
        if active.as_ref().and_then(|a| a.sha256.as_ref()) != Some(&mark.sha256) {
            true
        } else if let Some((id, revision)) = target.appraisal {
            // A corrected worksheet can no longer verify an independent
            // measurement. Re-read exactly the appraisal that was displayed.
            let event = member.ok_or(Failure::Stale)?;
            !db.appraisals(event)?.iter().any(|entry| {
                entry.id == id
                    && entry.revision == revision
                    && entry
                        .source
                        .as_ref()
                        .is_some_and(|link| !link.stale && link.source == *mark)
            })
        } else {
            target.hit.is_none()
                && !evidence
                    .iter()
                    .any(|e| !e.stale && e.source == *mark && Some(e.field) == target.field)
        }
    } else {
        false
    };
    let bytes = active
        .as_ref()
        .filter(|s| s.sha256.is_some())
        .map(|s| db.pdf_bytes(s).map(Arc::from))
        .transpose()
        .map_err(|_| Failure::Stale)?;
    Ok(Material {
        title: paper.bibliography.title,
        target,
        sources,
        active,
        evidence,
        stale,
        bytes,
    })
}
