//! Edit a report's repeated outcomes and independent risk judgments.
use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_round_trip_both_forms_without_interpreting_a_user_rubric() {
        for (kind, fields) in [
            (
                Kind::Risk,
                vec!["Team", "v2", "Speed", "Bias", "Unclear", "No criteria"],
            ),
            (
                Kind::Measurement,
                vec!["Control", "Day 1", "Change", "-0.12 (0.2)", "m/s"],
            ),
        ] {
            let value = kind.parse(&fields);
            assert_eq!(kind.labels().len(), fields.len());
            assert!(
                value
                    .as_ref()
                    .is_some_and(|v| Kind::of(v) == kind && inputs(v) == fields)
            );
            assert!(kind.parse(&[]).is_none());
        }
        assert!(
            Kind::Risk
                .parse(&["Local", "2", "Score", "Bias", "Low", " "])
                .is_none()
        );
        assert!(
            Kind::Measurement
                .parse(&["A", "Day 1", "N", "0", ""])
                .is_some()
        );
    }
}

use reference_application::{AppraisalStore, WorksheetStore};
use reference_domain::{
    appraisal::{Appraisal, Entry},
    worksheet::SavedEvidence,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Risk,
    Measurement,
}

impl Kind {
    fn of(value: &Appraisal) -> Self {
        match value {
            Appraisal::Risk { .. } => Self::Risk,
            Appraisal::Measurement { .. } => Self::Measurement,
        }
    }

    fn labels(self) -> &'static [&'static str] {
        match self {
            Self::Risk => &[
                "a-method",
                "a-version",
                "a-target",
                "a-domain",
                "a-judgment",
                "a-reason",
            ],
            Self::Measurement => &["a-arm", "a-time", "a-outcome", "a-value", "a-unit"],
        }
    }

    fn title(self) -> &'static str {
        t(match self {
            Self::Risk => "a-risk",
            Self::Measurement => "a-measure",
        })
    }

    fn parse(self, fields: &[&str]) -> Option<Appraisal> {
        let value = match (self, fields) {
            (Self::Risk, [method, version, target, domain, judgement, reason]) => Appraisal::Risk {
                method: method.to_string(),
                version: version.to_string(),
                target: target.to_string(),
                domain: domain.to_string(),
                judgement: judgement.to_string(),
                reason: reason.to_string(),
            },
            (Self::Measurement, [group, time, outcome, value, unit]) => Appraisal::Measurement {
                group: group.to_string(),
                time: time.to_string(),
                outcome: outcome.to_string(),
                value: value.to_string(),
                unit: unit.to_string(),
            },
            _ => return None,
        };
        value.valid().then_some(value)
    }
}

