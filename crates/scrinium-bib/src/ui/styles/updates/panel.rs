//! Review, retry and stop local links without reopening the original paper.
use crate::services::operations::formatting::quarto::{Change, Command, Links};
use crate::services::publishing::{Link, Source, Status};
use crate::ui::styles::{Manager, label};
use crate::ui::theme::rgb;
use gpui::{Context, Window, div, prelude::*, px};
use gpui_kit::component::{
    Disableable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use std::path::PathBuf;

struct Panel {
    db: PathBuf,
    links: Vec<Link>,
    review: Option<(Link, String)>,
    status: String,
    busy: bool,
}

impl Manager {
    pub(in crate::ui::styles) fn manage_updates(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || window.has_active_dialog(cx) {
            return;
        }
        let panel = cx.new(|cx| {
            let mut state = Panel {
                db: self.db.clone(),
                links: Vec::new(),
                status: String::new(),
                review: None,
                busy: false,
            };
            state.submit(Command::List, cx);
            state
        });
        window.open_dialog(cx, move |dialog, _, cx| {
            let busy = panel.read(cx).busy;
            dialog
                .title(label("sync-title"))
                .centered()
                .w(px(780.))
                .overlay_closable(false)
                .close_button(!busy)
                .keyboard(!busy)
                .child(panel.clone())
        });
    }
}

impl Panel {
    fn present(&mut self, result: Links) {
        let mut review = None;
        let status = match result.change {
            Change::Listed => String::new(),
            Change::Stopped => label("sync-stopped").to_owned(),
            Change::Ran(link, status) => match status {
                Status::Same => label("sync-same").to_owned(),
                Status::Updated => label("sync-updated").to_owned(),
                Status::TrackingPending => label("sync-tracking-pending").to_owned(),
                Status::Review {
                    digest,
                    removed,
                    changed,
                } => {
                    review = Some((*link, digest));
                    let mut lines = Vec::new();
                    if !removed.is_empty() {
                        lines.push(format!("{} {}", label("sync-removed"), removed.join(", ")));
                    }
                    if !changed.is_empty() {
                        lines.push(label("sync-reassigned").to_owned());
                        for change in changed {
                            let before = change.previous.map_or_else(
                                || label("sync-unknown-owner").to_owned(),
                                |owner| format!("#{} {}", owner.id, owner.title),
                            );
                            lines.push(format!(
                                "{}  {} \u{2192} #{} {}",
                                change.key, before, change.next.id, change.next.title,
                            ));
                        }
                    }
                    lines.join("\n")
                }
            },
        };
        self.review = review;
        self.status = status;
        match result.links {
            Ok(links) => self.links = links,
            Err(key) => {
                self.links.clear();
                if !self.status.is_empty() {
                    self.status.push(' ');
                }
                self.status.push_str(label(key));
            }
        }
    }

    fn submit(&mut self, command: Command, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.review = None;
        self.status = label("quarto-checking").into();
        let db = self.db.clone();
        let task = cx.background_spawn(async move { command.run(&db) });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            // The library window may have closed while reading the file.
            let _ = view.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(result) => this.present(result),
                    Err(key) => this.status = label(key).into(),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.links.iter().cloned().enumerate().map(|(index, link)| {
            let target = match &link.source {
                Source::Fixed(_) => label("sync-fixed").to_owned(),
                Source::Paper(_) => label("sync-paper").to_owned(),
                Source::Live(origin) => format!("{} {}", label("sync-live"), origin.name()),
            };
            let description = format!(
                "{}   {}   {} {}",
                target,
                link.format.label(),
                link.count(),
                label("style-count")
            );
            let confirm = self
                .review
                .as_ref()
                .filter(|(current, _)| current == &link)
                .map(|(_, digest)| digest.clone());
            let run = link.clone();
            let caption = if confirm.is_some() {
                "sync-confirm"
            } else {
                "sync-run"
            };
            v_flex()
                .gap_1()
                .py_2()
                .child(link.path.display().to_string())
                .when(link.pending(), |row| row.child(label("repair36-waiting")))
                .child(
                    h_flex()
                        .gap_2()
                        .child(div().flex_1().min_w_0().truncate().child(description))
                        .child(
                            Button::new(("sync-run", index))
                                .small()
                                .primary()
                                .disabled(self.busy)
                                .label(label(caption))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.submit(Command::Run(run.clone(), confirm.clone()), cx)
                                })),
                        )
                        .child(
                            Button::new(("sync-stop", index))
                                .small()
                                .outline()
                                .disabled(self.busy)
                                .label(label("sync-stop"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.submit(Command::Stop(link.clone()), cx)
                                })),
                        ),
                )
        });
        v_flex()
            .gap_3()
            .text_size(px(14.))
            .w_full()
            .child(label("sync-help"))
            .child(
                div()
                    .id("sync-list")
                    .max_h(px(320.))
                    .overflow_y_scroll()
                    .when(self.links.is_empty() && !self.busy, |list| {
                        list.child(label("sync-empty"))
                    })
                    .children(rows),
            )
            .child(
                div()
                    .id("sync-status")
                    .max_h(px(115.))
                    .overflow_y_scroll()
                    .when(self.review.is_some(), |d| {
                        d.text_color(rgb(crate::ui::theme::ERROR))
                    })
                    .child(self.status.clone()),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("sync-list-again")
                            .small()
                            .outline()
                            .disabled(self.busy)
                            .label(label("sync-reload"))
                            .on_click(cx.listener(|this, _, _, cx| this.submit(Command::List, cx))),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("sync-close")
                            .small()
                            .ghost()
                            .disabled(self.busy)
                            .label(label("style-close"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
            )
    }
}
