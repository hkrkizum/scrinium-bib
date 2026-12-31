//! Selection-driven detail requests and the saved metadata projection.

use std::collections::HashSet;

use reference_domain::{Author, Reference, ReferenceId};

use crate::ui::label;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Intent {
    Preview,
    Edit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EditRequest {
    Open,
    Resume,
    Blocked(&'static str),
}

// The selected work can differ from an unsaved editor kept behind its preview.
// Only the explicit Resume action may switch selection back to a different work.
pub(super) fn edit_request(
    target: ReferenceId,
    edited: Option<ReferenceId>,
    composing: bool,
) -> EditRequest {
    if composing {
        return EditRequest::Blocked("feedback-edit-composing");
    }
    match edited {
        None => EditRequest::Open,
        Some(id) if target == id => EditRequest::Resume,
        Some(_) => EditRequest::Blocked("feedback-edit-pending"),
    }
}

#[derive(Default)]
pub(super) enum Panel {
    #[default]
    Registration,
    Loading(ReferenceId, Intent),
    Preview(Preview),
    Editing,
    Failed,
}

impl Panel {
    pub(super) fn attachment_target(&self, editing: Option<ReferenceId>) -> Option<ReferenceId> {
        match self {
            Self::Preview(preview) => Some(preview.id),
            Self::Editing => editing,
            _ => None,
        }
    }
}

#[derive(Debug, Eq, PartialEq)]
pub(super) enum Reply {
    Ignore,
    Fetch(ReferenceId),
    Open(Intent),
}

#[derive(Default)]
pub(super) struct Inspector {
    pub(super) panel: Panel,
    in_flight: Option<ReferenceId>,
}

impl Inspector {
    pub(super) fn show(&mut self, panel: Panel) {
        self.panel = panel;
    }

    // Keep one request per query in flight while the arrow key is held.
    pub(super) fn request(&mut self, id: ReferenceId, intent: Intent) -> Option<ReferenceId> {
        self.show(Panel::Loading(id, intent));
        if self.in_flight.is_some() {
            return None;
        }
        self.in_flight = Some(id);
        Some(id)
    }

    pub(super) fn receive(&mut self, id: ReferenceId) -> Reply {
        if self.in_flight != Some(id) {
            return Reply::Ignore;
        }
        self.in_flight = None;
        match self.panel {
            Panel::Loading(target, intent) if target == id => Reply::Open(intent),
            Panel::Loading(target, _) => {
                self.in_flight = Some(target);
                Reply::Fetch(target)
            }
            _ => Reply::Ignore,
        }
    }

    pub(super) fn failed(&mut self) {
        self.in_flight = None;
        self.show(Panel::Failed);
    }

    // A background refresh supersedes replies for the old generation, not
    // the user's request to edit a particular work.
    pub(super) fn refresh(&mut self, selected: Option<ReferenceId>, edited: Option<ReferenceId>) {
        self.in_flight = None;
        if self.editing() && edited.is_some() {
            return;
        }
        let Some(id) = selected.or(edited) else {
            self.show(Panel::Registration);
            return;
        };
        let intent = match self.pending() {
            Some((target, Intent::Edit)) if selected == Some(target) && edited.is_none() => {
                Intent::Edit
            }
            _ => Intent::Preview,
        };
        self.show(Panel::Loading(id, intent));
    }

    pub(super) fn pending(&self) -> Option<(ReferenceId, Intent)> {
        match self.panel {
            Panel::Loading(id, intent) => Some((id, intent)),
            _ => None,
        }
    }

    pub(super) fn edit_visible(&self, trash: bool, narrow: bool, show_editor: bool) -> bool {
        self.editing() && !trash && (!narrow || show_editor)
    }

    pub(super) fn editing(&self) -> bool {
        matches!(self.panel, Panel::Editing)
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) enum Section {
    Basic,
    Authors,
    Source,
    Publication,
    Identifiers,
    Abstract,
    Contributors,
    Subjects,
    Dates,
    Notes,
    Other,
}

impl Section {
    pub(super) const ALL: [Self; 11] = [
        Self::Basic,
        Self::Authors,
        Self::Source,
        Self::Publication,
        Self::Identifiers,
        Self::Abstract,
        Self::Contributors,
        Self::Subjects,
        Self::Dates,
        Self::Notes,
        Self::Other,
    ];

    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Basic => "section-basic",
            Self::Authors => "author",
            Self::Source => "section-source",
            Self::Publication => "section-publication",
            Self::Identifiers => "section-ids",
            Self::Abstract => "abstract",
            Self::Contributors => "section-contributors",
            Self::Subjects => "section-subjects",
            Self::Dates => "section-dates",
            Self::Notes => "section-notes",
            Self::Other => "section-other",
        }
    }

    pub(super) fn metadata(key: &str) -> Self {
        match key {
            "volume"
            | "issue"
            | "pages"
            | "part"
            | "supplement"
            | "start-page"
            | "article-number"
            | "journal-abbreviation"
            | "publisher"
            | "edition"
            | "place"
            | "series"
            | "section"
            | "chapter"
            | "language"
            | "publication-type"
            | "publication-status"
            | "conference-name"
            | "conference-location"
            | "university"
            | "institution"
            | "degree"
            | "repository"
            | "version" => Self::Publication,
            "issn" | "isbn" | "orcid-id" | "accession-number" | "identifier" | "url" | "pii"
            | "nlm-id" | "pmcid" | "nihmsid" | "report-number" | "document-number"
            | "call-number" | "database-name" | "database-provider" => Self::Identifiers,
            "orcid"
            | "author-id"
            | "author-abbreviation"
            | "affiliation"
            | "role"
            | "editor"
            | "translator"
            | "translated-author"
            | "series-editor"
            | "advisor"
            | "investigator" => Self::Contributors,
            "keyword" | "mesh" | "substance" | "label" => Self::Subjects,
            "publication-history" => Self::Dates,
            _ if key.ends_with("-date") => Self::Dates,
            "copyright"
            | "rights"
            | "notes"
            | "research-notes"
            | "legal-note"
            | "grant"
            | "grant-number"
            | "conflict-of-interest" => Self::Notes,
            _ => Self::Other,
        }
    }
}

pub(super) struct Preview {
    pub(super) id: ReferenceId,
    pub(super) rows: Vec<Value>,
    pub(super) collapsed: HashSet<Section>,
}

impl Preview {
    pub(super) fn toggle_all(&mut self) {
        if self.collapsed.is_empty() {
            self.collapsed.extend(
                self.rows
                    .iter()
                    .map(|row| row.section)
                    .filter(|section| *section != Section::Basic),
            );
        } else {
            self.collapsed.clear();
        }
    }

    pub(super) fn new(saved: &Reference) -> Self {
        let rows = preview_rows(saved);
        let mut collapsed = HashSet::new();
        for group in [Section::Authors, Section::Contributors, Section::Subjects] {
            if rows.iter().filter(|row| row.section == group).count() > 5 {
                collapsed.insert(group);
            }
        }
        Self {
            id: saved.id,
            rows,
            collapsed,
        }
    }
}

pub(super) struct Value {
    pub(super) section: Section,
    pub(super) name: String,
    pub(super) value: String,
}

/// Format a saved author consistently in library and manuscript previews.
pub(crate) fn author_name(author: &Author) -> String {
    match author {
        Author::Person { family, given } => [family.as_str(), given.as_str()]
            .into_iter()
            .filter(|s| !s.trim().is_empty())
            .collect::<Vec<_>>()
            .join(", "),
        Author::Organization(group) => group.clone(),
    }
}

fn preview_rows(saved: &Reference) -> Vec<Value> {
    let work = &saved.bibliography;
    let mut rows = Vec::new();
    let mut add = |section, name: &str, value: &str| {
        if !value.trim().is_empty() {
            rows.push(Value {
                section,
                name: name.into(),
                value: value.into(),
            });
        }
    };
    add(Section::Basic, label("title"), &work.title);
    add(
        Section::Basic,
        label("type"),
        crate::i18n::kind_name(work.kind),
    );
    let key = &saved.citation_key;
    add(Section::Basic, label("key"), key.as_str());
    if key.label() != key.as_str() {
        add(Section::Basic, label("key-required"), key.label());
    }
    if let Some(id) = key.public_id() {
        add(Section::Basic, label("quarto-alias"), id);
    }
    if let Some(year) = work.year {
        add(Section::Basic, label("year"), &year.to_string());
    }
    for (i, author) in work.authors.iter().enumerate() {
        add(Section::Authors, &(i + 1).to_string(), &author_name(author));
    }
    for (group, name, value) in [
        (Section::Publication, "container", &work.container_title),
        (Section::Identifiers, "DOI", &work.doi),
        (Section::Identifiers, "PMID", &work.pmid),
        (Section::Abstract, "abstract", &work.abstract_text),
    ] {
        if let Some(value) = value {
            add(group, label(name), value);
        }
    }
    for field in &work.metadata {
        let mut name = crate::i18n::field_name(&field.name).to_owned();
        if let Some(index) = field.author {
            name.push_str(&format!(
                " / {} {}",
                label("author"),
                index.saturating_add(1)
            ));
            if let Some(author) = work.authors.get(index) {
                name.push_str(&format!("  {}", author_name(author)));
            }
        }
        add(Section::metadata(&field.name), &name, &field.value);
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use reference_domain::{Bibliography, CitationKey, MetadataField, ReferenceKind};

    #[test]
    fn edit_shortcuts_resume_only_the_matching_draft_and_keep_composition_intact() {
        let a = ReferenceId(1);
        let b = ReferenceId(2);
        assert_eq!(edit_request(a, None, false), EditRequest::Open);
        assert_eq!(edit_request(a, Some(a), false), EditRequest::Resume);
        assert_eq!(
            edit_request(b, Some(a), false),
            EditRequest::Blocked("feedback-edit-pending")
        );
        for target in [a, b] {
            assert_eq!(
                edit_request(target, Some(a), true),
                EditRequest::Blocked("feedback-edit-composing")
            );
        }
        assert_eq!(
            edit_request(b, None, true),
            EditRequest::Blocked("feedback-edit-composing")
        );
        for key in ["feedback-edit-pending", "feedback-edit-composing"] {
            let [ja, en] = crate::i18n::translations(key);
            assert_ne!(ja, en);
            assert_ne!(ja, key);
            assert_ne!(en, key);
        }
    }

    #[test]
    fn fast_selection_coalesces_reads_and_never_opens_an_outdated_record() {
        let mut panel = Inspector::default();
        let first = ReferenceId(1);
        let last = ReferenceId(3);
        assert_eq!(panel.request(first, Intent::Preview), Some(first));
        assert_eq!(panel.request(ReferenceId(2), Intent::Preview), None);
        assert_eq!(panel.request(last, Intent::Preview), None);
        assert_eq!(panel.receive(first), Reply::Fetch(last));
        assert_eq!(panel.request(last, Intent::Edit), None);
        assert_eq!(panel.receive(last), Reply::Open(Intent::Edit));
        assert_eq!(panel.receive(first), Reply::Ignore);
    }

    #[test]
    fn attachments_follow_the_displayed_record_only_after_its_details_arrive() {
        let edit = Some(ReferenceId(3));
        assert_eq!(Panel::Editing.attachment_target(edit), edit);
        assert_eq!(Panel::Registration.attachment_target(edit), None);
        assert_eq!(Panel::Failed.attachment_target(edit), None);
        assert_eq!(
            Panel::Loading(ReferenceId(1), Intent::Preview).attachment_target(edit),
            None
        );
        let preview = Preview {
            id: ReferenceId(1),
            rows: vec![],
            collapsed: HashSet::new(),
        };
        assert_eq!(
            Panel::Preview(preview).attachment_target(edit),
            Some(ReferenceId(1))
        );
    }

    #[test]
    fn refresh_preserves_the_pencil_request_but_never_retargets_it() {
        let mut panel = Inspector::default();
        let first = ReferenceId(7);
        let second = ReferenceId(12);
        panel.request(first, Intent::Edit);
        panel.refresh(Some(first), None);
        assert_eq!(panel.pending(), Some((first, Intent::Edit)));
        assert_eq!(panel.request(first, Intent::Edit), Some(first));
        panel.refresh(Some(second), None);
        assert_eq!(panel.pending(), Some((second, Intent::Preview)));
        panel.refresh(None, None);
        assert!(matches!(panel.panel, Panel::Registration));
    }

    #[test]
    fn filtered_edit_uses_its_own_attachment_target_and_reads_a_fresh_preview() {
        let id = ReferenceId(8);
        let mut panel = Inspector::default();
        panel.show(Panel::Editing);
        panel.refresh(None, Some(id));
        assert_eq!(panel.panel.attachment_target(Some(id)), Some(id));
        assert!(panel.editing());
        assert_eq!(panel.request(id, Intent::Preview), Some(id));
        panel.refresh(None, Some(id));
        assert_eq!(panel.pending(), Some((id, Intent::Preview)));
        assert_eq!(panel.request(id, Intent::Preview), Some(id));
        assert_eq!(panel.receive(id), Reply::Open(Intent::Preview));
    }

    #[test]
    fn hidden_edits_never_receive_cancel_or_save_shortcuts() {
        let mut panel = Inspector::default();
        panel.show(Panel::Editing);
        assert!(!panel.edit_visible(true, false, true));
        assert!(!panel.edit_visible(false, true, false));
        assert!(panel.edit_visible(false, true, true));
        assert!(panel.edit_visible(false, false, false));
        panel.request(ReferenceId(3), Intent::Preview);
        assert!(!panel.edit_visible(false, false, true));
    }

    #[test]
    fn returning_to_registration_prevents_a_late_preview() {
        let mut panel = Inspector::default();
        let id = ReferenceId(8);
        panel.request(id, Intent::Edit);
        panel.show(Panel::Registration);
        assert_eq!(panel.receive(id), Reply::Ignore);
        assert!(matches!(panel.panel, Panel::Registration));
    }

    #[test]
    fn long_sections_fold_independently_and_basic_fields_stay_visible() -> Result<(), &'static str>
    {
        let work = Reference {
            id: ReferenceId(19),
            citation_key: CitationKey::new("group").ok_or("key")?,
            bibliography: Bibliography {
                kind: ReferenceKind::Report,
                title: "Team report".into(),
                year: None,
                authors: (1..=15)
                    .map(|i| Author::Organization(format!("Team {i}")))
                    .collect(),
                container_title: None,
                doi: None,
                pmid: None,
                abstract_text: Some("Summary".into()),
                metadata: (0..15)
                    .map(|i| MetadataField {
                        name: "affiliation".into(),
                        value: "Lab".into(),
                        author: Some(i),
                    })
                    .collect(),
            },
        };
        let mut preview = Preview::new(&work);
        assert_eq!(
            preview.collapsed,
            HashSet::from([Section::Authors, Section::Contributors])
        );
        preview.toggle_all();
        assert!(preview.collapsed.is_empty());
        preview.toggle_all();
        assert_eq!(
            preview.collapsed,
            HashSet::from([Section::Authors, Section::Abstract, Section::Contributors])
        );
        assert_eq!(preview.rows.len(), 34);
        Ok(())
    }

    #[test]
    fn preview_omits_blanks_but_keeps_repeats_author_links_and_unknown_fields()
    -> Result<(), &'static str> {
        let field = |name: &str, value: &str, author| MetadataField {
            name: name.into(),
            value: value.into(),
            author,
        };
        let mut saved = Reference {
            id: ReferenceId(12),
            citation_key: CitationKey::new("K2024").ok_or("key")?,
            bibliography: Bibliography {
                title: "Test".into(),
                year: None,
                kind: ReferenceKind::Chapter,
                authors: vec![
                    Author::Person {
                        family: "Doe".into(),
                        given: "Jo".into(),
                    },
                    Author::Organization("Lab".into()),
                ],
                doi: None,
                pmid: Some("  ".into()),
                container_title: None,
                abstract_text: Some("Line 1\nLine 2".into()),
                metadata: vec![
                    field("keyword", "one", None),
                    field("keyword", "two", None),
                    field("affiliation", "Research", Some(1)),
                    field("X-Extra", "raw", None),
                    field("notes", "\n ", None),
                ],
            },
        };
        let rows = preview_rows(&saved);
        let values: Vec<_> = rows.iter().map(|r| r.value.as_str()).collect();
        assert_eq!(values.len(), 10);
        for value in [
            "Test",
            "K2024",
            "Doe, Jo",
            "Lab",
            "Line 1\nLine 2",
            "one",
            "two",
            "raw",
        ] {
            assert!(values.contains(&value));
        }
        assert!(rows.iter().any(|r| r.name == "X-Extra" && r.value == "raw"));
        assert!(
            rows.iter()
                .any(|r| r.name.contains("Lab") && r.value == "Research")
        );
        let original = "\u{5c71}\u{7530}2024";
        saved.citation_key = CitationKey::new(original).ok_or("key")?.with_token([0; 16]);
        let rows = preview_rows(&saved);
        assert!(rows.iter().any(|r| r.value == original));
        assert!(rows.iter().any(|r| r.name == label("quarto-alias")
            && r.value == reference_domain::citation_id([0; 16])));
        Ok(())
    }
}
