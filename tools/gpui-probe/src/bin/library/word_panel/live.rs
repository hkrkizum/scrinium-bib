//! One set of readers per source. Their scroll positions survive a new snapshot.
use super::{
    reading::{Picked, Reader},
    *,
};
use crate::{
    theme::rgb,
    view::{ACCENT, ERROR},
};
use gpui::{Div, div, uniform_list};
use gpui_kit::component::{
    Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Tab {
    Body,
    Citations,
    References,
    Diagnostics,
    #[default]
    Pages,
}

pub(super) struct Live {
    tab: Tab,
    pub(super) body: Entity<Reader>,
    bibliography: Entity<Reader>,
}

impl Panel {
    pub(super) fn save_position(&self) {
        if let Some(path) = &self.source
            && self.live.is_some()
        {
            self.pages.remember(self.text_scale).save(path);
        }
    }

    pub(super) fn reset_source(&mut self, cx: &mut App) {
        self.save_position();
        self.pages.stop(cx);
        self.find.reset();
        self.live = None;
        self.text_scale = 100;
        self.pages = pages::Pages::default();
        self.details = details::Details::default();
        self.comparison = None;
        self.observed = None;
        self.session.invalidate();
        self.watch = watch::Watch::default();
    }

    pub(super) fn install(
        &mut self,
        preview: &Arc<Preview>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.details = details::Details::default();
        let Some(data) = &preview.reading else {
            self.pages.stop(cx);
            self.live = None;
            return;
        };
        if let Some(live) = &self.live {
            if live.tab == Tab::Pages {
                self.pages.show(preview.clone(), cx);
            }
            live.body.update(cx, |reader, cx| {
                reader.replace(data.body.clone(), window, cx)
            });
            live.bibliography.update(cx, |reader, cx| {
                reader.replace(data.bibliography.clone(), window, cx)
            });
            return;
        }
        if let Some(saved) = self.source.as_deref().and_then(pages::history::Saved::read) {
            self.pages.restore(saved);
            self.text_scale = saved.text_scale;
        }
        let body = cx.new(|cx| Reader::new(data.body.clone(), window, cx));
        cx.subscribe(&body, |this, owner, event: &Picked, cx| {
            if !this.session.current || !this.live.as_ref().is_some_and(|l| l.body == owner) {
                return;
            }
            this.pick_site(event.0, cx);
        })
        .detach();
        self.pages.show(preview.clone(), cx);
        self.live = Some(Live {
            tab: Tab::default(),
            body,
            bibliography: cx.new(|cx| Reader::new(data.bibliography.clone(), window, cx)),
        });
        self.text_size_changed(self.text_scale, cx);
    }

    pub(super) fn pick_site(&mut self, index: usize, cx: &mut Context<Self>) {
        if !self.session.current {
            return;
        }
        let site = self
            .comparison
            .as_ref()
            .and_then(|c| c.preview.reading.as_ref())
            .and_then(|data| data.sites.get(index));
        if let Some((target, works)) = self.target.as_ref().zip(site)
            && !works.is_empty()
        {
            self.details.pick(target, works.clone(), cx);
        }
    }

    fn switch(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if let Some(live) = &mut self.live {
            live.tab = tab;
            if tab == Tab::Pages {
                if let Some(c) = &self.comparison {
                    self.pages.show(c.preview.clone(), cx);
                }
            } else {
                self.pages.stop(cx);
            }
            cx.notify();
        }
    }

    pub(super) fn showing_body(&self) -> bool {
        self.live.as_ref().is_some_and(|l| l.tab == Tab::Body)
    }

    pub(super) fn go_to(&mut self, paragraph: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.details = details::Details::default();
        if self.showing_pages() {
            let range = self
                .find
                .active()
                .filter(|(p, _)| *p == paragraph)
                .map(|(_, r)| r);
            self.pages.seek(paragraph, range);
            cx.notify();
            return;
        }
        self.go_to_body(paragraph, window, cx);
    }

    pub(super) fn go_to_body(
        &mut self,
        paragraph: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.switch(Tab::Body, cx);
        if let Some(live) = &self.live {
            live.body.update(cx, |r, cx| r.jump(paragraph, window, cx));
        }
    }

    pub(super) fn showing_pages(&self) -> bool {
        self.live.as_ref().is_some_and(|l| l.tab == Tab::Pages)
    }

    pub(super) fn zoomable(&self) -> bool {
        self.live
            .as_ref()
            .is_some_and(|l| matches!(l.tab, Tab::Body | Tab::References | Tab::Pages))
    }

    pub(super) fn text_size_changed(&mut self, value: u16, cx: &mut Context<Self>) {
        self.text_scale = value;
        if let Some(live) = &self.live {
            for reader in [&live.body, &live.bibliography] {
                reader.update(cx, |r, cx| r.set_zoom(value, cx));
            }
        }
    }

    pub(super) fn tabs(&self, small: bool, cx: &Context<Self>) -> Div {
        let (Some(live), Some(data)) = (
            &self.live,
            self.comparison
                .as_ref()
                .and_then(|c| c.preview.reading.as_ref()),
        ) else {
            return div().flex_1().truncate().child(label("heading"));
        };
        let tabs = [
            (Tab::Pages, "preview-pages", "preview-pages"),
            (Tab::Body, "preview-body", "preview-body"),
            (Tab::Citations, "preview-citations", "short-citations"),
            (Tab::References, "bib-heading", "short-bib"),
            (
                Tab::Diagnostics,
                "preview-diagnostics",
                "preview-diagnostics",
            ),
        ];
        h_flex()
            .flex_1()
            .min_w_0()
            .gap_1()
            .children(tabs.map(|(tab, key, short)| {
                let active = live.tab == tab;
                let name = label(if small { short } else { key });
                let title = if tab == Tab::Diagnostics && !data.issues.is_empty() {
                    format!("{} {}", name, data.issues.len().min(9999))
                } else {
                    name.to_owned()
                };
                let tip = match tab {
                    Tab::Pages => "page-note",
                    Tab::Body => "body-tip",
                    _ => key,
                };
                Button::new(key)
                    .small()
                    .when(small, |b| b.compact())
                    .label(title)
                    .tooltip(label(tip))
                    .aria_selected(active)
                    .map(|button| {
                        if active {
                            button.primary()
                        } else {
                            button.ghost()
                        }
                    })
                    .on_click(cx.listener(move |panel, _, _, cx| panel.switch(tab, cx)))
            }))
    }

    pub(super) fn live_view(&self, c: &Comparison, small: bool, cx: &Context<Self>) -> Div {
        let (Some(live), Some(data)) = (&self.live, &c.preview.reading) else {
            return self.pair(c, small);
        };
        match live.tab {
            Tab::Body | Tab::Pages => {
                let drawer = self.details.view(cx);
                h_flex()
                    .size_full()
                    .items_stretch()
                    .when(!small || drawer.is_none(), |row| {
                        let content = div().flex_1().min_w_0().h_full();
                        if live.tab == Tab::Pages {
                            row.child(content.child(self.pages.view(self.find.active(), cx)))
                        } else {
                            row.child(content.child(live.body.clone()))
                        }
                    })
                    .when_some(drawer, |row, drawer| {
                        row.child(drawer.when(small, |d| d.w_full()).p_2())
                    })
            }
            Tab::Citations => self.pair(c, small),
            Tab::References if data.bibliography.paragraphs.is_empty() => {
                div().p_3().child(label("no-bibliography"))
            }
            Tab::References => div().size_full().child(live.bibliography.clone()),
            Tab::Diagnostics => self.diagnostics(c, cx).p_3(),
        }
    }

    fn diagnostics(&self, c: &Comparison, cx: &Context<Self>) -> Div {
        let count = c.preview.reading.as_ref().map_or(0, |r| r.issues.len());
        let summary = if c.preview.allowed.is_empty() {
            format!("{}\n{}", c.preview.report, c.preview.after)
        } else {
            c.preview.report.clone()
        };
        v_flex()
            .gap_2()
            .size_full()
            .child(
                div()
                    .id("diagnostic-text")
                    .max_h(px(if count > 0 { 95. } else { 220. }))
                    .overflow_y_scroll()
                    .p_2()
                    .child(gpui_kit::base::SelectableText::new("reason", summary)),
            )
            .when(count > 0, |body| {
                body.child(div().text_color(rgb(ACCENT)).child(label("jump-tip")))
                    .child(
                        uniform_list(
                            "docx-errors",
                            count,
                            cx.processor(|panel, range: std::ops::Range<usize>, _, cx| {
                                let Some(data) = panel
                                    .comparison
                                    .as_ref()
                                    .and_then(|c| c.preview.reading.as_ref())
                                else {
                                    return vec![];
                                };
                                range
                                    .filter_map(|idx| {
                                        let (n, reason) = data.issues.get(idx)?;
                                        let n = *n;
                                        let page = Button::new(("page-issue", idx))
                                            .small()
                                            .compact()
                                            .ghost()
                                            .label(label("preview-pages"))
                                            .on_click(cx.listener(move |panel, _, _, cx| {
                                                panel.details = details::Details::default();
                                                panel.switch(Tab::Pages, cx);
                                                let range = panel
                                                    .comparison
                                                    .as_ref()
                                                    .and_then(|c| c.preview.reading.as_ref())
                                                    .and_then(|d| d.body.paragraphs.get(n))
                                                    .and_then(|p| p.spans.iter().find(|s| s.error))
                                                    .map(|s| s.range.clone());
                                                panel.pages.seek(n, range);
                                            }));
                                        Some(
                                            h_flex()
                                                .w_full()
                                                .child(
                                                    div()
                                                        .id(("docx-issue", idx))
                                                        .flex_1()
                                                        .min_w_0()
                                                        .h(px(30.))
                                                        .px_2()
                                                        .truncate()
                                                        .cursor_pointer()
                                                        .text_color(rgb(ERROR))
                                                        .hover(|d| d.bg(rgb(0xf5f8fa)))
                                                        .child(format!(
                                                            "{} {}   {}",
                                                            label("paragraph"),
                                                            n + 1,
                                                            reason
                                                        ))
                                                        .on_click(cx.listener(
                                                            move |panel, _, window, cx| {
                                                                panel.go_to(n, window, cx);
                                                            },
                                                        )),
                                                )
                                                .child(page),
                                        )
                                    })
                                    .collect()
                            }),
                        )
                        .flex_1()
                        .min_h_0()
                        .w_full(),
                    )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_on_the_page_and_leave_manuscript_controls_collapsed() {
        assert!(matches!(Tab::default(), Tab::Pages));
        assert!(matches!(Tray::initial(true), Tray::Closed));
        assert!(matches!(Tray::initial(false), Tray::Settings));
        assert!(matches!(
            Tray::Closed.toggle(Tray::Settings),
            Tray::Settings
        ));
        assert!(matches!(Tray::Settings.toggle(Tray::Export), Tray::Export));
        assert!(matches!(Tray::Export.toggle(Tray::Export), Tray::Closed));
    }
}
