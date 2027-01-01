//! Alternate views share the active worksheet's complete filtered membership.
mod cards;
mod plot;
#[cfg(test)]
mod tests;
mod theme;

use super::*;
use crate::contracts::research::{ModelSelection, Proposal};
use crate::services::research::ScopeStamp;
use crate::services::semantic::atlas::{Output, Space};
use reference_domain::{
    analysis::{Label, Point, eligible, label, priority},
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
    session: crate::services::research::analysis::Session,
    source: Option<(Arc<ScopeStamp>, ModelSelection)>,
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
            session: Default::default(),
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

fn switch_label(space: &Space, lexical: bool) -> Option<&'static str> {
    if lexical {
        Some("atlas-auto")
    } else if matches!(space, Space::Model(_)) {
        Some("atlas-lexical")
    } else {
        None
    }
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
        let Some(book) = self.data.book.as_ref().filter(|_| !self.rows.is_empty()) else {
            p.session.cancel();
            return;
        };
        let Some(request) = p
            .session
            .prepare(&self.path, book, &self.rows, kind, p.lexical, p.groups)
        else {
            return;
        };
        p.positions = self
            .rows
            .iter()
            .enumerate()
            .map(|(i, row)| (row.work, i))
            .collect();
        let task = cx.background_spawn(async move { request.run().map_err(data::explain) });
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
