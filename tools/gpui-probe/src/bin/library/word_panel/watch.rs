//! Saved manuscript changes only. The task owns the OS watcher and dies with its panel.
mod events;

use super::*;

/// Retains one subscription per preview window.
#[derive(Default)]
pub(super) struct Watch {
    path: PathBuf,
    _task: Option<gpui::Task<()>>,
}

impl Watch {
    /// Replace the previous task only when switching to a different source.
    pub(super) fn listen(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Panel>) {
        if self.path == path {
            return;
        }
        self.path = path.to_owned();
        let source = self.path.clone();
        let (tx, rx) = async_channel::bounded(1);
        let install = cx.background_spawn(async move { events::subscribe(&source, tx) });
        let path = self.path.clone();
        self._task = Some(cx.spawn_in(window, async move |panel, cx| {
            let Some(_guard) = install.await else {
                return; // Polling remains active on unsupported file systems.
            };
            while let Ok(mut last) = rx.recv().await {
                let marked = panel.update_in(cx, |this, _, cx| {
                    if this.source.as_ref() != Some(&path) || this.session.mode != Mode::Auto {
                        return false;
                    }
                    this.session.changed_on_disk();
                    // Do not miss a replacement preserving both length and mtime.
                    this.observed = None;
                    if !this.locked {
                        this.notify(label("reading"), false, cx);
                    }
                    true
                });
                if !matches!(marked, Ok(true)) {
                    continue;
                }
                loop {
                    let delay = Duration::from_millis(250).saturating_sub(last.elapsed());
                    cx.background_executor().timer(delay).await;
                    let Ok(next) = rx.try_recv() else { break };
                    last = next;
                }
                // The document window can be closed during the debounce timer.
                let _ = panel.update_in(cx, |this, window, cx| {
                    if this.source.as_ref() == Some(&path) {
                        this.session.settled();
                        if this.session.due() {
                            this.read(Trigger::Poll, window, cx);
                        }
                    }
                });
            }
        }));
    }
}
