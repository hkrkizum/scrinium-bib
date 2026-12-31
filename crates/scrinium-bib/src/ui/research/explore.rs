//! Alternate views share the active worksheet's complete filtered membership.
mod cards;
mod plot;
#[cfg(test)]
mod tests;
mod theme;

use super::*;
use crate::contracts::research::{ModelSelection, Proposal};
use crate::services::research::ScopeStamp;
use crate::services::semantic::atlas::{self, Job, Output, Space};
use reference_domain::{
    analysis::{Label, Point},
    relations::{Duplicate, Network, Relation},
};
use std::{collections::HashMap, sync::Arc};

pub(super) use self::theme::Assignment;

pub(super) const VIEWS: [(ViewKind, &str); 6] = [
    (ViewKind::Gallery, "gallery"),
    (ViewKind::Network, "atlas-net"),
    (ViewKind::Map, "atlas-map"),
    (ViewKind::Themes, "atlas-themes"),
    (ViewKind::Duplicates, "atlas-pairs"),
    (ViewKind::Priority, "atlas-priority"),
];

pub(super) fn draft_analysis(source: Option<&ViewSpec>, kind: ViewKind) -> ViewSpec {
    let mut spec = source.cloned().unwrap_or_else(|| ViewSpec::new("", kind));
    spec.kind = kind;
    spec.name.clear();
    spec
}

pub(super) struct Panel {
    pub quick: Option<ViewKind>,
    ticket: Arc<()>,
    source: Option<(ScopeStamp, ModelSelection)>,
    result: Option<Result<Output, String>>,
    positions: HashMap<ReferenceId, usize>,
    focus: Option<usize>,
    group: Option<Option<usize>>,
    groups: usize,
    density: bool,
    lexical: bool,
    page: usize,
    relation: Option<Relation>,
    bylines: bool,
}

impl Default for Panel {
    fn default() -> Self {
        Self {
            quick: None,
            ticket: Arc::new(()),
            source: None,
            result: None,
            positions: HashMap::new(),
            focus: None,
            group: None,
            groups: 4,
            density: false,
            lexical: false,
            page: 0,
            relation: None,
            bylines: false,
        }
    }
}

fn label(row: &ResearchRow) -> Label {
    match &row.latest.action {
        ResearchAction::Screened(a) => match a.decision() {
            Decision::Include => Label::Include,
            Decision::Exclude => Label::Exclude,
            Decision::Hold => Label::Hold,
        },
        ResearchAction::Joined => Label::Unreviewed,
        ResearchAction::Removed => Label::Hold,
    }
}

fn connections(book: &Book, rows: &[ResearchRow]) -> Vec<(ReferenceId, ReferenceId, String)> {
    let targets = rows
        .iter()
        .map(|r| (r.latest.report.citation_id(), r.work))
        .collect::<HashMap<_, _>>();
    let mut links = Vec::new();
    for f in book
        .fields
        .iter()
        .filter(|f| !f.spec.hidden && f.spec.kind == FieldKind::Reference)
    {
        for row in rows {
            if let Some(Cell::Value(id)) = book.cells.get(&(row.latest.report, f.id))
                && let Some(&to) = targets.get(id)
            {
                links.push((row.work, to, f.spec.name.clone()));
            }
        }
    }
    links
}

fn switch_label(space: &Space, lexical: bool) -> Option<&'static str> {
    if lexical {
        Some("atlas-auto")
    } else if matches!(space, Space::Model(_)) {
        Some("atlas-lexical")
    } else {
        None
    }
}

fn eligible(value: Option<&Cell>) -> bool {
    matches!(value, None | Some(Cell::Empty))
}

fn priority(points: &[Point]) -> Vec<usize> {
    let mut ranked = points
        .iter()
        .enumerate()
        .filter_map(|(i, p)| p.priority.map(|s| (i, s)))
        .collect::<Vec<_>>();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
    ranked.into_iter().map(|(i, _)| i).collect()
}

fn safe(value: &str) -> String {
    let mut s = value.replace(['\t', '\r', '\n'], " ");
    if s.trim_start().starts_with(['=', '+', '-', '@']) {
        s.insert(0, '\'');
    }
    s
}

impl Desk {
    pub(super) fn presentation(&self) -> ViewKind {
        self.atlas
            .quick
            .or_else(|| self.active_view().map(|v| v.spec.kind))
            .unwrap_or(ViewKind::Table)
    }

    pub(super) fn switch_analysis(&mut self, kind: Option<ViewKind>, cx: &mut Context<Self>) {
        self.atlas.quick = kind;
        self.page = 0;
        self.error.clear();
        self.data.message.clear();
        self.rebuild(cx);
        cx.notify();
    }

