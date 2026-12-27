use super::*;

#[test]
fn citation_code_guard_accepts_supported_switches_and_rejects_ambiguous_ones() -> Result<(), Blocked>
{
    assert_eq!(
        Citation::parse(r#" CITATION SCR1 \l 1033 "#)?.tags,
        ["SCR1"]
    );
    assert_eq!(
        Citation::parse(r#" CITATION "SCR1" \* MERGEFORMAT "#)?.tags,
        ["SCR1"]
    );
    for value in [
        r"CITATION SCR1 \m SCR1",
        r"CITATION SCR1 \p 10 \p 12",
        "CITATION",
        "CITATION x y",
        "ADDIN EN.CITE",
    ] {
        assert_eq!(Citation::parse(value), Err(Blocked::UnsupportedFields));
    }
    Ok(())
}

#[test]
fn correction_changes_only_the_tag_not_the_switches() -> Result<(), Blocked> {
    let code = r#" CiTation   "SCR1"  \l 1041 \* MERGEFORMAT "#;
    assert_eq!(
        Citation::replace_in(code, "SCR1", "SCR1_2")?,
        r#" CiTation   "SCR1_2"  \l 1041 \* MERGEFORMAT "#
    );
    assert_eq!(
        Citation::replace_in(code, "SCR2", "SCR1_2"),
        Err(Blocked::DocumentChanged)
    );
    assert_eq!(
        Citation::replace_in(code, "SCR1", r"BAD \m EXTRA"),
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
    reported_cited: Cell<Option<bool>>,
    controls: Cell<bool>,
    implicit: Cell<bool>,
    shift: Cell<i32>,
    position: Cell<Option<i32>>,
    live: std::rc::Rc<Cell<bool>>,
    reason: Cell<&'static str>,
    sources: std::cell::RefCell<Vec<String>>,
    fields: std::cell::RefCell<Vec<String>>,
    updates: std::cell::RefCell<Vec<usize>>,
    removals: Cell<usize>,
    rendered_titles: RefCell<Vec<String>>,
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
    // Model the R3 host: the native list includes uncited sources. Keep
    // its cached result independent of Sources until a field is updated.
    fn render_list(&self) {
        let titles = self
            .sheet
            .sources
            .borrow()
            .iter()
            .filter_map(|raw| {
                let item = xml::work(raw).ok()?;
                Some(
                    item.reference(item.record().reference_id)
                        .ok()?
                        .bibliography
                        .title,
                )
            })
            .collect();
        self.sheet.rendered_titles.replace(titles);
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
            ("code", "Document", "move-before-edit") => self.sheet.position.set(Some(22)),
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
            ("ActiveDocument", "Content") => "body",
            ("control", "Range") => "control-range",
            ("control-range", "Fields") => "control-fields",
            (
                "ActiveDocument",
                "StoryRanges" | "ContentControls" | "Bibliography" | "Fields" | "Revisions",
            ) => key,
            ("Bibliography", "Sources") => key,
            ("body" | "header" | "next", "Fields" | "Revisions" | "ContentControls") => {
                if self.kind != "body" && key == "Fields" {
                    "other_fields"
                } else if self.kind != "body" && key == "ContentControls" {
                    "other-controls"
                } else if self.kind == "next" && key == "Revisions" {
                    "tail_changes"
                } else {
                    key
                }
            }
            ("field", "Code") => "code",
            ("returned-field", "Code") => "returned-code",
            ("phantom", "Code") => "phantom-code",
            ("field", "Result") => "result",
            ("code" | "result", "Fields") => "nested",
            ("code" | "result" | "returned-code", "Document") => "ActiveDocument",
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
            ("Fields", "Count") if self.sheet.reason.get() == "delayed-fields" => 0,
            ("Fields", "Count") => self.sheet.fields.borrow().len() as i32,
            ("Sources", "Count") => self.sheet.sources.borrow().len() as i32,
            ("ContentControls", "Count") if self.sheet.controls.get() => {
                self.sheet.fields.borrow().len() as i32
            }
            ("ContentControls", "Count") => i32::from(self.sheet.reason.get() == "wrapped"),
            ("other-controls", "Count") => 0,
            ("control-fields", "Count") => 1,
            ("control-range", "StoryType") => 1,
            ("other_fields" | "nested" | "Revisions", "Count") => 0,
            ("code", "Start") => 6 + self.index as i32 * 10 + self.sheet.shift.get(),
            ("returned-code", "Start") => {
                if self.sheet.reason.get() == "returned-other-position" {
                    26
                } else {
                    6
                }
            }
            ("code", "End") => 9 + self.index as i32 * 10,
            ("result", "Start") => {
                if self.sheet.reason.get() == "ambiguous" {
                    11
                } else {
                    10 + self.index as i32 * 10
                }
            }
            ("result", "End") => {
                if self.sheet.reason.get() == "ambiguous" {
                    24
                } else {
                    14 + self.index as i32 * 10
                }
            }
            ("code" | "result" | "returned-code", "StoryType") => 1,
            ("tail_changes", "Count") => i32::from(self.sheet.reason.get() == "revision"),
            ("body" | "Selection" | "cursor", "StoryType") => 1,
            ("header" | "next", "StoryType") => 7,
            ("body" | "header" | "next", "Start") => 0,
            ("body" | "header" | "next", "End") => 100,
            ("Selection", "End") if self.sheet.reason.get() == "selected-result" => {
                4 + self.sheet.fields.borrow().len() as i32 * 10
            }
            ("Selection" | "cursor", "Start" | "End") => self
                .sheet
                .position
                .get()
                .unwrap_or_else(|| 5 + self.sheet.fields.borrow().len() as i32 * 10),
            ("Selection", "Type") if self.sheet.reason.get() == "selected-result" => 2,
            ("Selection", "Type") => 1,
            ("ActiveDocument", "ProtectionType") => -1,
            ("phantom", "Type") => BIBLIOGRAPHY,
            ("field" | "returned-field", "Type") => {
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
            ("ActiveDocument", "ReadOnly" | "TrackRevisions") => Ok(false),
            ("control", "LockContents" | "LockContentControl") => {
                Ok(self.sheet.reason.get() == "locked-control")
            }
            ("field", "Locked") => Ok(matches!(
                (self.index, self.sheet.reason.get()),
                (0, "locked-citation") | (1, "locked-bibliography") | (_, "locked-all")
            )),
            ("source", "Cited") => {
                if self.sheet.reason.get() == "move-before-removal" && self.index == 2 {
                    self.sheet.reason.set("after-source-scan");
                } else if self.sheet.reason.get() == "after-source-scan" && self.index == 0 {
                    self.sheet.position.set(Some(73));
                }
                if let Some(value) = self.sheet.reported_cited.get() {
                    return Ok(value);
                }
                let source = xml::parse_source(&self.sheet.sources.borrow()[self.index])
                    .map_err(|_| Failure::InvalidValue)?;
                Ok(self.sheet.fields.borrow().iter().any(|code| {
                    Citation::parse(code).is_ok_and(|c| {
                        c.tags
                            .iter()
                            .any(|tag| tag.eq_ignore_ascii_case(&source.tag))
                    })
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
            || (self.kind == "field"
                && (self.sheet.reason.get() == "replaced" || self.index != other.index))
        {
            return Err(Failure::Changed);
        }
        Ok(())
    }
}

impl Automation for Fake {
    fn text(&self, key: &'static str) -> Result<String, Failure> {
        match (self.kind, key) {
            ("control", "ID") => Ok((self.index + 1).to_string()),
            ("body", "WordOpenXML") => {
                let mut body = String::new();
                for (i, code) in self.sheet.fields.borrow().iter().enumerate() {
                    if !self.sheet.controls.get() && !self.sheet.implicit.get() {
                        body.push_str(&format!(r#"<w:fldSimple w:instr="{code}"/>"#));
                        continue;
                    }
                    let kind = if self.sheet.reason.get() == "wrapped" {
                        "richText"
                    } else if code.contains("CITATION") {
                        "citation"
                    } else {
                        "bibliography"
                    };
                    let id = i + 1;
                    body.push_str(&format!(r#"<w:sdt><w:sdtPr><w:id w:val="{id}"/><w:{kind}/></w:sdtPr><w:sdtContent><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText>{code}</w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>[Kiri, 2024]</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:sdtContent></w:sdt>"#));
                }
                Ok(format!(
                    r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p>{body}</w:p></w:body></w:document>"#
                ))
            }
            ("body" | "header" | "next", "Text") => Ok(if self.sheet.reason.get() == "changed" {
                "changed"
            } else {
                "hello"
            }
            .into()),
            ("phantom-code", "Text") => Ok(" BIBLIOGRAPHY ".into()),
            ("code", "Text") => Ok(self.sheet.fields.borrow()[self.index].clone()),
            ("returned-code", "Text") => Ok(" CITATION SCR1 ".into()),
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
        if self.kind == "control-fields" && index == 1 {
            return Ok(self.at("field"));
        }
        Ok(Self {
            kind: match self.kind {
                "Fields" => "field",
                "ContentControls" => "control",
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
        if self.sheet.reason.get() == "after-source-scan" {
            return Ok(false);
        }
        if self.sheet.reason.get() == "in-list" {
            return Ok(matches!(info, 42 | 45));
        }
        let Some(position) = self.sheet.position.get() else {
            return Ok(info == 43 && self.sheet.reason.get() == "inside");
        };
        Ok(match info {
            43 => true,
            44 => (6..10).contains(&(position % 10)),
            45 => (0..5).contains(&(position % 10)),
            46 => self.sheet.controls.get() || self.sheet.implicit.get(),
            _ => false,
        })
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
    fn delete_source(&self, live: &Cell<bool>) -> Result<(), Failure> {
        assert!(live.get());
        assert_eq!(self.kind, "source");
        self.sheet.removals.set(self.sheet.removals.get() + 1);
        if self.sheet.reason.get() != "ignored-removal" {
            self.sheet.sources.borrow_mut().remove(self.index);
        }
        if self.sheet.reason.get() == "interrupted-removal" {
            return Err(Failure::Changed);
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
            if kind == BIBLIOGRAPHY {
                self.render_list();
            }
            let position = fields.len() as i32 * 10;
            match self.sheet.reason.get() {
                "leave-caret" => self.sheet.position.set(Some(position + 2)),
                "select-result" => {
                    self.sheet.position.set(Some(position));
                    self.sheet.reason.set("selected-result");
                }
                "leave-in-list" => self.sheet.reason.set("in-list"),
                "switch-after-field" => self.sheet.reason.set("switched"),
                _ => (),
            }
        } else {
            return Ok(self.at("phantom"));
        }
        Ok(Self {
            kind: if self.sheet.reason.get().starts_with("returned-") {
                "returned-field"
            } else {
                "field"
            },
            index: fields.len() - 1,
            ..self.clone()
        })
    }
    fn update(&self, live: &Cell<bool>) -> Result<(), Failure> {
        assert!(live.get());
        assert_eq!(self.kind, "field");
        self.sheet.updates.borrow_mut().push(self.index);
        if self.sheet.fields.borrow()[self.index].contains("BIBLIOGRAPHY") {
            self.render_list();
        }
        match self.sheet.reason.get() {
            "mutate-site" => self.sheet.fields.borrow_mut()[0] = " CITATION SCR2 ".into(),
            "mutate-source" => {
                self.sheet.sources.borrow_mut().reverse();
            }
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
fn word_can_leave_the_caret_or_selection_in_the_field_it_just_added() -> Result<(), Interrupted> {
    for reason in ["leave-caret", "select-result"] {
        let app = Fake::app();
        let mut session = Session::default();
        for (id, source) in [(1, 1), (2, 2), (3, 1)] {
            app.sheet.reason.set(reason);
            app.sheet.position.set(None);
            let target = Target::open(app.clone())?;
            let before = target.snapshot()?;
            commit(
                &mut session,
                id,
                &target,
                &before,
                Action::Cite(Cluster {
                    works: vec![work(source, "Book")?],
                    options: Options::default(),
                }),
            )?;
            let observed = target.recovery_snapshot()?;
            assert_eq!(observed.citations.len(), id as usize);
            assert_eq!(observed.sources.len(), (id as usize).min(2));
            assert!(target.snapshot().is_err());
            assert!(
                target
                    .apply(&Step::AddBibliography { at: 5 }, None)
                    .is_err()
            );
        }
        app.sheet.reason.set("leave-in-list");
        app.sheet.position.set(None);
        let target = Target::open(app.clone())?;
        commit(
            &mut session,
            4,
            &target,
            &target.snapshot()?,
            Action::Bibliography,
        )?;
        assert_eq!(target.recovery_snapshot()?.bibliographies, 1);
        assert!(target.snapshot().is_err());
        app.sheet.reason.set("select-result");
        commit(
            &mut session,
            5,
            &target,
            &target.snapshot()?,
            Action::Insert(work(2, "Book")?),
        )?;
        assert_eq!(*app.sheet.updates.borrow(), [3]);
        assert_eq!(app.sheet.fields.borrow().len(), 5);
    }
    Ok(())
}

#[test]
fn changed_window_after_fields_add_still_requires_manual_reconciliation() -> Result<(), Interrupted>
{
    let app = Fake::app();
    app.sheet.reason.set("switch-after-field");
    let target = Target::open(app.clone())?;
    let mut session = Session::default();
    let before = target.snapshot()?;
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
            progress: Some((1, 2))
        })
    );
    assert!(!target.awaiting_readback());
    assert_eq!(target.recovery_snapshot(), Err(Blocked::DocumentChanged));
    app.sheet.reason.set("inside");
    assert_eq!(target.recovery_snapshot()?.citations.len(), 1);
    assert_eq!(
        commit(
            &mut session,
            2,
            &target,
            &before,
            Action::Insert(work(1, "A")?)
        ),
        Err(Interrupted {
            cause: Blocked::Reconcile(1),
            progress: None
        })
    );
    assert_eq!(app.sheet.fields.borrow().len(), 1);
    Ok(())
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
    assert_eq!(
        *app.sheet.updates.borrow(),
        [2, 1, 0, 3, 2, 1, 0, 3, 2, 0, 3]
    );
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
fn delayed_field_listing_can_only_trigger_one_read_and_never_a_second_write()
-> Result<(), Interrupted> {
    for (next, expected) in [
        ("", Ok(())),
        ("delayed-fields", Err(Blocked::UnsupportedFields)),
        ("switched", Err(Blocked::DocumentChanged)),
        ("protected-view", Err(Blocked::Protected)),
        ("wrong-tag", Err(Blocked::DocumentChanged)),
    ] {
        let app = Fake::app();
        app.sheet.reason.set("delayed-fields");
        let a = work(1, "A")?;
        app.sheet
            .sources
            .borrow_mut()
            .push(a.source_xml("SCR1", None)?);
        let mut session = Session::default();
        let target = Target::open(app.clone())?;
        let failure = commit(
            &mut session,
            1,
            &target,
            &target.snapshot()?,
            Action::Insert(a),
        );
        assert_eq!(
            failure,
            Err(Interrupted {
                cause: Blocked::UnsupportedFields,
                progress: Some((0, 1))
            })
        );
        assert!(target.awaiting_readback());
        assert_eq!(target.diagnostic(), Some("CitedMismatch"));
        app.sheet.reason.set(next);
        if next == "wrong-tag" {
            app.sheet.fields.borrow_mut()[0] = " CITATION OTHER ".to_string();
        }
        assert_eq!(target.recheck_insert(), expected);
        assert!(!target.awaiting_readback());
        assert!(target.recheck_insert().is_err());
        assert_eq!(app.sheet.fields.borrow().len(), 1);
        assert_eq!(app.sheet.sources.borrow().len(), 1);
        assert!(app.sheet.updates.borrow().is_empty());
        if expected.is_ok() {
            session.confirm(1)?;
            assert_eq!(target.snapshot()?.citations.len(), 1);
        }
    }
    Ok(())
}

#[test]
fn at05_persistent_false_cited_accepts_verified_aba_after_first_source_add()
-> Result<(), Interrupted> {
    for controls in [false, true] {
        let app = Fake::app();
        app.sheet.controls.set(controls);
        app.sheet.reported_cited.set(Some(false));
        let mut session = Session::default();
        let a = work(1, "A")?;
        let b = work(2, "B")?;
        for (id, action) in [
            (
                1,
                Action::Cite(Cluster {
                    works: vec![a.clone()],
                    options: Options::default(),
                }),
            ),
            (2, Action::Insert(b.clone())),
            (3, Action::Insert(a.clone())),
            (4, Action::Bibliography),
            (5, Action::Refresh),
            (6, Action::Refresh),
        ] {
            let target = Target::open(app.clone())?;
            let before = target.snapshot()?;
            commit(&mut session, id, &target, &before, action)?;
            assert!(!target.awaiting_readback());
            let counts = target.recovery_snapshot()?;
            counts.check_readback()?;
            assert_eq!(counts.citations.len(), (id as usize).min(3));
            assert_eq!(counts.sources.len(), (id as usize).min(2));
            assert_eq!(counts.bibliographies, u32::from(id >= 4));
        }
        let reopened = Target::open(app.clone())?;
        let before = reopened.snapshot()?;
        before.check_access()?;
        assert_eq!(
            before.citations,
            [(5, "SCR1".into()), (15, "SCR2".into()), (25, "SCR1".into())]
        );
        app.sheet.reported_cited.set(None);
        assert_eq!(reopened.snapshot()?, before);
        app.sheet.reported_cited.set(Some(false));
        app.sheet.position.set(Some(12));
        let pdf = Target::open(app.clone())?.for_pdf();
        assert_eq!(pdf.cluster(&pdf.snapshot()?)?.works[0].record(), a.record());
        app.sheet.position.set(None);
        app.sheet.fields.borrow_mut().remove(1);
        commit(
            &mut session,
            7,
            &reopened,
            &reopened.snapshot()?,
            Action::Refresh,
        )?;
        assert_eq!(reopened.snapshot()?.sources.len(), 2);
        commit(
            &mut session,
            8,
            &reopened,
            &reopened.snapshot()?,
            Action::Insert(b),
        )?;
        commit(
            &mut session,
            9,
            &reopened,
            &reopened.snapshot()?,
            Action::Correct(work(1, "Updated")?),
        )?;
        let corrected = reopened.snapshot()?;
        assert_eq!(corrected.citations.len(), 3);
        assert_eq!(corrected.citations[0].1, "SCR1_2");
        assert_eq!(corrected.citations[1].1, "SCR1_2");
        assert_eq!(corrected.citations[2].1, "SCR2");
    }
    Ok(())
}

#[test]
fn stale_cited_never_claims_manual_changed_or_ambiguous_sources() -> Result<(), Interrupted> {
    let original = work(1, "Original")?.source_xml("SCR1", None)?;
    let manual = original.replace("Scrinium:1:", "Manual:1:");
    for (sources, codes) in [
        (vec![manual], vec!["SCR1"]),
        (vec![original.replace("Original", "Changed")], vec!["SCR1"]),
        (vec![original.clone()], vec!["scr1"]),
        (vec![original.clone()], vec!["SCR1", "scr1"]),
        (
            vec![original.clone(), work(2, "B")?.source_xml("scr1", None)?],
            vec!["SCR1"],
        ),
    ] {
        let app = Fake::app();
        app.sheet.reported_cited.set(Some(false));
        app.sheet.sources.replace(sources);
        app.sheet
            .fields
            .replace(codes.iter().map(|s| format!(" CITATION {s} ")).collect());
        let target = Target::open(app.clone())?;
        assert_eq!(
            target.recovery_snapshot()?.check_readback(),
            Err(Blocked::UnsupportedFields)
        );
        assert_eq!(target.diagnostic(), Some("UnverifiedCitation"));
        assert_eq!(
            target.snapshot()?.check_access(),
            Err(Blocked::UnsupportedFields)
        );
        assert!(!target.awaiting_readback());
        assert!(app.sheet.updates.borrow().is_empty());
    }
    Ok(())
}

#[test]
fn cited_true_without_a_matching_body_field_remains_blocked() -> Result<(), Blocked> {
    let app = Fake::app();
    app.sheet.reported_cited.set(Some(true));
    app.sheet
        .sources
        .borrow_mut()
        .push(work(1, "A")?.source_xml("SCR1", None)?);
    let target = Target::open(app.clone())?;
    assert_eq!(
        target.snapshot()?.check_access(),
        Err(Blocked::UnsupportedFields)
    );
    assert_eq!(target.diagnostic(), Some("CitedMismatch"));
    assert!(!target.awaiting_readback());
    assert!(app.sheet.fields.borrow().is_empty());
    Ok(())
}

#[test]
fn failures_identify_controls_and_caret_without_disclosing_document_data() -> Result<(), Interrupted>
{
    let app = Fake::app();
    let target = Target::open(app.clone())?;
    commit(
        &mut Session::default(),
        1,
        &target,
        &target.snapshot()?,
        Action::Insert(work(1, "A")?),
    )?;
    app.sheet.controls.set(true);
    for (reason, code) in [
        ("wrapped", "ControlXml"),
        ("locked-control", "ControlLocked"),
        ("inside", "CaretInField"),
    ] {
        app.sheet.reason.set(reason);
        assert!(target.snapshot().and_then(|s| s.check_access()).is_err());
        assert_eq!(target.diagnostic(), Some(code));
        assert!(
            include_str!("../messages.tsv")
                .lines()
                .any(|line| line.starts_with(&format!("{code}\t")))
        );
    }
    app.sheet.reason.set("");
    target.snapshot()?.check_access()?;
    assert_eq!(target.diagnostic(), None);
    Ok(())
}

#[test]
fn at05_native_wrappers_allow_zero_of_one_case_without_duplicating_a() -> Result<(), Interrupted> {
    for shift in [0, 1] {
        let app = Fake::app();
        app.sheet.controls.set(true);
        app.sheet.shift.set(shift);
        let a = work(1, "A")?;
        app.sheet
            .sources
            .borrow_mut()
            .push(a.source_xml("SCR1", None)?);
        let mut session = Session::default();
        for (i, action) in [
            Action::Insert(a.clone()),
            Action::Insert(work(2, "B")?),
            Action::Insert(a),
            Action::Bibliography,
            Action::Refresh,
            Action::Refresh,
        ]
        .into_iter()
        .enumerate()
        {
            app.sheet.reason.set(if i < 3 { "leave-caret" } else { "" });
            app.sheet.position.set(None);
            let target = Target::open(app.clone())?;
            commit(
                &mut session,
                i as u64 + 1,
                &target,
                &target.snapshot()?,
                action,
            )?;
        }
        let observed = Target::open(app.clone())?.snapshot()?;
        assert_eq!(
            (
                observed.sources.len(),
                observed.citations.len(),
                observed.bibliographies
            ),
            (2, 3, 1)
        );
        app.sheet.position.set(Some(12));
        let target = Target::open(app.clone())?.at_citation();
        assert_eq!(
            target.cluster(&target.snapshot()?)?.works[0].record(),
            work(1, "A")?.record()
        );
        assert!(Target::open(app.clone())?.snapshot().is_err());
    }
    Ok(())
}

#[test]
fn implicit_wrapper_must_match_main_story_before_accepting_one_extra_position()
-> Result<(), Interrupted> {
    let app = Fake::app();
    app.sheet.implicit.set(true);
    app.sheet.shift.set(1);
    app.sheet.reported_cited.set(Some(false));
    let mut session = Session::default();
    for (id, source) in [(1, 1), (2, 2), (3, 1)] {
        let target = Target::open(app.clone())?;
        commit(
            &mut session,
            id,
            &target,
            &target.snapshot()?,
            Action::Insert(work(source, "Article")?),
        )?;
    }
    let checked = Target::open(app.clone())?.snapshot()?;
    assert_eq!(checked.sources.len(), 2);
    assert_eq!(checked.citations.len(), 3);
    app.sheet.position.set(Some(12));
    let edit = Target::open(app.clone())?.at_citation();
    assert_eq!(
        edit.cluster(&edit.snapshot()?)?.works[0].record(),
        work(1, "Article")?.record()
    );
    app.sheet.reason.set("wrapped");
    assert!(edit.snapshot().is_err());
    Ok(())
}

#[test]
fn insertion_matches_returned_range_but_allows_word_to_fill_locale() -> Result<(), Interrupted> {
    for (reason, success) in [
        ("returned-no-locale", true),
        ("returned-other-position", false),
    ] {
        let app = Fake::app();
        app.sheet.reason.set(reason);
        app.sheet.reported_cited.set(Some(false));
        let target = Target::open(app.clone())?;
        let outcome = commit(
            &mut Session::default(),
            1,
            &target,
            &target.snapshot()?,
            Action::Insert(work(1, "A")?),
        );
        assert_eq!(outcome.is_ok(), success);
        assert!(!target.awaiting_readback());
        assert_eq!(app.sheet.fields.borrow().len(), 1);
    }
    Ok(())
}

#[test]
fn an_unverified_offset_or_lock_cannot_authorize_a_native_wrapper() -> Result<(), Interrupted> {
    for (controls, shift, reason) in [
        (false, 1, ""),
        (true, 2, ""),
        (true, 0, "locked-control"),
        (true, 0, "wrapped"),
    ] {
        let app = Fake::app();
        app.sheet.shift.set(shift);
        app.sheet.controls.set(controls);
        let a = work(1, "A")?;
        app.sheet
            .sources
            .borrow_mut()
            .push(a.source_xml("SCR1", None)?);
        let target = Target::open(app.clone())?;
        let before = target.snapshot()?;
        app.sheet.reason.set(reason);
        let result = commit(
            &mut Session::default(),
            1,
            &target,
            &before,
            Action::Insert(a),
        );
        assert_eq!(result.err().and_then(|e| e.progress), Some((0, 1)));
        assert!(!target.awaiting_readback());
        assert_eq!(app.sheet.fields.borrow().len(), 1);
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

use reference_word::protocol::{Cluster, Options};

fn pair() -> Result<Cluster, Blocked> {
    Ok(Cluster {
        works: vec![work(1, "A")?, work(2, "B")?],
        options: Options {
            page: "12-16".into(),
            prefix: "see".into(),
            suffix: "for details".into(),
            suppress_author: true,
            ..Default::default()
        },
    })
}

#[test]
fn recovery_does_not_require_the_edited_field_or_its_original_caret() -> Result<(), Interrupted> {
    let app = Fake::app();
    let target = Target::open(app.clone())?;
    let mut session = Session::default();
    commit(
        &mut session,
        1,
        &target,
        &target.snapshot()?,
        Action::Cite(pair()?),
    )?;
    app.sheet.position.set(Some(12));
    let edit = Target::open(app.clone())?.at_citation();
    let initial = edit.snapshot()?;
    let mut changed = pair()?;
    changed.works.reverse();
    app.sheet.reason.set("replace-during-update");
    assert_eq!(
        commit(&mut session, 2, &edit, &initial, Action::Edit(changed)),
        Err(Interrupted {
            cause: Blocked::DocumentChanged,
            progress: Some((0, 1))
        })
    );
    // The old identity must still be required for any new edit.
    assert_eq!(edit.snapshot(), Err(Blocked::DocumentChanged));
    let counts = edit.recovery_snapshot()?;
    counts.check_access()?;
    assert_eq!(counts.citations[0].1, "SCR2");
    app.sheet.position.set(None);
    assert_eq!(edit.snapshot(), Err(Blocked::UnsupportedFields));
    edit.recovery_snapshot()?.check_access()?;
    app.sheet.fields.borrow_mut().clear();
    let empty = edit.recovery_snapshot()?;
    assert!(empty.citations.is_empty());
    assert_eq!(edit.recovery_snapshot()?, empty);
    assert_eq!(edit.refresh_citations(), Err(Blocked::DocumentChanged));
    assert_eq!(*app.sheet.updates.borrow(), [0]);
    app.sheet.reason.set("switched");
    assert_eq!(edit.recovery_snapshot(), Err(Blocked::DocumentChanged));
    Ok(())
}

#[test]
fn csl_locks_on_either_field_block_edits_and_refresh_after_preview() -> Result<(), Interrupted> {
    let app = Fake::app();
    let target = Target::open(app.clone())?;
    let mut session = Session::default();
    commit(
        &mut session,
        1,
        &target,
        &target.snapshot()?,
        Action::Cite(pair()?),
    )?;
    commit(
        &mut session,
        2,
        &target,
        &target.snapshot()?,
        Action::Bibliography,
    )?;
    let codes = app.sheet.fields.borrow().clone();
    let before = target.snapshot()?;
    app.sheet.position.set(Some(12));
    let edit = Target::open(app.clone())?.at_citation();
    let selected = edit.snapshot()?;
    let mut changed = pair()?;
    changed.works.push(work(3, "Third")?);
    for reason in ["locked-citation", "locked-bibliography"] {
        app.sheet.reason.set(reason);
        app.sheet.position.set(Some(12));
        let blocked = Err(Interrupted {
            cause: Blocked::UnsupportedFields,
            progress: None,
        });
        assert_eq!(
            commit(
                &mut session,
                3,
                &edit,
                &selected,
                Action::Edit(changed.clone())
            ),
            blocked
        );
        app.sheet.position.set(None);
        assert_eq!(
            commit(&mut session, 4, &target, &before, Action::Refresh),
            blocked
        );
    }
    assert_eq!(*app.sheet.fields.borrow(), codes);
    assert_eq!(app.sheet.sources.borrow().len(), 2);
    assert!(app.sheet.updates.borrow().is_empty());
    Ok(())
}

#[test]
fn pdf_reads_locked_owned_fields_but_never_arms_a_write() -> Result<(), Interrupted> {
    let app = Fake::app();
    let target = Target::open(app.clone())?;
    let mut session = Session::default();
    commit(
        &mut session,
        1,
        &target,
        &target.snapshot()?,
        Action::Cite(pair()?),
    )?;
    commit(
        &mut session,
        2,
        &target,
        &target.snapshot()?,
        Action::Bibliography,
    )?;
    app.sheet.position.set(Some(12));
    let pdf = Target::open(app.clone())?.for_pdf();
    let original = app.sheet.fields.borrow().clone();
    for state in ["locked-all", ""] {
        app.sheet.reason.set(state);
        let model = pdf.snapshot()?;
        model.check_access()?;
        assert_eq!(pdf.cluster(&model)?, pair()?);
        let citation = Citation::new(vec!["SCR2".into()], Options::default())?;
        assert_eq!(pdf.cite(&citation), Err(Blocked::ReadOnly));
        assert_eq!(
            pdf.apply(&Step::UpdateBibliography, None),
            Err(Blocked::ReadOnly)
        );
        assert_eq!(pdf.refresh_citations(), Err(Blocked::ReadOnly));
        assert_eq!(pdf.retarget("SCR1", "SCR2"), Err(Blocked::ReadOnly));
    }
    assert_eq!(*app.sheet.fields.borrow(), original);
    assert!(app.sheet.updates.borrow().is_empty());
    app.sheet.reason.set("locked-all");
    let before = pdf.snapshot()?;
    app.sheet.reason.set("");
    assert_eq!(pdf.cluster(&before), Err(Blocked::DocumentChanged));
    app.sheet.reason.set("revision");
    assert_eq!(pdf.snapshot()?.check_access(), Err(Blocked::TrackedChanges));
    app.sheet.reason.set("protected-view");
    assert_eq!(pdf.snapshot(), Err(Blocked::Protected));
    app.sheet.reason.set("locked-all");
    let before = pdf.snapshot()?;
    app.sheet.position.set(None);
    assert_eq!(pdf.cluster(&before), Err(Blocked::UnsupportedFields));
    Ok(())
}

#[test]
fn locked_manual_field_does_not_grant_pdf_access() -> Result<(), Blocked> {
    let app = Fake::app();
    app.sheet.sources.borrow_mut().push(
        r#"<b:Source xmlns:b="http://schemas.openxmlformats.org/officeDocument/2006/bibliography"><b:Tag>SCR1</b:Tag></b:Source>"#.into()
    );
    app.sheet.fields.borrow_mut().push(" CITATION SCR1 ".into());
    app.sheet.position.set(Some(12));
    app.sheet.reason.set("locked-all");
    let pdf = Target::open(app)?.for_pdf();
    assert_eq!(pdf.cluster(&pdf.snapshot()?), Err(Blocked::MissingSource));
    Ok(())
}

#[test]
fn insert_multi_source_fields_and_edit_exactly_one_occurrence() -> Result<(), Interrupted> {
    let app = Fake::app();
    let mut session = Session::default();
    let target = Target::open(app.clone())?;
    let citation = pair()?;
    for id in 1..=2 {
        commit(
            &mut session,
            id,
            &target,
            &target.snapshot()?,
            Action::Cite(citation.clone()),
        )?;
    }
    let model = target.snapshot()?;
    assert_eq!(model.sources.len(), 2);
    assert_eq!(
        model.citations,
        [
            (5, "SCR1".into()),
            (5, "SCR2".into()),
            (15, "SCR1".into()),
            (15, "SCR2".into())
        ]
    );
    assert_eq!(app.sheet.fields.borrow().len(), 2);
    commit(&mut session, 3, &target, &model, Action::Bibliography)?;

    let other = app.sheet.fields.borrow()[1].clone();
    app.sheet.position.set(Some(12));
    let edit = Target::open(app.clone())?.at_citation();
    let before = edit.snapshot()?;
    assert_eq!(edit.cluster(&before)?, citation);
    let mut changed = citation.clone();
    changed.works.reverse();
    changed.works.push(work(3, "C")?);
    changed.options.page = "2".into();
    changed.options.suppress_year = true;
    commit(
        &mut session,
        4,
        &edit,
        &before,
        Action::Edit(changed.clone()),
    )?;
    assert_eq!(app.sheet.fields.borrow()[1], other);
    assert_eq!(app.sheet.fields.borrow().len(), 3);
    assert_eq!(app.sheet.sources.borrow().len(), 3);
    assert_eq!(*app.sheet.updates.borrow(), [0, 2]);
    assert_eq!(edit.cluster(&edit.snapshot()?)?, changed);

    app.sheet.position.set(Some(17));
    let read = Target::open(app.clone())?.at_citation();
    assert_eq!(read.cluster(&read.snapshot()?)?, citation);
    app.sheet.position.set(None);
    commit(
        &mut session,
        5,
        &target,
        &target.snapshot()?,
        Action::Refresh,
    )?;
    assert_eq!(*app.sheet.updates.borrow(), [0, 2, 1, 0, 2]);
    Ok(())
}

#[test]
fn grouped_retarget_rewrites_only_the_correct_tag_and_preserves_modifiers()
-> Result<(), Interrupted> {
    let app = Fake::app();
    let target = Target::open(app.clone())?;
    let mut session = Session::default();
    let mut citation = pair()?;
    for id in 1..=2 {
        commit(
            &mut session,
            id,
            &target,
            &target.snapshot()?,
            Action::Cite(citation.clone()),
        )?;
    }
    citation.works[1] = work(2, "Corrected")?;
    commit(
        &mut session,
        3,
        &target,
        &target.snapshot()?,
        Action::Correct(citation.works[1].clone()),
    )?;
    assert_eq!(*app.sheet.updates.borrow(), [1, 0]);
    for position in [7, 22] {
        app.sheet.position.set(Some(position));
        let read = Target::open(app.clone())?.at_citation();
        let model = read.snapshot()?;
        assert_eq!(read.cluster(&model)?, citation);
        assert_eq!(model.citations[0].1, "SCR1");
        assert_ne!(model.citations[1].1, "SCR2");
    }
    Ok(())
}

#[test]
fn cursor_must_be_in_one_verified_citation_and_stay_on_it() -> Result<(), Interrupted> {
    let app = Fake::app();
    let target = Target::open(app.clone())?;
    let mut session = Session::default();
    for id in 1..=2 {
        commit(
            &mut session,
            id,
            &target,
            &target.snapshot()?,
            Action::Cite(pair()?),
        )?;
    }
    let edit = Target::open(app.clone())?.at_citation();
    assert!(edit.snapshot().is_err());
    app.sheet.position.set(Some(12));
    assert_eq!(target.snapshot(), Err(Blocked::UnsupportedFields));
    let before = edit.snapshot()?;
    app.sheet.position.set(Some(22));
    let mut changed = pair()?;
    changed.works.push(work(3, "Third")?);
    let error = commit(&mut session, 3, &edit, &before, Action::Edit(changed));
    assert!(matches!(error, Err(Interrupted { progress: None, .. })));
    assert_eq!(app.sheet.sources.borrow().len(), 2);
    assert!(app.sheet.updates.borrow().is_empty());

    app.sheet.position.set(Some(12));
    app.sheet.reason.set("replaced");
    assert_eq!(edit.snapshot(), Err(Blocked::DocumentChanged));
    app.sheet.position.set(Some(22));
    app.sheet.reason.set("ambiguous");
    assert!(Target::open(app.clone())?.at_citation().snapshot().is_err());
    Ok(())
}

#[test]
fn manual_citation_is_never_claimed_or_changed_by_edit() -> Result<(), Interrupted> {
    let app = Fake::app();
    app.sheet.sources.borrow_mut().push(
        r#"<b:Source xmlns:b="http://schemas.openxmlformats.org/officeDocument/2006/bibliography"><b:Tag>manual</b:Tag></b:Source>"#.into()
    );
    app.sheet
        .fields
        .borrow_mut()
        .push(" CITATION manual ".into());
    app.sheet.position.set(Some(7));
    let edit = Target::open(app.clone())?.at_citation();
    let model = edit.snapshot()?;
    assert!(edit.cluster(&model).is_err());
    let mut session = Session::default();
    let error = commit(&mut session, 1, &edit, &model, Action::Edit(pair()?));
    assert!(matches!(error, Err(Interrupted { progress: None, .. })));
    assert_eq!(app.sheet.sources.borrow().len(), 1);
    assert!(app.sheet.updates.borrow().is_empty());
    Ok(())
}

#[test]
fn moving_between_the_last_inspection_and_code_write_stops_the_edit() -> Result<(), Interrupted> {
    let app = Fake::app();
    let target = Target::open(app.clone())?;
    let mut session = Session::default();
    for id in 1..=2 {
        commit(
            &mut session,
            id,
            &target,
            &target.snapshot()?,
            Action::Cite(pair()?),
        )?;
    }
    app.sheet.position.set(Some(12));
    let edit = Target::open(app.clone())?.at_citation();
    let before = edit.snapshot()?;
    let initial = app.sheet.fields.borrow().clone();
    let mut changed = pair()?;
    changed.options.page = "20".into();
    app.sheet.reason.set("move-before-edit");
    let result = commit(&mut session, 3, &edit, &before, Action::Edit(changed));
    assert_eq!(
        result.err().map(|err| err.cause),
        Some(Blocked::CursorMoved)
    );
    assert_eq!(*app.sheet.fields.borrow(), initial);
    assert!(app.sheet.updates.borrow().is_empty());
    Ok(())
}

#[test]
fn ambiguous_binding_cannot_identify_a_pdf() -> Result<(), Interrupted> {
    let app = Fake::app();
    let target = Target::open(app.clone())?;
    let mut session = Session::default();
    commit(
        &mut session,
        1,
        &target,
        &target.snapshot()?,
        Action::Cite(pair()?),
    )?;
    app.sheet
        .sources
        .borrow_mut()
        .push(work(1, "A")?.source_xml("SCR1_DUP", None)?);
    app.sheet.position.set(Some(12));
    let edit = Target::open(app)?.at_citation();
    assert_eq!(
        edit.cluster(&edit.snapshot()?),
        Err(Blocked::AmbiguousSource)
    );
    Ok(())
}

#[test]
fn bad_cluster_never_starts_partial_registration() -> Result<(), Interrupted> {
    let app = Fake::app();
    let target = Target::open(app.clone())?;
    let mut session = Session::default();
    let mut selection = pair()?;
    selection.works.push(work(1, "Repeated")?);
    let outcome = commit(
        &mut session,
        1,
        &target,
        &target.snapshot()?,
        Action::Cite(selection),
    );
    assert!(matches!(outcome, Err(Interrupted { progress: None, .. })));
    assert!(app.sheet.sources.borrow().is_empty());
    assert!(app.sheet.fields.borrow().is_empty());
    Ok(())
}

// Word's native bibliography can include every document source, not just
// tags in CITATION fields. Mirror the R3 document without using its IDs.
fn trial_with_uncited_copy() -> Result<Fake, Interrupted> {
    let app = Fake::app();
    app.sheet.controls.set(true);
    app.sheet.reported_cited.set(Some(false));
    let old = work(1, "Aster")?
        .source_xml("SCR1", None)?
        .replace("0123456789abcdef0123456789abcdef", &"a".repeat(32))
        .replace("</b:Source>", "<b:RefOrder>3</b:RefOrder></b:Source>");
    app.sheet.sources.borrow_mut().push(old);
    let mut session = Session::default();
    for (i, item) in [work(1, "Aster")?, work(2, "Birch")?, work(1, "Aster")?]
        .into_iter()
        .enumerate()
    {
        let target = Target::open(app.clone())?;
        commit(
            &mut session,
            i as u64 + 1,
            &target,
            &target.snapshot()?,
            Action::Cite(Cluster {
                works: vec![item],
                options: Options::default(),
            }),
        )?;
    }
    Ok(app)
}

#[test]
fn at05_r3_uncited_copy_requires_review_before_inserting_a_native_list() -> Result<(), Interrupted>
{
    let app = trial_with_uncited_copy()?;
    let target = Target::open(app.clone())?;
    let before = target.snapshot()?;
    assert_eq!(before.sources.len(), 3);
    assert_eq!(
        before.citations,
        [
            (5, "SCR1_2".into()),
            (15, "SCR2".into()),
            (25, "SCR1_2".into())
        ]
    );
    let mut session = Session::default();
    // The default answer is no. No part of B2 may have been written.
    commit(&mut session, 4, &target, &before, Action::Bibliography)?;
    assert_eq!(target.snapshot()?, before);
    Ok(())
}

#[test]
fn at05_r3_approved_duplicate_leaves_two_native_sources_across_updates() -> Result<(), Interrupted>
{
    for already_listed in [true, false] {
        let app = trial_with_uncited_copy()?;
        if already_listed {
            app.sheet.fields.borrow_mut().push(" BIBLIOGRAPHY ".into());
            app.render_list();
            assert_eq!(
                *app.sheet.rendered_titles.borrow(),
                ["Aster", "Aster", "Birch"]
            );
        }
        let mut session = Session::default();
        let mut reviews = 0;
        for id in 4..=6 {
            let target = Target::open(app.clone())?;
            let before = target.snapshot()?;
            let action = if !already_listed && id == 4 {
                Action::Bibliography
            } else {
                Action::Refresh
            };
            crate::execute::commit_reviewed(&mut session, id, &target, &before, action, |pairs| {
                reviews += 1;
                assert_eq!(pairs.len(), 1);
                assert_eq!(pairs[0].remove, "SCR1");
                assert_eq!(pairs[0].keep, "SCR1_2");
                assert_eq!(pairs[0].title, "Aster");
                true
            })?;
            let after = target.recovery_snapshot()?;
            assert_eq!(after.bibliographies, 1);
            assert_eq!(after.citations, before.citations);
            assert_eq!(*app.sheet.rendered_titles.borrow(), ["Aster", "Birch"]);
            assert_eq!(
                after
                    .sources
                    .iter()
                    .map(|s| s.tag.as_str())
                    .collect::<Vec<_>>(),
                ["SCR1_2", "SCR2"]
            );
        }
        assert_eq!(reviews, 1);
        assert_eq!(app.sheet.removals.get(), 1);
    }
    Ok(())
}

#[test]
fn at05_never_remove_cited_edited_manual_or_unrelated_sources() -> Result<(), Interrupted> {
    for reason in ["cited", "manual", "other", "extra", "prior", "successor"] {
        let app = trial_with_uncited_copy()?;
        {
            let mut sources = app.sheet.sources.borrow_mut();
            let old = &sources[0];
            match reason {
                "cited" => app.sheet.fields.borrow_mut().push(" CITATION SCR1 ".into()),
                "manual" => sources[0] = old.replace("Scrinium:", "Manual:"),
                "other" => sources[0] = work(3, "Aster II")?.source_xml("SCR1", None)?,
                "extra" => sources[0] = old.replace("<b:Tag>", "<b:LCID>1033</b:LCID><b:Tag>"),
                "prior" => {
                    sources.push(
                        work(1, "Changed")?
                            .source_xml("SCR1_3", Some("SCR1"))?
                            .replace("0123456789abcdef0123456789abcdef", &"a".repeat(32)),
                    );
                }
                "successor" => {
                    sources[0] = old.replace(":SCR1:</b:Comments>", ":SCR1:SCR0</b:Comments>");
                    sources.push(
                        work(1, "Earlier")?
                            .source_xml("SCR0", None)?
                            .replace("0123456789abcdef0123456789abcdef", &"a".repeat(32)),
                    );
                }
                _ => return Err(Blocked::UnsupportedFields.into()),
            }
        }
        app.sheet.reported_cited.set(None);
        let target = Target::open(app.clone())?;
        let before = target.snapshot()?;
        let mut reviewed = false;
        crate::execute::commit_reviewed(
            &mut Session::default(),
            4,
            &target,
            &before,
            Action::Bibliography,
            |_| {
                reviewed = true;
                true
            },
        )?;
        assert!(!reviewed, "{reason}");
        assert_eq!(app.sheet.removals.get(), 0);
        assert_eq!(target.snapshot()?.sources, before.sources);
    }
    Ok(())
}

#[test]
fn at05_revalidate_approval_and_never_retry_a_source_removal() -> Result<(), Interrupted> {
    for reason in [
        "switched",
        "changed",
        "changed-source",
        "interrupted-removal",
        "ignored-removal",
    ] {
        let app = trial_with_uncited_copy()?;
        let target = Target::open(app.clone())?;
        let before = target.snapshot()?;
        let mut session = Session::default();
        let result = crate::execute::commit_reviewed(
            &mut session,
            4,
            &target,
            &before,
            Action::Bibliography,
            |_| {
                app.sheet.reason.set(reason);
                if reason == "changed-source" {
                    let mut sources = app.sheet.sources.borrow_mut();
                    sources[0] = sources[0].replace(">3</b:RefOrder>", ">4</b:RefOrder>");
                }
                true
            },
        );
        assert!(result.is_err(), "{reason}");
        let written = reason.ends_with("-removal");
        assert_eq!(app.sheet.removals.get(), usize::from(written));
        assert_eq!(app.sheet.fields.borrow().len(), 3);
        if written {
            assert_eq!(result.err().and_then(|e| e.progress), Some((0, 2)));
            let after = target.snapshot()?;
            assert_eq!(
                commit(&mut session, 5, &target, &after, Action::Bibliography),
                Err(Blocked::Reconcile(4).into())
            );
            assert_eq!(app.sheet.removals.get(), 1);
        }
    }
    Ok(())
}

#[test]
fn at05_native_list_update_cannot_silently_change_citation_bindings() -> Result<(), Interrupted> {
    for reason in ["mutate-source", "mutate-site"] {
        let app = Fake::app();
        let target = Target::open(app.clone())?;
        let mut session = Session::default();
        for (id, action) in [
            (1, Action::Insert(work(1, "A")?)),
            (2, Action::Insert(work(2, "B")?)),
            (3, Action::Bibliography),
        ] {
            commit(&mut session, id, &target, &target.snapshot()?, action)?;
        }
        app.sheet.reason.set(reason);
        assert_eq!(
            commit(
                &mut session,
                4,
                &target,
                &target.snapshot()?,
                Action::Bibliography
            ),
            Err(Interrupted {
                cause: Blocked::DocumentChanged,
                progress: Some((0, 1))
            })
        );
    }
    Ok(())
}

#[test]
fn at05_last_source_read_cannot_move_the_caret_before_removal() -> Result<(), Interrupted> {
    let app = trial_with_uncited_copy()?;
    let target = Target::open(app.clone())?;
    target.snapshot()?;
    let pairs = target.review_duplicates()?;
    app.sheet.reason.set("move-before-removal");
    assert_eq!(
        target.remove_duplicate(&pairs[0]),
        Err(Blocked::CursorMoved)
    );
    assert_eq!(app.sheet.removals.get(), 0);
    Ok(())
}
