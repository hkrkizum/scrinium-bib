use notify::{
    Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher,
    event::{AccessKind, AccessMode},
};
use std::{path::Path, time::Instant};

fn affects(path: &Path, event: &Event) -> bool {
    let saved = match event.kind {
        EventKind::Access(kind) => kind == AccessKind::Close(AccessMode::Write),
        _ => true,
    };
    event.need_rescan() || (saved && event.paths.iter().any(|p| p == path))
}

/// Follow saves that replace the inode. Ignore our own read events.
pub(super) fn subscribe(
    path: &Path,
    tx: async_channel::Sender<Instant>,
) -> Option<RecommendedWatcher> {
    #[cfg(debug_assertions)]
    if std::env::var("SCRINIUM_TEST_NO_WATCH").as_deref() == Ok("1") {
        return None;
    }
    let source = path.to_owned();
    let mut watcher = notify::recommended_watcher(move |result: notify::Result<Event>| {
        let Ok(event) = result else {
            // Let the subscription owner rearm after a backend error.
            tx.close();
            return;
        };
        if affects(&source, &event) {
            // The receiver closes when the user changes files or closes the panel.
            let _ = tx.force_send(Instant::now());
        }
    })
    .ok()?;
    watcher
        .watch(path.parent()?, RecursiveMode::NonRecursive)
        .ok()?;
    Some(watcher)
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::{ModifyKind, RenameMode};

    #[test]
    fn atomic_saves_match_either_end_but_reading_and_office_lock_files_are_quiet() {
        let doc = Path::new("draft.docx");
        let temp = Path::new("~$draft.docx");
        let rename = EventKind::Modify(ModifyKind::Name(RenameMode::Both));
        for (a, b) in [(doc, temp), (temp, doc)] {
            assert!(affects(
                doc,
                &Event::new(rename).add_path(a.into()).add_path(b.into())
            ));
        }
        let write = EventKind::Modify(ModifyKind::Any);
        assert!(affects(doc, &Event::new(write).add_path(doc.into())));
        assert!(!affects(doc, &Event::new(write).add_path(temp.into())));
        let read = EventKind::Access(AccessKind::Close(AccessMode::Read));
        assert!(!affects(doc, &Event::new(read).add_path(doc.into())));
        let saved = EventKind::Access(AccessKind::Close(AccessMode::Write));
        assert!(affects(doc, &Event::new(saved).add_path(doc.into())));
    }
}