    pub(super) fn load_analysis(&mut self, cx: &mut Context<Self>) {
        self.load_gallery(cx);
        let kind = self.presentation();
        let p = &mut self.atlas;
        p.ticket = Arc::new(());
        p.result = None;
        p.source = None;
        p.page = 0;
        p.focus = None;
        p.group = None;
        p.positions.clear();
        p.relation = None;
        p.bylines = false;
        let Some(book) = self.data.book.as_ref() else {
            return;
        };
        if self.rows.is_empty() {
            return;
        }
        let job = match kind {
            ViewKind::Network => Job::Graph(connections(book, &self.rows)),
            ViewKind::Duplicates => Job::Pairs,
            ViewKind::Priority | ViewKind::Map | ViewKind::Themes => Job::Plot {
                labels: self.rows.iter().map(label).collect(),
                groups: p.groups,
            },
            _ => return,
        };
        let stamp = ScopeStamp::capture(book, true);
        let ids = self.rows.iter().map(|r| r.work).collect::<Vec<_>>();
        p.positions = ids.iter().enumerate().map(|(i, &id)| (id, i)).collect();
        let ticket = Arc::downgrade(&p.ticket);
        let lexical = p.lexical;
        let path = self.path.clone();
        let task = cx.background_spawn(async move {
            stamp.verify(&path).map_err(data::explain)?;
            if ticket.strong_count() == 0 {
                return Err(t("stale").to_string());
            }
            let model = ModelSelection::capture(&path, lexical).map_err(data::explain)?;
            let result =
                atlas::compute(&path, &ids, job, lexical).map_err(|_| t("db-error").to_string())?;
            stamp.verify(&path).map_err(data::explain)?;
            model.verify(&path).map_err(data::explain)?;
            Ok((result, stamp, model))
        });
        let ticket = Arc::downgrade(&p.ticket);
        cx.spawn(async move |desk, cx| {
            let result = task.await;
            // Closed windows and older jobs cannot publish results.
            let _ = desk.update(cx, |d, cx| {
                if ticket.strong_count() == 0 {
                    return;
                }
                d.atlas.result = Some(if d.chosen_ids(cx).is_none() {
                    Err(t("library-changed").into())
                } else {
                    result.map(|(result, stamp, model)| {
                        d.atlas.source = Some((stamp, model));
                        result
                    })
                });
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn analysis_tabs(&self, cx: &Context<Self>) -> Div {
        let mut bar = h_flex().gap_1().flex_wrap();
        for (kind, key) in VIEWS {
            bar = bar.child(
                button(key, t(key), cx, move |d, _, cx| {
                    d.switch_analysis(Some(kind), cx)
                })
                .when(self.presentation() == kind, |b| b.primary()),
            );
        }
        bar.when(self.atlas.quick.is_some(), |v| {
            v.child(
                button("atlas-back", t("atlas-back"), cx, |d, _, cx| {
                    d.switch_analysis(None, cx)
                })
                .ghost(),
            )
        })
    }

    pub(super) fn analysis_view(&self, cx: &Context<Self>) -> Div {
        let p = &self.atlas;
        let mut body = v_flex().gap_2().w_full();
        if self.rows.is_empty() {
            return body.child(muted(t("no-matches")));
        }
        let Some(result) = &p.result else {
            return body.child(muted(t("busy")));
        };
        let data = match result {
            Ok(data) => data,
            Err(e) => return body.child(div().text_color(rgb(ERROR)).child(e.clone())),
        };
        let mut line = h_flex()
            .gap_2()
            .flex_wrap()
            .child(button("atlas-copy", t("atlas-copy"), cx, |d, _, cx| {
                d.copy_analysis(cx)
            }))
            .child(muted(format!("{}  {}", self.rows.len(), t("works"))));
        if let Output::Plot { space, .. } | Output::Pairs { space, .. } = data {
            let text = match space {
                Space::Model(name) => name.split(" / ").next().unwrap_or_default(),
                Space::Incomplete => t("atlas-fallback"),
                Space::Lexical => "TF-IDF",
            };
            if let Some(key) = switch_label(space, p.lexical) {
                line = line.child(button("atlas-source", t(key), cx, |d, _, cx| {
                    d.atlas.lexical = !d.atlas.lexical;
                    d.load_analysis(cx);
                    cx.notify();
                }));
            }
            line = line.child(muted(text.to_owned()));
        }
        body = body.child(line);
        match data {
            Output::Graph(graph) => body.child(self.graph(graph, cx)),
            Output::Pairs {
                candidates,
                identifiers,
                ..
            } => body.child(self.pairs(candidates, identifiers, cx)),
            Output::Plot { points, .. } => body.child(match self.presentation() {
                ViewKind::Priority => self.queue(points, cx),
                ViewKind::Themes => self.themes(points, cx),
                _ => self.map(points, cx),
            }),
        }
    }
}
