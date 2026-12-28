//! The Word STA owns all COM references. A short-lived timer polls a
//! one-shot receiver only while the independent picker process is active.

use super::office::Target;
use crate::{
    execute::{self, Action},
    probe,
};
use reference_word::{
    Blocked, Session, Snapshot,
    protocol::{Choice, Mode, Request},
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::mpsc::{self, Receiver, TryRecvError},
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::HWND,
    System::Com::IDispatch,
    UI::WindowsAndMessaging::{
        IDYES, KillTimer, MB_DEFBUTTON2, MB_ICONWARNING, MB_OK, MB_YESNO, MessageBoxW, SetTimer,
    },
};
use windows_core::{HSTRING, w};

const TIMEOUT: Duration = Duration::from_secs(120);
const OFFLINE: Blocked = Blocked::Disconnected;

fn message(key: &str) -> &'static str {
    include_str!("../messages.tsv")
        .lines()
        .filter_map(|s| s.split_once('\t'))
        .find_map(|(k, v)| (k == key).then_some(v))
        .unwrap_or("Scrinium Word")
}

fn explanation(target: &Target, reason: Blocked) -> &'static str {
    if matches!(
        reason,
        Blocked::UnsupportedFields | Blocked::DocumentChanged
    ) && let Some(key) = target.diagnostic()
    {
        return message(key);
    }
    message(&format!("{reason:?}"))
}

fn dialog(text: &str, confirm: bool) -> bool {
    let style = if confirm {
        MB_YESNO | MB_DEFBUTTON2
    } else {
        MB_OK
    };
    let title = w!("Scrinium Word");
    let text = HSTRING::from(text);
    // SAFETY: Both UTF-16 buffers live until the modal call returns.
    unsafe { MessageBoxW(None, &text, title, style | MB_ICONWARNING) == IDYES }
}

#[derive(Default)]
pub(super) struct Bridge(RefCell<Option<Rc<Link>>>);

struct Link {
    application: IDispatch,
    live: Rc<Cell<bool>>,
    busy: Cell<bool>,
    sequence: Cell<u64>,
    session: RefCell<Session>,
    pending: RefCell<Option<(u64, Rc<Target>)>>,
}

struct Operation {
    link: Rc<Link>,
    id: u64,
    target: Rc<Target>,
    snapshot: Snapshot,
    recheck: Cell<Option<(usize, usize)>>,
}

struct Waiting {
    timer: usize,
    started: Instant,
    operation: Operation,
    mode: Mode,
    reply: Receiver<Result<Choice, Blocked>>,
}

thread_local! {
    static WAITING: RefCell<Option<Waiting>> = const {RefCell::new(None)};
}

impl Bridge {
    pub(super) fn connect(&self, application: IDispatch) {
        self.disconnect();
        self.0.replace(Some(Rc::new(Link {
            application,
            live: Rc::new(Cell::new(true)),
            busy: Cell::default(),
            sequence: Cell::default(),
            session: RefCell::default(),
            pending: RefCell::default(),
        })));
    }

    pub(super) fn disconnect(&self) {
        if let Some(link) = self.0.take() {
            link.live.set(false);
            let waiting = WAITING
                .with_borrow_mut(|slot| slot.take_if(|w| Rc::ptr_eq(&w.operation.link, &link)));
            if let Some(w) = waiting {
                stop(w.timer);
            }
        }
    }

    pub(super) fn command(&self, command: i32) {
        let Some(link) = self.0.borrow().clone() else {
            return;
        };
        if link.busy.replace(true) {
            dialog(message("Busy"), false);
            return;
        }
        match link.start(command) {
            Ok(true) => (), // Timer owns the operation.
            result => link.finish(result.map(|_| ())),
        }
    }
}

impl Link {
    fn check(&self) -> Result<(), Blocked> {
        self.live.get().then_some(()).ok_or(OFFLINE)
    }

    fn finish(&self, result: Result<(), Blocked>) {
        if let Err(reason) = result
            && self.live.get()
        {
            let text = if matches!(reason, Blocked::Reconcile(_)) {
                message("Pending")
            } else {
                message(&format!("{reason:?}"))
            };
            dialog(text, false);
        }
        self.busy.set(false);
    }

