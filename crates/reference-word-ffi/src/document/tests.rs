use super::*;

#[test]
fn citation_code_guard_rejects_grouped_and_locators() -> Result<(), Blocked> {
    assert_eq!(citation_tag(r#" CITATION SCR1 \l 1033 "#)?, "SCR1");
    assert_eq!(citation_tag(r#" CITATION "SCR1" \* MERGEFORMAT "#)?, "SCR1");
    for value in [
        r"CITATION SCR1 \m Other",
        r"CITATION SCR1 \p 10",
        "CITATION",
        "CITATION x y",
        "ADDIN EN.CITE",
    ] {
        assert_eq!(citation_tag(value), Err(Blocked::UnsupportedFields));
    }
    Ok(())
}

#[test]
fn correction_changes_only_the_tag_not_the_switches() -> Result<(), Blocked> {
    let code = r#" CiTation   "SCR1"  \l 1041 \* MERGEFORMAT "#;
    assert_eq!(
        replace_tag(code, "SCR1", "SCR1_2")?,
        r#" CiTation   "SCR1_2"  \l 1041 \* MERGEFORMAT "#
    );
    assert_eq!(
        replace_tag(code, "SCR2", "SCR1_2"),
        Err(Blocked::DocumentChanged)
    );
    assert_eq!(
        replace_tag(code, "SCR1", r"BAD \m EXTRA"),
        Err(Blocked::UnsupportedFields)
    );
    Ok(())
}

#[test]
fn foreign_or_unclassified_fields_are_not_updated() {
    for (kind, code, reason) in [
        (81, "ADDIN EN.CITE.DATA", Blocked::Cwyw),
        (81, " ADDIN EN.REFLIST ", Blocked::Cwyw),
        (81, "ADDIN ZOTERO_BIBL", Blocked::OtherBibliography),
        (81, "ADDIN CSL_CITATION", Blocked::OtherBibliography),
        (96, "CITATION a", Blocked::UnsupportedFields),
        (97, "BIBLIOGRAPHY", Blocked::UnsupportedFields),
        (12, "UNKNOWN", Blocked::UnsupportedFields),
    ] {
        assert_eq!(classify(kind, code, false), Err(reason));
    }
    assert_eq!(classify(33, " PAGE ", false), Ok(Field::Unrelated));
    assert_eq!(
        classify(97, r" BIBLIOGRAPHY \l 1041 ", true),
        Ok(Field::Bibliography)
    );
}

// Simulate two sections with a header story continued by NextStoryRange.
// No unlisted read or write is accepted.
#[derive(Default)]
struct Sheet {
    live: std::rc::Rc<Cell<bool>>,
    reason: Cell<&'static str>,
    sources: std::cell::RefCell<Vec<String>>,
    fields: std::cell::RefCell<Vec<String>>,
    updates: std::cell::RefCell<Vec<usize>>,
}

#[derive(Clone)]
struct Fake {
    kind: &'static str,
    sheet: std::rc::Rc<Sheet>,
    index: usize,
}

impl Fake {
    fn app() -> Self {
        Self {
            kind: "app",
            sheet: std::rc::Rc::new(Sheet {
                live: std::rc::Rc::new(Cell::new(true)),
                ..Sheet::default()
            }),
            index: 0,
        }
    }
    fn at(&self, key: &'static str) -> Self {
        Self {
            kind: key,
            ..self.clone()
        }
    }
}
impl Properties for Fake {
    fn child(&self, key: &'static str) -> Result<Self, Failure> {
        match (self.kind, key, self.sheet.reason.get()) {
            ("ActiveDocument", "Fields", "disconnect-during-fields")
            | ("code", "Document", "disconnect-before-update") => self.sheet.live.set(false),
            _ => (),
        }
        Ok(self.at(match (self.kind, key) {
            (
                "app",
                "ProtectedViewWindows"
                | "Documents"
                | "ActiveDocument"
                | "Selection"
                | "ActiveWindow",
            ) => key,
            ("Selection" | "ActiveWindow", "Document") => "ActiveDocument",
            ("Selection", "Range") => "cursor",
            (
                "ActiveDocument",
                "StoryRanges" | "ContentControls" | "Bibliography" | "Fields" | "Revisions",
            ) => key,
            ("Bibliography", "Sources") => key,
            ("body" | "header" | "next", "Fields" | "Revisions" | "ContentControls") => {
                if self.kind != "body" && key == "Fields" {
                    "other_fields"
                } else if self.kind == "next" && key == "Revisions" {
                    "tail_changes"
                } else {
                    key
                }
            }
            ("field", "Code") => "code",
            ("phantom", "Code") => "phantom-code",
            ("field", "Result") => "result",
            ("code" | "result", "Fields") => "nested",
            ("code", "Document") => "ActiveDocument",
            _ => return Err(Failure::InvalidValue),
        }))
    }
    fn integer(&self, key: &'static str) -> Result<i32, Failure> {
        Ok(match (self.kind, key) {
            ("ProtectedViewWindows", "Count") => {
                i32::from(self.sheet.reason.get() == "protected-view")
            }
            ("Documents", "Count") => 1,
            ("StoryRanges", "Count") => 2,
            ("Fields", "Count") => self.sheet.fields.borrow().len() as i32,
            ("Sources", "Count") => self.sheet.sources.borrow().len() as i32,
            ("ContentControls", "Count") => i32::from(self.sheet.reason.get() == "wrapped"),
            ("other_fields" | "nested" | "Revisions", "Count") => 0,
            ("code", "Start") => 6 + self.index as i32 * 10,
            ("code", "StoryType") => 1,
            ("tail_changes", "Count") => i32::from(self.sheet.reason.get() == "revision"),
            ("body" | "Selection" | "cursor", "StoryType") => 1,
            ("header" | "next", "StoryType") => 7,
            ("body" | "header" | "next", "Start") => 0,
            ("body" | "header" | "next", "End") => 100,
            ("Selection" | "cursor", "Start" | "End") => {
                5 + self.sheet.fields.borrow().len() as i32 * 10
            }
            ("Selection", "Type") => 1,
            ("ActiveDocument", "ProtectionType") => -1,
            ("phantom", "Type") => BIBLIOGRAPHY,
            ("field", "Type") => {
                if self.sheet.fields.borrow()[self.index].contains("CITATION") {
                    CITATION
                } else {
                    BIBLIOGRAPHY
                }
            }
            _ => return Err(Failure::InvalidValue),
        })
    }
    fn flag(&self, key: &'static str) -> Result<bool, Failure> {
        match (self.kind, key) {
            ("ActiveDocument", "ReadOnly" | "TrackRevisions") | ("field", "Locked") => Ok(false),
            ("source", "Cited") => {
                let source = xml::parse_source(&self.sheet.sources.borrow()[self.index])
                    .map_err(|_| Failure::InvalidValue)?;
                Ok(self.sheet.fields.borrow().iter().any(|code| {
                    citation_tag(code).is_ok_and(|tag| tag.eq_ignore_ascii_case(&source.tag))
                }))
            }
            _ => Err(Failure::InvalidValue),
        }
    }
    fn name(&self) -> Result<String, Failure> {
        Ok("example.docx".into())
    }
    fn same_instance(&self, other: &Self) -> Result<(), Failure> {
        if self.kind != other.kind
            || (self.kind == "ActiveWindow" && self.sheet.reason.get() == "switched")
            || (self.kind == "field" && self.sheet.reason.get() == "replaced")
        {
            return Err(Failure::Changed);
        }
        Ok(())
    }
}

impl Automation for Fake {
    fn text(&self, key: &'static str) -> Result<String, Failure> {
        match (self.kind, key) {
            ("body" | "header" | "next", "Text") => Ok(if self.sheet.reason.get() == "changed" {
                "changed"
            } else {
                "hello"
            }
            .into()),
            ("phantom-code", "Text") => Ok(" BIBLIOGRAPHY ".into()),
            ("code", "Text") => Ok(self.sheet.fields.borrow()[self.index].clone()),
            ("Bibliography", "BibliographyStyle") => Ok(if self.sheet.reason.get() == "style" {
                "APA"
            } else {
                "Chicago"
            }
            .into()),
            ("source", "XML") => Ok(self.sheet.sources.borrow()[self.index].clone()),
            _ => Err(Failure::InvalidValue),
        }
    }
    fn item(&self, index: u32) -> Result<Self, Failure> {
        Ok(Self {
            kind: match self.kind {
                "Fields" => "field",
                "Sources" => "source",
                _ => return Err(Failure::InvalidValue),
            },
            index: index as usize - 1,
            ..self.clone()
        })
    }
    fn stories(&self) -> Result<Vec<Self>, Failure> {
        Ok(vec![self.at("body"), self.at("header")])
    }
    fn next_story(&self) -> Result<Option<Self>, Failure> {
        Ok((self.kind == "header").then(|| self.at("next")))
    }
    fn inside(&self, info: i32) -> Result<bool, Failure> {
        Ok(info == 43 && self.sheet.reason.get() == "inside")
    }
    fn add_source(&self, xml: &str, live: &Cell<bool>) -> Result<(), Failure> {
        assert!(live.get());
        assert_eq!(self.kind, "Sources");
        self.sheet.sources.borrow_mut().push(xml.to_string());
        if self.sheet.reason.get() == "disconnect-during-add" {
            self.sheet.live.set(false);
        }
        Ok(())
    }
    fn add_field(
        &self,
        range: &Self,
        kind: i32,
        text: &str,
        live: &Cell<bool>,
    ) -> Result<Self, Failure> {
        assert!(live.get());
        assert_eq!((self.kind, range.kind), ("Fields", "cursor"));
        let code = match kind {
            CITATION => format!(r" CITATION {text} \l 1041 "),
            BIBLIOGRAPHY => " BIBLIOGRAPHY ".into(),
            _ => return Err(Failure::InvalidValue),
        };
        let mut fields = self.sheet.fields.borrow_mut();
        if self.sheet.reason.get() != "no-op" {
            fields.push(code);
        } else {
            return Ok(self.at("phantom"));
        }
        Ok(Self {
            kind: "field",
            index: fields.len() - 1,
            ..self.clone()
        })
    }
    fn update(&self, live: &Cell<bool>) -> Result<(), Failure> {
        assert!(live.get());
        assert_eq!(self.kind, "field");
        self.sheet.updates.borrow_mut().push(self.index);
        match self.sheet.reason.get() {
            "switch-during-update" => self.sheet.reason.set("switched"),
            "replace-during-update" => self.sheet.reason.set("replaced"),
            "protected-during-update" => self.sheet.reason.set("protected-view"),
            "edit-during-update" => {
                self.sheet.fields.borrow_mut()[self.index] = r" BIBLIOGRAPHY \l 1033 ".to_owned()
            }
            _ => (),
        }
        Ok(())
    }
    fn set_text(&self, text: &str, live: &Cell<bool>) -> Result<(), Failure> {
        assert!(live.get());
        assert_eq!(self.kind, "code");
        self.sheet.fields.borrow_mut()[self.index] = text.into();
        if self.sheet.reason.get() == "disconnect-after-code" {
            self.sheet.live.set(false);
        }
        Ok(())
    }
}

#[test]
fn follow_all_stories_and_reject_mutation_after_preview() -> Result<(), Blocked> {
    let app = Fake::app();
    let target = Target::open(app.clone())?;
    assert_eq!(target.name(), "example.docx");
    let step = Step::AddBibliography { at: 5 };
    assert_eq!(target.apply(&step, None), Err(Blocked::DocumentChanged));
    let _before = target.snapshot()?;
    app.sheet.reason.set("changed");
    assert_eq!(target.apply(&step, None), Err(Blocked::DocumentChanged));
    app.sheet.reason.set("switched");
    assert_eq!(target.snapshot(), Err(Blocked::DocumentChanged));
    app.sheet.reason.set("revision");
    assert_eq!(
        target.snapshot()?.check_access(),
        Err(Blocked::TrackedChanges)
    );
    assert_eq!(app.sheet.fields.borrow().len(), 0);
    app.sheet.reason.set("");
    target.snapshot()?;
    target.apply(&step, None)?;
    assert_eq!(app.sheet.fields.borrow().len(), 1);
    Ok(())
}

#[test]
fn missing_and_unknown_bindings_never_trigger_writes() -> Result<(), Blocked> {
    let app = Fake::app();
    let target = Target::open(app.clone())?;
    target.snapshot()?;
    assert_eq!(target.source_xml("SCR1"), Err(Blocked::MissingSource));
    assert!(target.retarget("SCR1", "SCR2").is_err());
    assert_eq!(app.sheet.fields.borrow().len(), 0);
    Ok(())
}

fn fixture(id: i64, tag: &str, prior: &str, title: &str) -> Result<(Step, String), Blocked> {
    let empty = "0".repeat(64);
    let raw = format!(
        r#"<b:Source xmlns:b="http://schemas.openxmlformats.org/officeDocument/2006/bibliography"><b:Tag>{tag}</b:Tag><b:SourceType>Book</b:SourceType><b:Title>{title}</b:Title><b:Comments>Scrinium:1:0123456789abcdef0123456789abcdef:{id}:{empty}:{tag}:{prior}</b:Comments></b:Source>"#
    );
    let xml = raw.replace(&empty, &xml::parse_source(&raw)?.fingerprint);
    let record = xml::parse_source(&xml)?
        .managed
        .ok_or(Blocked::MissingSource)?;
    Ok((
        Step::AddSource {
            tag: tag.into(),
            record,
        },
        xml,
    ))
}

#[test]
fn native_source_and_field_sequence_includes_corrections_in_reverse_order() -> Result<(), Blocked> {
    let app = Fake::app();
    let target = Target::open(app.clone())?;
    for (id, tag) in [(1, "SCR1"), (2, "SCR2"), (1, "SCR1")] {
        let model = target.snapshot()?;
        if model.sources.len() < id as usize {
            let (step, xml) = fixture(id, tag, "", tag)?;
            target.apply(&step, Some(&xml))?;
        }
        target.apply(
            &Step::InsertCitation {
                at: model.start,
                tag: tag.into(),
            },
            None,
        )?;
    }
    let before = target.snapshot()?;
    assert_eq!((before.sources.len(), before.citations.len()), (2, 3));
    target.apply(&Step::AddBibliography { at: before.start }, None)?;
    target.snapshot()?;
    assert!(
        target
            .source_xml("SCR1")?
            .contains("<b:Title>SCR1</b:Title>")
    );
    let (step, xml) = fixture(1, "SCR1_2", "SCR1", "Changed")?;
    target.apply(&step, Some(&xml))?;
    target.retarget("SCR1", "SCR1_2")?;
    target.apply(&Step::UpdateBibliography, None)?;
    let after = target.snapshot()?;
    assert_eq!(after.sources.len(), 3);
    assert!(after.sources[0].managed.is_none());
    assert_eq!(
        after.citations,
        [
            (5, "SCR1_2".into()),
            (15, "SCR2".into()),
            (25, "SCR1_2".into())
        ]
    );
    assert_eq!(after.bibliographies, 1);
    assert_eq!(*app.sheet.updates.borrow(), [2, 0, 3]);
    Ok(())
}

#[test]
fn invalid_supersession_cannot_leave_an_unreachable_record() -> Result<(), Blocked> {
    let app = Fake::app();
    let target = Target::open(app.clone())?;
    target.snapshot()?;
    let (step, xml) = fixture(1, "SCR1_2", "missing", "Changed")?;
    assert!(target.apply(&step, Some(&xml)).is_err());
    assert!(app.sheet.sources.borrow().is_empty());
    Ok(())
}

#[test]
fn style_and_citation_context_are_part_of_the_write_guard() -> Result<(), Blocked> {
    let app = Fake::app();
    let target = Target::open(app.clone())?;
    let model = target.snapshot()?;
    app.sheet.reason.set("style");
    assert_eq!(
        target.apply(&Step::AddBibliography { at: model.start }, None),
        Err(Blocked::DocumentChanged)
    );
    app.sheet.reason.set("inside");
    assert_eq!(target.snapshot(), Err(Blocked::UnsupportedFields));
    assert!(app.sheet.fields.borrow().is_empty());
    Ok(())
}

#[test]
fn a_field_object_without_a_persisted_field_does_not_complete_the_step() -> Result<(), Blocked> {
    let app = Fake::app();
    let target = Target::open(app.clone())?;
    let model = target.snapshot()?;
    app.sheet.reason.set("no-op");
    assert_eq!(
        target.apply(&Step::AddBibliography { at: model.start }, None),
        Err(Blocked::DocumentChanged)
    );
    Ok(())
}

use crate::execute::{Action, Interrupted, commit, differences};
use reference_word::{Session, protocol::Work};

fn work(id: i64, title: &str) -> Result<Work, Blocked> {
    use reference_domain::{Bibliography, CitationKey, Reference, ReferenceId, ReferenceKind};
    let reference = Reference {
        id: ReferenceId(id),
        citation_key: CitationKey::new("book").ok_or(Blocked::MissingSource)?,
        bibliography: Bibliography {
            kind: ReferenceKind::Book,
            title: title.into(),
            authors: vec![],
            year: None,
            container_title: None,
            doi: None,
            pmid: None,
            abstract_text: None,
            metadata: vec![],
        },
    };
    Work::new("0123456789abcdef0123456789abcdef", &reference).map_err(|_| Blocked::MissingSource)
}

#[test]
fn at05_commit_reuses_records_and_previews_before_retargeting() -> Result<(), Interrupted> {
    let app = Fake::app();
    let target = Target::open(app.clone())?;
    let mut session = Session::default();
    let a = work(1, "A")?;
    let b = work(2, "B")?;
    for (id, action) in [
        (1, Action::Insert(a.clone())),
        (2, Action::Insert(b)),
        (3, Action::Insert(a.clone())),
        (4, Action::Bibliography),
        (5, Action::Refresh),
        (6, Action::Refresh),
    ] {
        commit(&mut session, id, &target, &target.snapshot()?, action)?;
    }
    let before = target.snapshot()?;
    let changed = work(1, "Corrected")?;
    assert_eq!(
        differences(&target, &before, &changed)?,
        "Title: A -> Corrected"
    );
    assert_eq!(differences(&target, &before, &a)?, "");
    assert_eq!(
        differences(&target, &before, &work(3, "Missing")?),
        Err(Blocked::MissingSource)
    );
    assert_eq!(target.snapshot()?, before);
    commit(
        &mut session,
        7,
        &target,
        &before,
        Action::Correct(changed.clone()),
    )?;
    let after = target.snapshot()?;
    assert_eq!(*app.sheet.updates.borrow(), [3, 3, 2, 0, 3]);
    assert_eq!(after.sources.len(), 3);
    assert_eq!(after.citations.len(), 3);
    assert_eq!(after.citations[0].1, after.citations[2].1);
    assert_ne!(after.citations[0].1, before.citations[0].1);
    assert_eq!(after.citations[1], before.citations[1]);
    assert_eq!(differences(&target, &after, &changed)?, "");
    Ok(())
}

#[test]
fn at06_stale_reads_do_not_block_but_an_ambiguous_write_does() -> Result<(), Interrupted> {
    let app = Fake::app();
    let target = Target::open(app.clone())?;
    let mut session = Session::default();
    let before = target.snapshot()?;
    app.sheet.reason.set("changed");
    assert_eq!(
        commit(
            &mut session,
            1,
            &target,
            &before,
            Action::Insert(work(1, "A")?)
        ),
        Err(Interrupted {
            cause: Blocked::DocumentChanged,
            progress: None
        })
    );
    assert!(app.sheet.sources.borrow().is_empty());
    app.sheet.reason.set("no-op");
    let failure = commit(
        &mut session,
        2,
        &target,
        &before,
        Action::Insert(work(1, "A")?),
    );
    assert_eq!(failure.err().and_then(|e| e.progress), Some((1, 2)));
    assert_eq!(app.sheet.sources.borrow().len(), 1);
    app.sheet.reason.set("");
    let partial = target.snapshot()?;
    assert_eq!(
        commit(
            &mut session,
            3,
            &target,
            &partial,
            Action::Insert(work(1, "A")?)
        ),
        Err(Interrupted {
            cause: Blocked::Reconcile(2),
            progress: None
        })
    );
    assert!(app.sheet.fields.borrow().is_empty());
    session.confirm(2)?;
    commit(
        &mut session,
        4,
        &target,
        &partial,
        Action::Insert(work(1, "A")?),
    )?;
    assert_eq!(app.sheet.sources.borrow().len(), 1);
    assert_eq!(app.sheet.fields.borrow().len(), 1);
    Ok(())
}

#[test]
fn uncited_or_duplicate_bindings_never_enter_correction_mode() -> Result<(), Interrupted> {
    let app = Fake::app();
    let target = Target::open(app.clone())?;
    let a = work(1, "A")?;
    let b = work(1, "B")?;
    app.sheet
        .sources
        .borrow_mut()
        .push(a.source_xml("SCR1", None)?);
    let before = target.snapshot()?;
    assert_eq!(
        differences(&target, &before, &b),
        Err(Blocked::MissingSource)
    );
    let mut session = Session::default();
    assert_eq!(
        commit(
            &mut session,
            1,
            &target,
            &before,
            Action::Correct(b.clone())
        ),
        Err(Interrupted {
            cause: Blocked::MissingSource,
            progress: None
        })
    );
    commit(&mut session, 2, &target, &before, Action::Insert(a.clone()))?;
    app.sheet
        .sources
        .borrow_mut()
        .push(a.source_xml("SCR1_2", None)?);
    assert_eq!(
        differences(&target, &target.snapshot()?, &b),
        Err(Blocked::AmbiguousSource)
    );
    Ok(())
}

#[test]
fn a_manual_tag_collision_prevents_an_ambiguous_diff() -> Result<(), Interrupted> {
    let app = Fake::app();
    let target = Target::open(app.clone())?;
    let before = target.snapshot()?;
    let mut session = Session::default();
    commit(
        &mut session,
        1,
        &target,
        &before,
        Action::Insert(work(1, "A")?),
    )?;
    app.sheet.sources.borrow_mut().push(
        r#"<b:Source xmlns:b="http://schemas.openxmlformats.org/officeDocument/2006/bibliography"><b:Tag>scr1</b:Tag></b:Source>"#.into()
    );
    assert_eq!(
        differences(&target, &target.snapshot()?, &work(1, "B")?),
        Err(Blocked::AmbiguousSource)
    );
    Ok(())
}

#[test]
fn any_protected_view_blocks_even_with_an_editable_document() -> Result<(), Blocked> {
    let app = Fake::app();
    app.sheet.reason.set("protected-view");
    assert_eq!(Target::open(app.clone()).err(), Some(Blocked::Protected));
    app.sheet.reason.set("");
    let target = Target::open(app.clone())?;
    target.snapshot()?;
    app.sheet.reason.set("protected-view");
    assert_eq!(
        target.apply(&Step::AddBibliography { at: 5 }, None),
        Err(Blocked::Protected)
    );
    assert_eq!(target.snapshot(), Err(Blocked::Protected));
    assert!(app.sheet.fields.borrow().is_empty());
    Ok(())
}

#[test]
fn a_window_or_field_change_during_refresh_requires_reconciliation() -> Result<(), Interrupted> {
    for (trigger, cause) in [
        ("switch-during-update", Blocked::DocumentChanged),
        ("replace-during-update", Blocked::DocumentChanged),
        ("edit-during-update", Blocked::DocumentChanged),
        ("protected-during-update", Blocked::Protected),
    ] {
        let app = Fake::app();
        let target = Target::open(app.clone())?;
        let mut session = Session::default();
        commit(
            &mut session,
            1,
            &target,
            &target.snapshot()?,
            Action::Bibliography,
        )?;
        let before = target.snapshot()?;
        app.sheet.reason.set(trigger);
        assert_eq!(
            commit(&mut session, 2, &target, &before, Action::Refresh),
            Err(Interrupted {
                cause,
                progress: Some((0, 1))
            }),
            "{trigger}"
        );
        app.sheet.reason.set("");
        assert_eq!(
            commit(&mut session, 3, &target, &before, Action::Refresh),
            Err(Interrupted {
                cause: Blocked::Reconcile(2),
                progress: None
            })
        );
        assert_eq!(*app.sheet.updates.borrow(), [0]);
    }
    Ok(())
}

#[test]
fn a_native_field_alone_does_not_prove_a_content_control_is_owned() -> Result<(), Blocked> {
    let app = Fake::app();
    app.sheet
        .fields
        .borrow_mut()
        .push(" BIBLIOGRAPHY ".to_string());
    app.sheet.reason.set("wrapped");
    let target = Target::open(app.clone())?;
    assert_eq!(
        target.snapshot()?.check_access(),
        Err(Blocked::UnsupportedFields)
    );
    assert_eq!(
        target.apply(&Step::UpdateBibliography, None),
        Err(Blocked::UnsupportedFields)
    );
    assert!(app.sheet.updates.borrow().is_empty());
    Ok(())
}

#[test]
fn reentrant_disconnect_during_insert_cannot_continue_with_another_write() -> Result<(), Interrupted>
{
    for trigger in ["disconnect-during-add", "disconnect-during-fields"] {
        let app = Fake::app();
        let target = Target::open(app.clone())?.with_liveness(app.sheet.live.clone());
        let mut session = Session::default();
        let before = target.snapshot()?;
        app.sheet.reason.set(trigger);
        let failure = commit(
            &mut session,
            1,
            &target,
            &before,
            Action::Insert(work(1, "A")?),
        );
        assert_eq!(
            failure.err().map(|e| e.cause),
            Some(Blocked::Disconnected),
            "{trigger}"
        );
        assert_eq!(app.sheet.sources.borrow().len(), 1);
        assert!(app.sheet.fields.borrow().is_empty());
        assert_eq!(target.recovery_snapshot(), Err(Blocked::Disconnected));
    }
    Ok(())
}

#[test]
fn a_disconnect_during_last_field_check_suppresses_the_update() -> Result<(), Interrupted> {
    let app = Fake::app();
    let target = Target::open(app.clone())?.with_liveness(app.sheet.live.clone());
    let mut session = Session::default();
    commit(
        &mut session,
        1,
        &target,
        &target.snapshot()?,
        Action::Bibliography,
    )?;
    let before = target.snapshot()?;
    app.sheet.reason.set("disconnect-before-update");
    assert_eq!(
        commit(&mut session, 2, &target, &before, Action::Refresh),
        Err(Interrupted {
            cause: Blocked::Disconnected,
            progress: Some((0, 1))
        })
    );
    assert!(app.sheet.updates.borrow().is_empty());
    Ok(())
}

#[test]
fn an_interrupted_retarget_has_read_only_recovery_counts() -> Result<(), Interrupted> {
    let app = Fake::app();
    let target = Target::open(app.clone())?.with_liveness(app.sheet.live.clone());
    let mut session = Session::default();
    for id in 1..=2 {
        commit(
            &mut session,
            id,
            &target,
            &target.snapshot()?,
            Action::Insert(work(1, "A")?),
        )?;
    }
    let before = target.snapshot()?;
    app.sheet.reason.set("disconnect-after-code");
    assert_eq!(
        commit(
            &mut session,
            3,
            &target,
            &before,
            Action::Correct(work(1, "Changed")?)
        ),
        Err(Interrupted {
            cause: Blocked::Disconnected,
            progress: Some((1, 2))
        })
    );
    assert!(app.sheet.updates.borrow().is_empty());
    assert_eq!(target.recovery_snapshot(), Err(Blocked::Disconnected));

    // A new connection can inspect the partially relinked document only.
    app.sheet.reason.set("");
    let next = Target::open(app.clone())?;
    assert_eq!(next.snapshot(), Err(Blocked::SourceChanged));
    let partial = next.recovery_snapshot()?;
    assert_eq!(
        (
            partial.sources.len(),
            partial.citations.len(),
            partial.bibliographies
        ),
        (2, 2, 0)
    );
    assert_eq!(partial.citations[0], before.citations[0]);
    assert_ne!(partial.citations[1], before.citations[1]);
    assert_eq!(
        next.apply(&Step::AddBibliography { at: partial.start }, None),
        Err(Blocked::DocumentChanged)
    );
    app.sheet.reason.set("switched");
    assert_eq!(next.recovery_snapshot(), Err(Blocked::DocumentChanged));
    Ok(())
}

#[test]
fn recovery_read_disarms_a_previously_checked_write() -> Result<(), Blocked> {
    let app = Fake::app();
    let target = Target::open(app)?;
    let model = target.snapshot()?;
    assert_eq!(target.recovery_snapshot()?, model);
    assert_eq!(
        target.apply(&Step::AddBibliography { at: model.start }, None),
        Err(Blocked::DocumentChanged)
    );
    Ok(())
}