fn inputs(value: &Appraisal) -> Vec<&str> {
    match value {
        Appraisal::Risk {
            method,
            version,
            target,
            domain,
            judgement,
            reason,
        } => vec![method, version, target, domain, judgement, reason],
        Appraisal::Measurement {
            group,
            time,
            outcome,
            value,
            unit,
        } => vec![group, time, outcome, value, unit],
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Selection {
    None,
    Original,
    Current(usize),
}

struct Form {
    kind: Kind,
    previous: Option<usize>,
    selection: Selection,
}

enum State {
    Entries,
    Edit(Form),
    Remove(usize),
}

pub(super) struct Panel {
    row: ResearchRow,
    entries: Vec<Entry>,
    links: Vec<SavedEvidence>,
    state: State,
}

impl Panel {
    fn load(row: ResearchRow, db: &SqliteStore) -> Result<Self, String> {
        Ok(Self {
            entries: db.appraisals(&row.latest).map_err(data::explain)?,
            links: db.evidence(&row.latest).map_err(data::explain)?,
            row,
            state: State::Entries,
        })
    }
}

impl Desk {
    pub(super) fn open_appraisal(
        &mut self,
        row: ResearchRow,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.appraisal_job(row, w, cx, |_, _| Ok(false));
    }

    // Read the confirmed sources and check PDF digests off the UI thread.
    // A failed refresh after commit must not invite a duplicate submission.
    fn appraisal_job(
        &mut self,
        row: ResearchRow,
        w: &mut Window,
        cx: &mut Context<Self>,
        perform: impl FnOnce(&mut SqliteStore, &ResearchEvent) -> Result<bool, String> + Send + 'static,
    ) {
        if self.busy {
            return;
        }
        if self.chosen_ids(cx).is_none() || self.project() != Some(row.latest.project) {
            return self.fail(t("library-changed"), cx);
        }
        let path = self.path.clone();
        self.busy = true;
        self.error.clear();
        self.data.message.clear();
        let job = cx.background_spawn(async move {
            let mut db =
                SqliteStore::open_existing(&path).map_err(|_| t("db-error").to_string())?;
            let submitted = perform(&mut db, &row.latest)?;
            Ok::<_, String>((submitted, Panel::load(row, &db)))
        });
        cx.spawn_in(w, async move |desk, cx| {
            let result = job.await;
            // The window can close during an application shutdown.
            let _ = desk.update_in(cx, |d, w, cx| {
                d.busy = false;
                match result {
                    Ok((changed, Ok(panel))) => {
                        d.form(Mode::Appraisal(Box::new(panel)), &[], w, cx);
                        if changed {
                            d.data.message = t("saved").into();
                        }
                    }
                    Ok((true, Err(_))) => {
                        d.cancel(cx);
                        d.error = t("refresh-error").into();
                    }
                    Ok((false, Err(reason))) | Err(reason) => d.error = reason,
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn appraisal_back(&mut self, cx: &mut Context<Self>) -> bool {
        if let Mode::Appraisal(panel) = &mut self.mode
            && !matches!(panel.state, State::Entries)
        {
            panel.state = State::Entries;
            self.inputs.clear();
            self.error.clear();
            self.data.message.clear();
            cx.notify();
            return true;
        }
        false
    }

    fn appraisal_edit(
        &mut self,
        kind: Kind,
        previous: Option<usize>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(self.mode, Mode::Appraisal(_)) {
            return;
        }
        let Mode::Appraisal(mut panel) = std::mem::replace(&mut self.mode, Mode::Browse) else {
            return;
        };
        let selection = previous
            .and_then(|i| panel.entries[i].source.as_ref())
            .map_or(Selection::None, |link| {
                panel
                    .links
                    .iter()
                    .position(|e| !e.stale && e == link)
                    .map_or(Selection::Original, Selection::Current)
            });
        panel.state = State::Edit(Form {
            kind,
            previous,
            selection,
        });
        let initial: Vec<_> = previous.map_or_else(
            || vec![String::new(); kind.labels().len()],
            |i| {
                inputs(&panel.entries[i].value)
                    .into_iter()
                    .map(String::from)
                    .collect()
            },
        );
        self.form(
            Mode::Appraisal(panel),
            &initial.iter().map(String::as_str).collect::<Vec<_>>(),
            w,
            cx,
        );
    }

    fn appraisal_submit(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Mode::Appraisal(panel) = &self.mode else {
            return;
        };
        let row = panel.row.clone();
        match &panel.state {
            State::Edit(form) => {
                let fields: Vec<_> = (0..form.kind.labels().len())
                    .map(|i| self.value(i, cx))
                    .collect();
                let Some(value) = form
                    .kind
                    .parse(&fields.iter().map(String::as_str).collect::<Vec<_>>())
                else {
                    return self.fail(t("a-invalid"), cx);
                };
                let old = form.previous.map(|i| panel.entries[i].clone());
                let source = match form.selection {
                    Selection::None => None,
                    Selection::Original => old.as_ref().and_then(|e| e.source.clone()),
                    Selection::Current(i) => Some(panel.links[i].clone()),
                };
                self.appraisal_job(row, w, cx, move |db, member| {
                    db.save_appraisal(member, old.as_ref(), &value, source.as_ref())
                        .map_err(data::explain)?;
                    Ok(true)
                });
            }
            State::Remove(i) => {
                let old = panel.entries[*i].clone();
                self.appraisal_job(row, w, cx, move |db, member| {
                    db.delete_appraisal(member, &old).map_err(data::explain)?;
                    Ok(true)
                });
            }
            State::Entries => (),
        }
    }
}

fn location(source: &SavedEvidence) -> String {
    let mark = &source.source;
    let printed = mark
        .printed_page
        .as_ref()
        .map_or_else(String::new, |n| format!(" ({n})"));
    let quote = mark.quote.split_whitespace().collect::<Vec<_>>().join(" ");
    format!(
        "{}  p.{}{}   {}",
        source.name,
        mark.page,
        printed,
        quote.chars().take(100).collect::<String>()
    )
}

fn source_choice(
    current: Selection,
    choice: Selection,
    label: String,
    index: usize,
    cx: &Context<Desk>,
) -> Button {
    button(("appraisal-source", index), label, cx, move |d, _, cx| {
        if let Mode::Appraisal(panel) = &mut d.mode
            && let State::Edit(form) = &mut panel.state
        {
            form.selection = choice;
            cx.notify();
        }
    })
    .when(current == choice, |b| b.primary())
}

fn actions(label: &'static str, cx: &Context<Desk>) -> Div {
    h_flex()
        .gap_2()
        .child(
            button("save-entry", t(label), cx, |d, w, cx| {
                d.appraisal_submit(w, cx)
            })
            .primary(),
        )
        .child(
            button("discard-entry", t("discard"), cx, |d, _, cx| {
                d.appraisal_back(cx);
            })
            .ghost(),
        )
}

impl Panel {
    fn editor(&self, d: &Desk, form: &Form, cx: &Context<Desk>) -> Div {
        let mut body = v_flex()
            .w_full()
            .gap_2()
            .child(heading(form.kind.title()))
            .child(muted(t(if form.kind == Kind::Risk {
                "a-risk-hint"
            } else {
                "a-measure-hint"
            })));
        let labels = form.kind.labels();
        for (i, pair) in labels.chunks(2).enumerate() {
            body = body.child(
                h_flex().w_full().gap_2().children(
                    pair.iter()
                        .enumerate()
                        .map(|(offset, key)| d.input(i * 2 + offset, key).min_w_0().flex_1()),
                ),
            );
        }
        body = body
            .child(muted(t("a-sources")))
            .child(h_flex().child(source_choice(
                form.selection,
                Selection::None,
                t("a-none").into(),
                0,
                cx,
            )));
        if let Some(link) = form.previous.and_then(|i| self.entries[i].source.as_ref())
            && (link.stale || !self.links.contains(link))
        {
            let label = if link.stale {
                t("a-stale")
            } else {
                t("a-original")
            };
            body = body.child(h_flex().child(source_choice(
                form.selection,
                Selection::Original,
                format!("{label}  {}", location(link)),
                1,
                cx,
            )));
        }
        for (i, link) in self
            .links
            .iter()
            .enumerate()
            .filter(|(_, link)| !link.stale)
        {
            let field = d
                .data
                .book
                .as_ref()
                .and_then(|b| b.fields.iter().find(|f| f.id == link.field))
                .map_or("", |f| f.spec.name.as_str());
            body = body.child(h_flex().child(source_choice(
                form.selection,
                Selection::Current(i),
                format!("{}   {}", field, location(link)),
                i + 2,
                cx,
            )));
        }
        body.child(actions("save", cx))
    }

    fn row(&self, i: usize, entry: &Entry, cx: &Context<Desk>) -> Div {
        let kind = Kind::of(&entry.value);
        let labels = kind
            .labels()
            .iter()
            .zip(inputs(&entry.value))
            .filter(|(_, v)| !v.is_empty())
            .map(|(k, v)| {
                v_flex()
                    .gap_1()
                    .child(muted(t(k)))
                    .child(div().child(v.to_owned()))
            });
        let mut body = v_flex()
            .w_full()
            .gap_2()
            .p_3()
            .rounded_md()
            .border_1()
            .border_color(rgb(LINE))
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(kind.title()))
                    .child(button(("entry-edit", i), t("edit"), cx, move |d, w, cx| {
                        d.appraisal_edit(kind, Some(i), w, cx)
                    }))
                    .child(
                        button(("entry-remove", i), t("a-remove"), cx, move |d, _, cx| {
                            if let Mode::Appraisal(panel) = &mut d.mode {
                                panel.state = State::Remove(i);
                                d.data.message.clear();
                                d.error.clear();
                                cx.notify();
                            }
                        })
                        .ghost(),
                    ),
            )
            .child(h_flex().gap_4().flex_wrap().children(labels));
        if let Some(link) = &entry.source {
            let place = Place::appraisal(self.row.work, entry, link);
            body = body.child(
                h_flex()
                    .gap_2()
                    .child(
                        button(("entry-source", i), t("a-page"), cx, move |d, w, cx| {
                            d.open_page(place.clone(), w, cx)
                        })
                        .disabled(link.stale),
                    )
                    .when(link.stale, |b| {
                        b.child(div().text_color(rgb(ERROR)).child(t("a-stale")))
                    })
                    .child(muted(location(link))),
            );
        } else {
            body = body.child(muted(t("a-none")));
        }
        body
    }

    pub(super) fn render(&self, d: &Desk, cx: &Context<Desk>) -> Div {
        let top = v_flex()
            .gap_3()
            .w_full()
            .child(heading(t("a-title")))
            .child(self.row.title.clone());
        match &self.state {
            State::Entries => {
                let row = self.row.clone();
                let work = row.work;
                let refresh = row.clone();
                let bar = h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        button("new-measure", t("a-add-measure"), cx, |d, w, cx| {
                            d.appraisal_edit(Kind::Measurement, None, w, cx)
                        })
                        .primary(),
                    )
                    .child(button("new-risk", t("a-add-risk"), cx, |d, w, cx| {
                        d.appraisal_edit(Kind::Risk, None, w, cx)
                    }))
                    .child(button(
                        "open-entry-pdf",
                        t("a-extract"),
                        cx,
                        move |d, w, cx| d.open_page(Place::paper(work, None), w, cx),
                    ))
                    .child(button(
                        "entry-reload",
                        t("a-reload"),
                        cx,
                        move |d, w, cx| d.open_appraisal(refresh.clone(), w, cx),
                    ))
                    .child(
                        button("return-screen", t("cancel"), cx, move |d, w, cx| {
                            d.open_screen(row.clone(), w, cx)
                        })
                        .ghost(),
                    );
                top.child(bar).child(muted(t("a-hint"))).children(
                    self.entries
                        .iter()
                        .enumerate()
                        .map(|(i, e)| self.row(i, e, cx)),
                )
            }
            State::Edit(form) => top.child(self.editor(d, form, cx)),
            State::Remove(i) => {
                let entry = &self.entries[*i];
                top.child(heading(t("a-confirm")))
                    .child(inputs(&entry.value).join("   /   "))
                    .child(muted(t("a-remove-hint")))
                    .child(actions("a-remove", cx))
            }
        }
    }
}