    fn start(self: &Rc<Self>, command: i32) -> Result<bool, Blocked> {
        let pending = self.pending.borrow().clone();
        if let Some((id, target)) = pending {
            if command != probe::REFRESH {
                return Err(Blocked::Reconcile(id));
            }
            let snapshot = match target
                .recovery_snapshot()
                .and_then(|s| s.check_readback().map(|()| s))
            {
                Ok(snapshot) => snapshot,
                Err(reason) => {
                    self.check()?;
                    dialog(
                        &format!(
                            "{}\n{}",
                            explanation(&target, reason),
                            message("StillPending")
                        ),
                        false,
                    );
                    return Ok(false);
                }
            };
            let text = format!(
                "{}\n{}\n{}  {} / {} / {}",
                target.name(),
                message("Recheck"),
                message("Counts"),
                snapshot.sources.len(),
                snapshot.citations.chunk_by(|a, b| a.0 == b.0).count(),
                snapshot.bibliographies
            );
            if dialog(&text, true) {
                self.check()?;
                if target.recovery_snapshot()? != snapshot {
                    return Err(Blocked::DocumentChanged);
                }
                self.session.borrow_mut().confirm(id)?;
                self.pending.take();
            }
            return Ok(false);
        }
        let id = self.sequence.get().checked_add(1).ok_or(Blocked::Replay)?;
        self.sequence.set(id);
        let target = Target::capture(&self.application)?.with_liveness(self.live.clone());
        let target = Rc::new(match command {
            probe::EDIT => target.at_citation(),
            probe::PDF => target.for_pdf(),
            _ => target,
        });
        let snapshot = match target.snapshot().and_then(|s| s.check_access().map(|()| s)) {
            Ok(snapshot) => snapshot,
            Err(reason) => {
                self.check()?;
                dialog(explanation(&target, reason), false);
                return Ok(false);
            }
        };
        self.check()?;
        let operation = Operation {
            link: self.clone(),
            id,
            target,
            snapshot,
            recheck: Cell::default(),
        };
        match command {
            probe::INSERT | probe::CORRECT | probe::EDIT | probe::PDF => {
                operation.pick(match command {
                    probe::INSERT => Mode::Insert,
                    probe::EDIT => Mode::Edit,
                    probe::PDF => Mode::Pdf,
                    _ => Mode::Correct,
                })?;
                Ok(true)
            }
            probe::BIBLIOGRAPHY => operation.write(Action::Bibliography).map(|()| false),
            probe::REFRESH => operation.write(Action::Refresh).map(|()| false),
            _ => Err(OFFLINE),
        }
    }
}

#[cfg(target_arch = "x86_64")]
fn select(request: Request) -> Result<Choice, Blocked> {
    let binding = crate::registration::binding().map_err(|_| OFFLINE)?;
    if request
        .cluster()
        .is_some_and(|c| c.works.iter().any(|w| w.record().library_id != binding.2))
    {
        return Err(Blocked::MissingSource);
    }
    let payload = request.encode().map_err(|_| OFFLINE)?;
    let bytes = crate::exchange(&binding.0, &payload, TIMEOUT).map_err(|_| OFFLINE)?;
    let choice = request.accept(&bytes).map_err(|_| OFFLINE)?;
    if crate::registration::binding().map_err(|_| OFFLINE)? != binding
        || matches!(&choice,Choice::Selected(work) if work.record().library_id!=binding.2)
        || matches!(&choice,Choice::Cite(c) if c.works.iter().any(|w|w.record().library_id!=binding.2))
    {
        return Err(OFFLINE);
    }
    Ok(choice)
}

#[cfg(not(target_arch = "x86_64"))]
fn select(_: Request) -> Result<Choice, Blocked> {
    Err(OFFLINE)
}

impl Operation {
    fn pick(self, mode: Mode) -> Result<(), Blocked> {
        if WAITING.with_borrow(Option::is_some) {
            return Err(Blocked::Busy);
        }
        let request = if self.target.editing() {
            let cluster = self.target.cluster(&self.snapshot)?;
            self.link.check()?;
            Request::existing(
                self.id,
                mode,
                self.target.name(),
                self.snapshot.start,
                cluster,
            )
        } else {
            Request::new(self.id, mode, self.target.name(), self.snapshot.start)
        }
        .map_err(|_| OFFLINE)?;
        let (sender, reply) = mpsc::channel();
        let started = Instant::now();
        std::thread::Builder::new()
            .spawn(move || {
                // Word can disconnect and discard the receiver at any time.
                let _ = sender.send(select(request));
            })
            .map_err(|_| OFFLINE)?;
        // SAFETY: The thread queue allocates an ID. The callback lives in
        // the pinned COM server, takes no caller pointers and runs here.
        let timer = unsafe { SetTimer(None, 0, 50, Some(tick)) };
        if timer == 0 {
            return Err(OFFLINE);
        }
        WAITING.set(Some(Waiting {
            timer,
            started,
            operation: self,
            mode,
            reply,
        }));
        Ok(())
    }

