//! Read a verified snapshot in the left pane. A pending observation stays local
//! until the user explicitly saves it with the matching source revision.
use super::*;
use crate::ui::viewer::{self, Capture, CaptureEvent};
use gpui::{MouseButton, MouseMoveEvent, MouseUpEvent, Subscription, canvas};
use reference_domain::worksheet::Evidence;
use scrinium_model::worksheet::PageDraft;

pub(super) struct Reading {
    material: pages::Material,
    reader: Option<Entity<viewer::Reader>>,
    _watch: Option<Subscription>,
    field: Option<FieldId>,
    pending: Option<Capture>,
    quoted: bool,
    notice: &'static str,
    draft: PageDraft,
    value: Entity<InputState>,
    printed: Entity<InputState>,
}

fn cell_text(cell: &Cell) -> &str {
    if let Cell::Value(raw) = cell { raw } else { "" }
}

impl Desk {
    fn member(&self, work: ReferenceId) -> Option<&ResearchRow> {
        self.data
            .book
            .as_ref()?
            .rows
            .iter()
            .find(|r| r.work == work)
    }

    fn original_edit(&self, report: ReportId, field: FieldId) -> Option<&Edit> {
        match &self.mode {
            Mode::Value(edit) if edit.event.report == report && edit.field.id == field => {
                Some(edit)
            }
            _ => None,
        }
    }

    pub(super) fn open_cell_source(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Mode::Value(edit) = &self.mode else {
            return;
        };
        let Some(row) = self
            .data
            .book
            .as_ref()
            .and_then(|b| b.rows.iter().find(|r| r.latest.report == edit.event.report))
        else {
            return;
        };
        let place = Place::paper(row.work, Some(edit.field.id));
        // Keep the form and its observed revision alive under the preview.
        // Failed opens and Escape must leave even an empty draft untouched.
        self.open_page(place, w, cx);
    }

