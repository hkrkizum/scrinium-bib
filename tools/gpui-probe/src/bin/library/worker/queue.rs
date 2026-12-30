//! Keep the latest index request in FIFO order with all accepted writes.
//! Never hold the queue lock across database work or an event delivery.
use super::{Command, Failure};
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        mpsc::{self, SyncSender, TrySendError, sync_channel},
    },
};

const CAPACITY: usize = 16;

#[derive(Default)]
enum Search {
    #[default]
    Idle,
    Running,
    Superseded,
}

#[derive(Default)]
struct State {
    commands: VecDeque<Command>,
    search: Search,
    interrupt: Option<Box<dyn Fn() + Send>>,
}

pub(super) struct Sender {
    wake: SyncSender<()>,
    state: Arc<Mutex<State>>,
}

pub(super) struct Receiver {
    wake: mpsc::Receiver<()>,
    state: Arc<Mutex<State>>,
}

pub(super) fn channel() -> (Sender, Receiver) {
    // Only wakeups coalesce. Commands stay in the bounded FIFO even if the
    // sender is dropped before the worker gets a chance to drain them.
    let (send, receive) = sync_channel(1);
    let state = Arc::new(Mutex::new(State::default()));
    (
        Sender {
            wake: send,
            state: Arc::clone(&state),
        },
        Receiver {
            wake: receive,
            state,
        },
    )
}

impl Sender {
    pub(super) fn try_send(&self, command: Command) -> Result<(), Failure> {
        let mut state = self.state.lock().map_err(|_| Failure::Storage)?;
        let index = matches!(command, Command::Index(_));
        // Reserve one extra slot for the newest query. A burst of searches
        // cannot consume write capacity, or jump ahead of an accepted write.
        if !index
            && state
                .commands
                .iter()
                .filter(|item| !matches!(item, Command::Index(_)))
                .count()
                >= CAPACITY
        {
            return Err(Failure::Storage);
        }
        if matches!(self.wake.try_send(()), Err(TrySendError::Disconnected(_))) {
            return Err(Failure::Storage);
        }
        if index {
            state
                .commands
                .retain(|item| !matches!(item, Command::Index(_)));
            if matches!(state.search, Search::Running) {
                // The worker must acquire this same lock before starting any
                // other command. A delayed interrupt cannot reach a write.
                state.search = Search::Superseded;
                if let Some(stop) = &state.interrupt {
                    stop();
                }
            }
        }
        state.commands.push_back(command);
        Ok(())
    }
}

impl Receiver {
    pub(super) fn interrupt_with(&self, stop: impl Fn() + Send + 'static) {
        if let Ok(mut state) = self.state.lock() {
            state.interrupt = Some(Box::new(stop));
        }
    }

    pub(super) fn receive(&self) -> Option<Command> {
        loop {
            {
                let mut state = self.state.lock().ok()?;
                if let Some(command) = state.commands.pop_front() {
                    state.search = if matches!(command, Command::Index(_)) {
                        Search::Running
                    } else {
                        Search::Idle
                    };
                    return Some(command);
                }
            }
            self.wake.recv().ok()?;
        }
    }

    pub(super) fn finish_search(&self) -> bool {
        self.state
            .lock()
            .is_ok_and(|mut state| matches!(std::mem::take(&mut state.search), Search::Running))
    }
}
