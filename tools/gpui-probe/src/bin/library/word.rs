//! Optional Windows integration. Never start the regular application worker
//! for a picker process, and never trust a database path on the command line.
#[path = "settings/word_state.rs"]
mod state;

use self::state::{Binding, verified};
use crate::word_picker::Selection;
use reference_storage::SqliteStore;
use reference_word::protocol::{Choice, Mode, Request};
use scrinium_word::{Reply, receive, registration};
use std::{cell::Cell, env, io, path::Path, rc::Rc, time::Duration};

const DLL: &[u8] = include_bytes!(env!("SCRINIUM_WORD_DLL"));

fn checked_binding(previous: Option<&Binding>) -> io::Result<Binding> {
    let binding = registration::binding()?;
    let exe = env::current_exe()?;
    if binding.0 != exe {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let stored = SqliteStore::word_identity(&binding.1).ok();
    if !verified(&binding, &exe, stored.as_deref(), previous) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(binding)
}

fn answer(request: &Request, reply: Reply, choice: Choice) -> io::Result<()> {
    let data = request
        .answer(&choice)
        .or_else(|_| request.answer(&Choice::Unavailable))
        .map_err(io::Error::other)?;
    reply.send(&data)
}

/// Accept one authenticated request and send only the approved public fields.
pub(crate) fn pick() -> io::Result<()> {
    let endpoint = env::args_os()
        .nth(2)
        .and_then(|s| s.into_string().ok())
        .ok_or(io::ErrorKind::InvalidInput)?;
    let (data, reply) = receive(&endpoint, Duration::from_secs(120))?;
    let request = Request::decode(&data).map_err(io::Error::other)?;
    let Ok(opened) = checked_binding(None) else {
        return answer(&request, reply, Choice::Unavailable);
    };
    let mode = request.mode();
    if mode == Mode::Pdf {
        let Some(paths) = crate::word_pdf::resolve(&opened.1, &opened.2, &request) else {
            return answer(&request, reply, Choice::Unavailable);
        };
        answer(&request, reply, Choice::Opened)?;
        crate::word_pdf::show(paths);
        return Ok(());
    }
    let initial = if mode == Mode::Edit {
        let Some(existing) = request
            .cluster()
            .and_then(|c| Selection::existing(&opened.1, &opened.2, c))
        else {
            return answer(&request, reply, Choice::Unavailable);
        };
        existing
    } else {
        Selection::default()
    };
    let result = Rc::new(Cell::new(None));
    let completion = result.clone();
    crate::word_picker::run(
        opened.1.clone(),
        request.document().to_owned(),
        request.position(),
        mode,
        initial,
        move |selected| {
            let choice = match selected {
                None => Choice::Cancelled,
                Some(selection) => match checked_binding(Some(&opened)) {
                    Ok(binding) => selection.choice(&binding.1, &binding.2, mode),
                    Err(_) => Choice::Unavailable,
                },
            };
            completion.set(Some(answer(&request, reply, choice)));
        },
    );
    result.take().ok_or(io::ErrorKind::BrokenPipe)?
}

#[derive(Clone, Copy)]
pub(crate) enum Action {
    Check,
    Install,
    Uninstall,
}

/// Execute outside the UI thread. The current library is bound only by an
/// explicit install or update. A status check never creates an identity.
pub(crate) fn manage(action: Action, database: &Path) -> Result<&'static str, &'static str> {
    let root = dirs::data_local_dir()
        .ok_or("word-setup-failed")?
        .join("Scrinium")
        .join("Word");
    let error = |e: io::Error| match e.kind() {
        io::ErrorKind::AlreadyExists => "word-setup-conflict",
        _ => "word-setup-failed",
    };
    if matches!(action, Action::Uninstall) {
        registration::uninstall(&root).map_err(error)?;
        return Ok("word-setup-removed");
    }
    let exe = env::current_exe().map_err(error)?;
    let db = std::path::absolute(database).map_err(error)?;
    if matches!(action, Action::Check) {
        registration::collect(&root).map_err(error)?;
        let active = registration::status(&root, DLL, &exe, &db).map_err(error)?;
        return Ok(
            if active && checked_binding(None).is_ok_and(|binding| binding.1 == db) {
                "word-setup-active"
            } else {
                "word-setup-inactive"
            },
        );
    }
    let identity = SqliteStore::bind_word(&db).map_err(|e| {
        if e.is_busy() {
            "word-setup-busy"
        } else {
            "word-setup-library"
        }
    })?;
    registration::install(&root, DLL, &exe, &db, &identity).map_err(error)?;
    Ok("word-setup-installed")
}
