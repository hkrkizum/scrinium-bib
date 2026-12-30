//! Phase changes and relocation require explicit approval of the viewed project.
use super::{Action, LibraryView, button, label, store};
use crate::services::publishing::projects::{Project, Setting, Stage};
use gpui::{Context, Entity, PathPromptOptions, Window, div, prelude::*, px};
use gpui_kit::component::{
    Disableable as _, WindowExt as _,
    button::ButtonVariants as _,
    h_flex,
    input::{Input, InputState},
    v_flex,
};
use std::path::PathBuf;

fn caption(stage: Stage) -> &'static str {
    match stage {
        Stage::Writing => "phase-writing",
        Stage::Proof => "phase-proof",
        Stage::Archived => "phase-archive",
    }
}

struct Phase {
    owner: Entity<LibraryView>,
    project: Project,
    selected: Stage,
    destination: Entity<InputState>,
    relocate: bool,
    error: Option<&'static str>,
}

impl LibraryView {
    pub(super) fn phase_button(
        &self,
        p: &store::Project,
        disabled: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        button("phase-settings")
            .label(format!(
                "{}   {}",
                label("phase-settings"),
                label(caption(p.stage))
            ))
            .disabled(disabled)
            .on_click(cx.listener(|this, _, window, cx| {
                let Some(project) = this.writing.displayed().cloned() else {
                    return;
                };
                let owner = cx.entity();
                let destination = cx
                    .new(|cx| InputState::new(window, cx).placeholder(label("project-path-hint")));
                let form = cx.new(|_| Phase {
                    owner,
                    selected: project.stage,
                    project,
                    destination,
                    relocate: false,
                    error: None,
                });
                window.open_dialog(cx, move |dialog, _, _| {
                    dialog
                        .title(label("phase-settings"))
                        .centered()
                        .on_ok(|_, _, _| false)
                        .w(px(565.))
                        .child(form.clone())
                });
            }))
    }
}

impl Phase {
    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pick = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(label("phase-move").into()),
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = pick.await;
            // An abandoned picker must not switch a project's destination.
            let _ = view.update_in(cx, |this, window, cx| {
                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.first().and_then(|path| path.to_str()) {
                            this.destination.update(cx, |input, cx| {
                                input.set_value(path.to_owned(), window, cx)
                            });
                            this.error = None;
                        }
                    }
                    Ok(Ok(None)) => {}
                    _ => this.error = Some("phase-move-error"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let main = self.owner.read(cx);
        if main.writing.displayed() != Some(&self.project) || main.writing.busy() {
            self.error = Some("project-changed");
            cx.notify();
            return;
        }
        let setting = if self.relocate {
            let path = PathBuf::from(self.destination.read(cx).value().as_str());
            if !path.is_absolute() || self.destination.read(cx).is_composing() {
                self.error = Some("phase-move-error");
                cx.notify();
                return;
            }
            Setting::Relocate(path)
        } else {
            Setting::Stage(self.selected)
        };
        self.owner.update(cx, |main, cx| {
            main.action_on_project(Action::Set(setting), cx)
        });
        window.close_dialog(cx);
    }
}

impl Render for Phase {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .gap_3()
            .w_full()
            .text_size(px(14.))
            .child(self.project.name.clone())
            .child(self.project.path.display().to_string())
            .child(
                h_flex()
                    .gap_1()
                    .children(
                        [Stage::Writing, Stage::Proof, Stage::Archived].map(|stage| {
                            let b = button(caption(stage))
                                .disabled(
                                    self.project.stage == Stage::Archived && stage == Stage::Proof,
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.selected = stage;
                                    this.relocate = false;
                                    this.error = None;
                                    cx.notify();
                                }));
                            if self.selected == stage && !self.relocate {
                                b.primary()
                            } else {
                                b
                            }
                        }),
                    )
                    .child(button("phase-move").on_click(cx.listener(|this, _, _, cx| {
                        this.relocate = true;
                        this.error = None;
                        cx.notify();
                    }))),
            )
            .when(!self.relocate, |v| {
                v.child(label(match self.selected {
                    Stage::Writing => "phase-writing-help",
                    Stage::Proof => "phase-proof-help",
                    Stage::Archived => "phase-archive-help",
                }))
            })
            .when(self.relocate, |v| {
                v.child(label("phase-move-help"))
                    .child(
                        h_flex()
                            .gap_1()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(Input::new(&self.destination)),
                            )
                            .child(button("quarto-browse").on_click(
                                cx.listener(|this, _, window, cx| this.browse(window, cx)),
                            )),
                    )
                    .child(label("phase-move-note"))
            })
            .when_some(self.error, |v, key| v.child(label(key)))
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        button(if self.relocate {
                            "phase-move-apply"
                        } else {
                            "phase-apply"
                        })
                        .primary()
                        .disabled(!self.relocate && self.project.stage == self.selected)
                        .on_click(cx.listener(|this, _, window, cx| this.confirm(window, cx))),
                    )
                    .child(button("cancel").on_click(|_, window, cx| window.close_dialog(cx))),
            )
    }
}
