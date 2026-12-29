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
    #[default]
    Body,
    Citations,
    References,
    Diagnostics,
    Pages,
}

pub(super) struct Live {
    tab: Tab,
    body: Entity<Reader>,
    bibliography: Entity<Reader>,
}

impl Panel {
    pub(super) fn reset_source(&mut self) {
        self.live = None;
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
            self.pages.stop();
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
        let body = cx.new(|cx| Reader::new(data.body.clone(), window, cx));
        cx.subscribe(&body, |this, owner, event: &Picked, cx| {
            if !this.session.current || !this.live.as_ref().is_some_and(|l| l.body == owner) {
                return;
            }
            let site = this
                .comparison
                .as_ref()
                .and_then(|c| c.preview.reading.as_ref())
                .and_then(|data| data.sites.get(event.0));
            if let Some((target, works)) = this.target.as_ref().zip(site)
                && !works.is_empty()
            {
                this.details.pick(target, works.clone(), cx);
            }
        })
        .detach();
        self.live = Some(Live {
            tab: Tab::Body,
            body,
            bibliography: cx.new(|cx| Reader::new(data.bibliography.clone(), window, cx)),
        });
    }

    fn switch(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if let Some(live) = &mut self.live {
            live.tab = tab;
            if tab == Tab::Pages {
                if let Some(c) = &self.comparison {
                    self.pages.show(c.preview.clone(), cx);
                }
            } else {
                self.pages.stop();
            }
            cx.notify();
        }
    }

    pub(super) fn live_view(&self, c: &Comparison, cx: &Context<Self>) -> Div {
        let (Some(live), Some(data)) = (&self.live, &c.preview.reading) else {
            return self.pair(c);
        };
        let tabs = [
            (Tab::Body, "preview-body"),
            (Tab::Citations, "preview-citations"),
            (Tab::References, "bib-heading"),
            (Tab::Diagnostics, "preview-diagnostics"),
            (Tab::Pages, "preview-pages"),
        ];
        let bar = h_flex()
            .flex_shrink_0()
            .gap_2()
            .children(tabs.map(|(tab, key)| {
                let active = live.tab == tab;
                let title = if tab == Tab::Diagnostics && !data.issues.is_empty() {
                    format!("{} ({})", label(key), data.issues.len())
                } else {
                    label(key).to_owned()
                };
                Button::new(key)
                    .small()
                    .label(title)
                    .aria_selected(active)
                    .map(|b| if active { b.primary() } else { b.outline() })
                    .on_click(cx.listener(move |panel, _, _, cx| panel.switch(tab, cx)))
            }));
        let inner = match live.tab {
            Tab::Body => h_flex()
                .size_full()
                .items_stretch()
                .child(div().flex_1().min_w_0().h_full().child(live.body.clone()))
                .when_some(self.details.view(cx), |row, drawer| row.child(drawer)),
            Tab::Citations => self.pair(c),
            Tab::References if data.bibliography.paragraphs.is_empty() => {
                div().p_3().child(label("no-bibliography"))
            }
            Tab::References => div().size_full().child(live.bibliography.clone()),
            Tab::Diagnostics => self.diagnostics(c, cx),
            Tab::Pages => v_flex()
                .size_full()
                .gap_1()
                .child(div().text_size(px(12.)).child(label("page-note")))
                .child(self.pages.view(cx)),
        };
        v_flex()
            .gap_2()
            .w_full()
            .flex_1()
            .min_h_0()
            .child(bar)
            .child(
                div()
                    .w_full()
                    .min_h_0()
                    .flex_1()
                    .overflow_hidden()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(0xdce3e8))
                    .p_2()
                    .child(inner),
            )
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
                                        Some(
                                            div()
                                                .id(("docx-issue", idx))
                                                .w_full()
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
                                                        panel.switch(Tab::Body, cx);
                                                        if let Some(live) = &panel.live {
                                                            live.body.update(cx, |r, cx| {
                                                                r.jump(n, window, cx)
                                                            });
                                                        }
                                                    },
                                                )),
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