    fn chosen(&self, mode: Mode, choice: Choice) -> Result<(), Blocked> {
        self.link.check()?;
        match choice {
            Choice::Cite(cluster) if mode == Mode::Insert => self.write(Action::Cite(cluster)),
            Choice::Cite(cluster) if mode == Mode::Edit => self.write(Action::Edit(cluster)),
            Choice::Opened if mode == Mode::Pdf => Ok(()),
            Choice::Cite(_) | Choice::Opened => Err(OFFLINE),
            Choice::Cancelled => Ok(()),
            Choice::Unavailable if mode == Mode::Pdf => {
                dialog(message("NoPdf"), false);
                Ok(())
            }
            Choice::Unavailable if mode == Mode::Edit => Err(Blocked::ApprovalRequired),
            Choice::Unavailable => Err(OFFLINE),
            Choice::Selected(work) if mode == Mode::Insert => self.write(Action::Insert(work)),
            Choice::Selected(work) => {
                let diff = execute::differences(&self.target, &self.snapshot, &work)?;
                self.link.check()?;
                if diff.is_empty() {
                    dialog(message("Same"), false);
                } else if dialog(
                    &format!("{}\n{}\n\n{diff}", self.target.name(), message("Correct")),
                    true,
                ) {
                    return self.write(Action::Correct(work));
                }
                Ok(())
            }
        }
    }

    fn write(&self, action: Action) -> Result<(), Blocked> {
        self.link.check()?;
        let outcome = execute::commit_reviewed(
            &mut self.link.session.borrow_mut(),
            self.id,
            &self.target,
            &self.snapshot,
            action,
            |pairs| {
                pairs.iter().all(|pair| {
                    let title = pair
                        .title
                        .chars()
                        .filter(|c| !c.is_control())
                        .take(120)
                        .collect::<String>();
                    self.link.live.get()
                        && dialog(
                            &format!(
                                "{}\n{}\n{} {}    {} {}\n{}\n\n{}",
                                self.target.name(),
                                message("DuplicateSource"),
                                message("KeepTag"),
                                pair.keep,
                                message("RemoveTag"),
                                pair.remove,
                                title,
                                message("ApproveRemoval")
                            ),
                            true,
                        )
                })
            },
        );
        if let Err(interrupted) = outcome {
            if let Some((done, total)) = interrupted.progress {
                self.link
                    .pending
                    .replace(Some((self.id, self.target.clone())));
                if done + 1 == total && self.target.awaiting_readback() {
                    self.recheck.set(Some((done, total)));
                } else {
                    self.interrupted(interrupted.cause, done, total);
                }
            } else {
                return Err(interrupted.cause);
            }
        }
        Ok(())
    }

    fn interrupted(&self, cause: Blocked, done: usize, total: usize) {
        if self.link.live.get() {
            dialog(
                &format!(
                    "{}\n{}  {done} / {total}\n{}",
                    explanation(&self.target, cause),
                    message("Progress"),
                    message("Pending")
                ),
                false,
            );
        }
    }

    fn recheck_insert(&self, done: usize, total: usize) -> Result<(), Blocked> {
        self.link.check()?;
        if let Err(cause) = self.target.recheck_insert() {
            self.interrupted(cause, done, total);
        } else {
            self.link.check()?;
            self.link.session.borrow_mut().confirm(self.id)?;
            self.link.pending.take();
        }
        Ok(())
    }
}

fn stop(id: usize) {
    // SAFETY: Only a timer ID created by this STA reaches this call. A
    // queued callback after cancellation sees no corresponding operation.
    unsafe {
        let _ = KillTimer(None, id);
    }
}

fn poll(id: usize) {
    let ready = WAITING.with_borrow_mut(|slot| {
        let job = slot.as_ref().filter(|job| job.timer == id)?;
        if job.operation.recheck.get().is_some() {
            return Some((slot.take()?, None));
        }
        let reply = if job.started.elapsed() >= TIMEOUT {
            Err(OFFLINE)
        } else {
            match job.reply.try_recv() {
                Ok(answer) => answer,
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => Err(OFFLINE),
            }
        };
        Some((slot.take()?, Some(reply)))
    });
    if let Some((job, reply)) = ready {
        let op = &job.operation;
        let result = if let Some(reply) = reply {
            reply.and_then(|choice| op.chosen(job.mode, choice))
        } else if let Some((done, total)) = op.recheck.take() {
            op.recheck_insert(done, total)
        } else {
            Err(OFFLINE)
        };
        // Return to Word's message loop before one read-only verification.
        // Keep busy and pending set. The picker response is never replayed.
        if let Some((done, total)) = op.recheck.get()
            && op.link.live.get()
        {
            if WAITING.with_borrow(Option::is_none) {
                WAITING.set(Some(job));
                return;
            }
            op.interrupted(Blocked::Busy, done, total);
        }
        stop(id);
        op.link.finish(result);
    }
}

unsafe extern "system" fn tick(_: HWND, _: u32, id: usize, _: u32) {
    // Never unwind through Windows or retry a possibly attempted write.
    if std::panic::catch_unwind(|| poll(id)).is_err() {
        stop(id);
    }
}