    pub(super) fn open_page(&mut self, place: Place, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if self.chosen_ids(cx).is_none() {
            return self.fail(t("library-changed"), cx);
        }
        if self.reading.as_ref().is_some_and(|r| r.dirty(cx)) {
            return self.fail(t("finish"), cx);
        }
        let member = self.member(place.work).map(|r| r.latest.clone());
        self.error.clear();
        self.data.message.clear();
        self.busy = true;
        let path = self.path.clone();
        let job = cx.background_spawn(async move {
            pages::load(&path, &place, member.as_ref()).map_err(data::explain)
        });
        cx.spawn_in(w, async move |view, cx| {
            let result = job.await;
            // An application shutdown may close the window during file I/O.
            let _ = view.update_in(cx, |d, w, cx| {
                d.busy = false;
                match result {
                    Ok(material) => d.show_pages(material, w, cx),
                    Err(error) => d.error = error,
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn show_pages(
        &mut self,
        mut material: pages::Material,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (page, range) = material.location();
        let reader = material
            .bytes
            .take()
            .map(|bytes| viewer::reader(bytes, page, range, w, cx));
        let watch = reader.as_ref().map(|entity| {
            cx.subscribe_in(entity, w, |d, _, event: &CaptureEvent, w, cx| {
                let Some(r) = d.reading.as_ref() else {
                    return;
                };
                if d.busy || r.dirty(cx) {
                    return d.fail(t("finish"), cx);
                }
                let (src, quoted) = match event {
                    CaptureEvent::Value(c) | CaptureEvent::Page(c) => (c, false),
                    CaptureEvent::Quote(c) => (c, true),
                };
                let field = r.field;
                d.propose(field, Some(src.clone()), quoted, w, cx);
            })
        });
        let field = material.target.field;
        self.reading = Some(Reading {
            material,
            reader,
            _watch: watch,
            field,
            pending: None,
            quoted: false,
            notice: "",
            draft: PageDraft::default(),
            value: cx.new(|cx| InputState::new(w, cx)),
            printed: cx.new(|cx| InputState::new(w, cx)),
        });
        self.propose(field, None, false, w, cx);
    }
    fn propose(
        &mut self,
        field: Option<FieldId>,
        pending: Option<Capture>,
        quoted: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.error.clear();
        self.data.message.clear();
        let Some(r) = self.reading.as_ref() else {
            return;
        };
        let work = r.material.target.work;
        let Some(row) = self.member(work) else {
            return self.fail(t("outside"), cx);
        };
        let Some(book) = &self.data.book else {
            return;
        };
        let field = field
            .and_then(|id| book.field(id))
            .filter(|f| !f.spec.hidden && (!quoted || f.spec.kind == FieldKind::Text));
        let mut notice = "";
        let mut draft = PageDraft::default();
        let mut candidate = None;
        if let Some(f) = field {
            let report = row.latest.report;
            draft = if let Some(edit) = self.original_edit(report, f.id) {
                let form = self.inputs[0].read(cx).value();
                PageDraft::new(&edit.previous.value, Some(form.as_ref()))
            } else {
                let old = book.cells.get(&(report, f.id)).unwrap_or(&Cell::Empty);
                PageDraft::new(old, None)
            };
            if let Some(c) = &pending
                && c.range.is_some()
                && !draft.edited()
            {
                let mut text = String::new();
                if f.spec.kind == FieldKind::Number {
                    match candidate::number(&c.text, &f.spec.unit) {
                        Some((v, flag)) => {
                            text = v.into();
                            if flag {
                                notice = "unit-check";
                            }
                        }
                        None => {
                            notice = "number-check";
                        }
                    }
                } else if !quoted
                    && matches!(
                        f.spec.kind,
                        FieldKind::Check | FieldKind::Multiple | FieldKind::Single
                    )
                    && !f.spec.accepts(&Cell::Value(c.text.clone()))
                {
                    notice = "choose-value";
                } else {
                    text = c.text.clone();
                }
                candidate = Some(text);
            }
        }
        let text = draft.proposal(candidate.as_deref()).to_owned();
        let selected = field.map(|f| f.id);
        if let Some(r) = &mut self.reading {
            r.field = selected;
            r.pending = pending;
            r.quoted = quoted;
            r.notice = notice;
            r.draft = draft;
            self.form_scroll = gpui::ScrollHandle::new();
            r.value.update(cx, |i, cx| i.set_value(text, w, cx));
            r.printed.update(cx, |i, cx| i.set_value("", w, cx));
        }
        cx.notify();
    }

    fn save_source(&mut self, retain: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.chosen_ids(cx).is_none() {
            return self.fail(t("library-changed"), cx);
        }
        let Some(r) = self.reading.as_ref() else {
            return;
        };
        let Some(edit) = r.edit(self) else {
            return;
        };
        let value = if retain {
            edit.previous.value.clone()
        } else {
            Cell::Value(r.value.read(cx).value().to_string())
        };
        if !edit.field.spec.accepts(&value) || !matches!(value, Cell::Value(_)) {
            return self.fail(t("invalid"), cx);
        }
        let source = if let (Some(c), Some(pdf)) = (&r.pending, &r.material.active) {
            let Some(sha256) = &pdf.sha256 else {
                return self.fail(t("stale"), cx);
            };
            let printed = r.printed.read(cx).value().trim().to_owned();
            Some(Evidence {
                attachment_id: pdf.attachment.id,
                sha256: sha256.clone(),
                page: c.page,
                printed_page: (!printed.is_empty()).then_some(printed),
                range: c.range.clone(),
                quote: c.text.clone(),
                bounds: c.bounds,
            })
        } else {
            None
        };
        if r.pending.is_some() && source.is_none() {
            return self.fail(t("stale"), cx);
        }
        self.review_cell(
            edit.request(),
            value,
            w,
            cx,
            move |d, edit, value, w, cx| {
                d.write_source(edit, value, source, w, cx);
            },
        );
    }

    fn write_source(
        &mut self,
        edit: Box<data::CellEdit>,
        value: Cell,
        source: Option<Evidence>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = self.path.clone();
        self.busy = true;
        self.error.clear();
        let key = (edit.event.report, edit.field.id);
        let project = edit.event.project;
        let action = Operation::Cell(edit, value, source.map(Box::new));
        let writer = self.data.writer.take();
        let job = cx.background_spawn(async move {
            data::execute_with_writer(&path, Some(project), action, writer)
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = job.await;
            // Closing the application does not undo a completed transaction.
            let _ = this.update_in(cx, |d, w, cx| {
                d.busy = false;
                match result {
                    Err(e) => d.error = e,
                    Ok(mut data) => {
                        if d.original_edit(key.0, key.1).is_some() {
                            d.mode = Mode::Browse;
                            d.inputs.clear();
                        }
                        if data.reload_failed {
                            d.reading = None;
                            d.fail(t("refresh-error"), cx);
                            return;
                        }
                        if let Some(r) = &mut d.reading {
                            r.material.evidence = std::mem::take(&mut data.evidence);
                        }
                        d.data = data;
                        d.rebuild(cx);
                        d.propose(Some(key.1), None, false, w, cx);
                        d.data.message = t("saved").into();
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

impl Reading {
    fn edit(&self, d: &Desk) -> Option<Edit> {
        let row = d.member(self.material.target.work)?;
        let b = d.data.book.as_ref()?;
        let f = b.field(self.field?)?;
        if let Some(edit) = d.original_edit(row.latest.report, f.id) {
            return Some(edit.clone());
        }
        Some(Edit::new(row, f, b))
    }

    fn dirty(&self, cx: &App) -> bool {
        self.draft
            .changed(self.value.read(cx).value().as_ref(), self.pending.is_some())
    }

    pub(super) fn changed(&self, d: &Desk, cx: &App) -> bool {
        // Closing the whole window would also discard the form underneath it.
        self.dirty(cx)
            || matches!(&d.mode, Mode::Value(edit)
            if d.inputs[0].read(cx).value().as_ref() != cell_text(&edit.previous.value))
    }
    fn links(&self, f: FieldId, cx: &Context<Desk>) -> Div {
        let mut list = v_flex().gap_1();
        for (i, link) in self
            .material
            .evidence
            .iter()
            .enumerate()
            .filter(|(_, l)| l.field == f)
        {
            let e = &link.source;
            let mut label = format!("{}   p.{}", link.name, e.page);
            if let Some(p) = &e.printed_page {
                label.push_str(&format!("  ({p})"));
            }
            let target = Place::evidence(self.material.target.work, link);
            list = list.child(
                v_flex()
                    .gap_1()
                    .p_2()
                    .rounded_md()
                    .bg(rgb(TINT))
                    .when(link.stale, |v| {
                        v.child(div().text_color(rgb(ERROR)).child(t("recheck")))
                    })
                    .child(
                        button(("source", i), label, cx, move |d, w, cx| {
                            d.open_page(target.clone(), w, cx)
                        })
                        .disabled(link.stale),
                    )
                    .child(muted(e.quote.clone())),
            );
        }
        list
    }

    fn editor(&self, edit: &Edit, cx: &Context<Desk>) -> Div {
        let field = edit.field.id;
        let spec = &edit.field.spec;
        let existing = !matches!(edit.previous.value, Cell::Empty);
        let mut form = v_flex()
            .gap_2()
            .child(heading(format!("{}  {}", spec.name, spec.unit)));
        if !spec.description.is_empty() {
            form = form.child(muted(spec.description.clone()));
        }
        if existing {
            form = form
                .child(muted(format!(
                    "{}   {}",
                    t("current"),
                    match &edit.previous.value {
                        Cell::Missing => t("missing"),
                        Cell::NotApplicable => t("na"),
                        other => cell_text(other),
                    }
                )))
                .child(div().text_sm().text_color(rgb(ACCENT)).child(t("replace")));
        }
        if !self.notice.is_empty() {
            form = form.child(div().text_color(rgb(ERROR)).child(t(self.notice)));
        }
        let choices = if spec.kind == FieldKind::Check {
            vec!["true".into(), "false".into()]
        } else {
            spec.choices.clone()
        };
        let multiple = spec.kind == FieldKind::Multiple;
        form =
            form.child(Input::new(&self.value).aria_label(t("value")))
                .when(!choices.is_empty(), |v| {
                    v.child(h_flex().flex_wrap().gap_1().children(
                        choices.into_iter().enumerate().map(|(i, s)| {
                            button(("option", i), s.clone(), cx, move |d, w, cx| {
                                if let Some(r) = &d.reading {
                                    r.value.update(cx, |input, cx| {
                                        let text = if multiple {
                                            editor::toggle(input.value().as_ref(), &s)
                                        } else {
                                            s.clone()
                                        };
                                        input.set_value(text, w, cx);
                                    });
                                }
                            })
                        }),
                    ))
                });
        if self.pending.is_some() {
            form = form
                .child(muted(t("printed")))
                .child(Input::new(&self.printed).aria_label(t("printed")));
        }
        form.child(
            h_flex()
                .gap_2()
                .flex_wrap()
                .child(
                    button(
                        "save-source",
                        t(if self.pending.is_some() {
                            "confirm-source"
                        } else {
                            "save-value"
                        }),
                        cx,
                        |d, w, cx| d.save_source(false, w, cx),
                    )
                    .primary(),
                )
                .when(
                    self.pending.is_some()
                        && !self.draft.edited()
                        && matches!(edit.previous.value, Cell::Value(_)),
                    |v| {
                        v.child(button("only", t("add-source"), cx, |d, w, cx| {
                            d.save_source(true, w, cx)
                        }))
                    },
                )
                .child(
                    button("discard", t("discard"), cx, move |d, w, cx| {
                        d.propose(Some(field), None, false, w, cx)
                    })
                    .ghost(),
                ),
        )
        .child(self.links(field, cx))
    }

    fn form(&self, d: &Desk, cx: &Context<Desk>) -> Div {
        let mut panel = v_flex().gap_2().p_3().w_full();
        if self.material.stale {
            panel = panel.child(div().text_color(rgb(ERROR)).child(t("recheck")));
        }
        let Some(book) = d.data.book.as_ref() else {
            return panel.child(muted(t("outside")));
        };
        let Some(row) = d.member(self.material.target.work) else {
            return panel.child(muted(t("outside")));
        };
        panel = panel.child(muted(book.project.spec.name().to_owned()));
        if let Some(c) = &self.pending {
            panel = panel.child(
                v_flex()
                    .bg(rgb(TINT))
                    .p_2()
                    .child(muted(format!("{}   p.{}", t("pending-value"), c.page)))
                    .child(c.text.clone()),
            );
            if self.field.is_none() {
                panel = panel.child(button("discard", t("discard"), cx, |d, w, cx| {
                    d.propose(None, None, false, w, cx)
                }));
            }
        } else {
            panel = panel.child(muted(t("extract-help")));
        }
        if let Some(edit) = self.edit(d) {
            panel = panel.child(self.editor(&edit, cx));
        }
        let mut fields =
            v_flex()
                .gap_1()
                .child(muted(t(if self.quoted { "memo-field" } else { "fields" })));
        for (i, f) in book
            .fields
            .iter()
            .enumerate()
            .filter(|(_, f)| !f.spec.hidden && (!self.quoted || f.spec.kind == FieldKind::Text))
        {
            let id = f.id;
            let count = self
                .material
                .evidence
                .iter()
                .filter(|e| e.field == id)
                .count();
            let mut title = book.label(Column::Field(id));
            if count > 0 {
                title.push_str(&format!("  [{count}]"));
            }
            let value = book.value(row, Column::Field(id));
            fields = fields.child(
                div()
                    .id(("field-pick", i))
                    .cursor_pointer()
                    .rounded_md()
                    .p_2()
                    .border_1()
                    .border_color(rgb(LINE))
                    .hover(|s| s.bg(rgb(HOVER)))
                    .when(self.field == Some(id), |s| {
                        s.bg(rgb(TINT)).border_color(rgb(ACCENT))
                    })
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                    .child(muted(value).truncate())
                    .on_click(cx.listener(move |d, _, w, cx| {
                        if let Some(r) = &d.reading {
                            if r.field.is_some() && r.dirty(cx) {
                                return d.fail(t("finish"), cx);
                            }
                            d.propose(Some(id), r.pending.clone(), r.quoted, w, cx);
                        }
                    })),
            );
        }
        panel.child(fields)
    }

    fn nav(&self, d: &Desk, cx: &Context<Desk>) -> Div {
        let target = &self.material.target;
        let mut nav = h_flex()
            .gap_1()
            .px_2()
            .py_1()
            .w_full()
            .flex_shrink_0()
            .child(button("return", t("cancel"), cx, |d, _, cx| {
                d.leave_page(cx)
            }));
        if let Some(i) = target.hit {
            let total = d.search.count();
            nav = nav
                .child(
                    button("previous-hit", t("back-hit"), cx, move |d, w, cx| {
                        d.jump_hit(i.saturating_sub(1), w, cx)
                    })
                    .disabled(i == 0),
                )
                .child(format!("{} / {total}", i + 1))
                .child(
                    button("next-match", t("next-hit"), cx, move |d, w, cx| {
                        d.jump_hit(i + 1, w, cx)
                    })
                    .disabled(i + 1 >= total),
                );
        } else if let Some(i) = d.rows.iter().position(|r| r.work == target.work) {
            let total = d.rows.len();
            nav = nav
                .child(
                    button("previous-work", t("prev-paper"), cx, move |d, w, cx| {
                        d.jump_work(i.saturating_sub(1), w, cx)
                    })
                    .disabled(i == 0),
                )
                .child(format!("{} / {total}", i + 1))
                .child(
                    button("next-work", t("next-paper"), cx, move |d, w, cx| {
                        d.jump_work(i + 1, w, cx)
                    })
                    .disabled(i + 1 >= total),
                );
        }
        nav.child(
            div()
                .ml_2()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .child(self.material.title.clone()),
        )
    }

    pub(super) fn render(&self, d: &Desk, pane: ResearchPane, cx: &Context<Desk>) -> Div {
        let mut header = h_flex().gap_1().flex_wrap().flex_shrink_0().px_2();
        for (i, file) in self.material.sources.iter().enumerate() {
            let id = file.id;
            let work = file.work_id;
            let active = self
                .material
                .active
                .as_ref()
                .is_some_and(|a| a.attachment.id == id);
            header = header.child(
                button(("pdf", i), file.name.clone(), cx, move |d, w, cx| {
                    d.open_page(Place::file(work, id), w, cx)
                })
                .when(active, |b| b.primary())
                .disabled(file.missing),
            );
        }
        let mut left = v_flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .size_full()
            .overflow_hidden()
            .child(header);
        if let Some(reader) = &self.reader {
            left = left.child(div().w_full().flex_1().min_h_0().child(reader.clone()));
        } else {
            left = left.child(
                muted(t(if self.material.sources.is_empty() {
                    "no-file"
                } else {
                    "broken"
                }))
                .p_4(),
            );
        }
        let split = div()
            .w(px(ResearchPane::DIVIDER))
            .flex_shrink_0()
            .h_full()
            .bg(rgb(LINE))
            .cursor_col_resize()
            .hover(|s| s.bg(rgb(ACCENT)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|d, _, w, cx| {
                    d.resizing = true;
                    w.prevent_default();
                    cx.stop_propagation();
                    cx.notify();
                }),
            );
        let right = v_flex()
            .min_h_0()
            .min_w_0()
            .when(!d.error.is_empty(), |v| {
                v.child(div().p_2().text_color(rgb(ERROR)).child(d.error.clone()))
            })
            .when(!d.data.message.is_empty(), |v| {
                v.child(
                    div()
                        .p_2()
                        .text_color(rgb(ACCENT))
                        .child(d.data.message.clone()),
                )
            })
            .child(
                div()
                    .id("fields-scroll")
                    .track_scroll(&d.form_scroll)
                    .w_full()
                    .min_h_0()
                    .flex_1()
                    .overflow_y_scroll()
                    .child(self.form(d, cx)),
            );
        let panels = if let Some(width) = pane.fields(d.panel_width) {
            h_flex()
                .child(left)
                .child(split)
                .child(right.h_full().w(px(width)).flex_shrink_0())
        } else {
            v_flex()
                .child(left)
                .child(right.flex_1().w_full().border_t_1().border_color(rgb(LINE)))
        };
        let mut body = v_flex()
            .size_full()
            .child(self.nav(d, cx).when(pane.compact(), |nav| nav.flex_wrap()))
            .child(panels.min_h_0().flex_1().w_full())
            .capture_any_mouse_up(cx.listener(|d, e: &MouseUpEvent, _, cx| {
                if d.resizing && e.button == MouseButton::Left {
                    d.resizing = false;
                    cx.notify();
                }
            }));
        if d.resizing {
            let update = cx.listener(move |d, e: &MouseMoveEvent, _, cx| {
                if e.dragging()
                    && let Some(width) = pane.drag(e.position.x.into())
                {
                    d.panel_width = width;
                } else {
                    d.resizing = false;
                }
                cx.notify();
            });
            body = body.child(
                canvas(
                    |_, _, _| (),
                    move |_, _, window, _| {
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                            if phase.capture() {
                                update(event, window, cx);
                            }
                        });
                    },
                )
                .absolute()
                .size_0(),
            );
        }
        body
    }
}
impl Desk {
    fn jump_hit(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(hit) = self.search.hit(i) {
            self.open_page(Place::hit(i, hit), w, cx);
        }
    }
    pub(super) fn jump_work(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(row) = self.rows.get(i) {
            let field = self.reading.as_ref().and_then(|r| r.field);
            self.open_page(Place::paper(row.work, field), w, cx);
        }
    }
    pub(super) fn leave_page(&mut self, cx: &mut Context<Self>) {
        if self.reading.as_ref().is_some_and(|r| r.dirty(cx)) {
            return self.fail(t("finish"), cx);
        }
        self.reading = None;
        self.error.clear();
        self.data.message.clear();
        self.resizing = false;
        cx.notify();
    }
}
