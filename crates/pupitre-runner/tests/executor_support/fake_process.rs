// SPDX-License-Identifier: MIT OR Apache-2.0
//! A fake `ProcessControl`. A child does what a script says: it writes bytes in the output file and
//! lines in the events file, then it ends after a delay or when the test says so. `SIGTERM` ends it,
//! unless the script ignores it. `SIGKILL` always ends it.

use std::collections::{BTreeMap, VecDeque};
use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pupitre_runner::process::{
    Child, Exit, Probe, ProcessControl, ProcessError, ProcessIdentity, SpawnSpec, StopSignal,
};
use tokio::sync::watch;

/// What a fake child does.
#[derive(Debug, Clone, Default)]
pub struct Script {
    /// Bytes for the output file, written at the start.
    pub output: Vec<u8>,
    /// Lines for the events file, written at the start. Each line gets a line end.
    pub events: Vec<String>,
    /// The end of the child: after the delay, with this exit. `None` waits for a signal or `finish`.
    pub exit: Option<(Duration, Exit)>,
    /// True when `SIGTERM` does nothing.
    pub ignore_term: bool,
    /// True when the spawn fails.
    pub fail_spawn: bool,
}

impl Script {
    /// A child that ends at once with the code 0.
    pub fn passes() -> Script {
        Script { exit: Some((Duration::ZERO, Exit::Code(0))), ..Script::default() }
    }

    /// A child that ends at once with this code.
    pub fn exits(code: u8) -> Script {
        Script { exit: Some((Duration::ZERO, Exit::Code(code))), ..Script::default() }
    }

    /// A child that runs until a signal or `finish`.
    pub fn runs() -> Script {
        Script::default()
    }
}

#[derive(Debug)]
struct State {
    ended: watch::Sender<Option<Exit>>,
    ignore_term: bool,
}

#[derive(Debug, Default)]
struct Inner {
    queue: VecDeque<Script>,
    next_pid: u32,
    children: BTreeMap<u32, Arc<State>>,
    spawned: Vec<SpawnSpec>,
    signals: Vec<(u32, StopSignal)>,
}

/// The fake process control. A clone shares the state.
#[derive(Debug, Clone, Default)]
pub struct FakeProcess {
    inner: Arc<Mutex<Inner>>,
    steps: Arc<Mutex<Vec<String>>>,
}

pub const BOOT: &str = "boot-1";

impl FakeProcess {
    pub fn new(steps: Arc<Mutex<Vec<String>>>) -> FakeProcess {
        FakeProcess { inner: Arc::default(), steps }
    }

    /// Give the script of the next spawn. With no script, a child passes at once.
    pub fn push(&self, script: Script) {
        self.inner.lock().unwrap().queue.push_back(script);
    }

    pub fn spawned(&self) -> Vec<SpawnSpec> {
        self.inner.lock().unwrap().spawned.clone()
    }

    pub fn signals(&self) -> Vec<(u32, StopSignal)> {
        self.inner.lock().unwrap().signals.clone()
    }

    /// A process that lives and that no `wait` follows: the child of a run before a restart.
    pub fn plant(&self, ignore_term: bool) -> ProcessIdentity {
        let mut inner = self.inner.lock().unwrap();
        inner.next_pid += 1;
        let pid = 4000 + inner.next_pid;
        let (ended, _) = watch::channel(None);
        inner.children.insert(pid, Arc::new(State { ended, ignore_term }));
        ProcessIdentity { pid, start_time: 77, boot_id: BOOT.to_string() }
    }

    /// End a process: the exit is only for a `wait`.
    pub fn finish(&self, pid: u32, exit: Exit) {
        if let Some(state) = self.inner.lock().unwrap().children.get(&pid) {
            state.ended.send_replace(Some(exit));
        }
    }
}

pub struct FakeChild {
    identity: ProcessIdentity,
    state: Arc<State>,
}

impl Child for FakeChild {
    fn identity(&self) -> &ProcessIdentity {
        &self.identity
    }

    async fn wait(&mut self) -> Result<Exit, ProcessError> {
        let mut rx = self.state.ended.subscribe();
        loop {
            if let Some(exit) = *rx.borrow_and_update() {
                return Ok(exit);
            }
            if rx.changed().await.is_err() {
                return Err(ProcessError("the fake child has no end".to_string()));
            }
        }
    }
}

impl ProcessControl for FakeProcess {
    type Child = FakeChild;

    fn spawn(&self, spec: &SpawnSpec) -> Result<FakeChild, ProcessError> {
        self.steps.lock().unwrap().push("spawn".to_string());
        let (script, pid, state) = {
            let mut inner = self.inner.lock().unwrap();
            let script = inner.queue.pop_front().unwrap_or_else(Script::passes);
            if script.fail_spawn {
                return Err(ProcessError("the fake spawn fails".to_string()));
            }
            inner.next_pid += 1;
            let pid = 4000 + inner.next_pid;
            let (ended, _) = watch::channel(None);
            let state = Arc::new(State { ended, ignore_term: script.ignore_term });
            inner.children.insert(pid, state.clone());
            inner.spawned.push(spec.clone());
            (script, pid, state)
        };
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&spec.output)
            .and_then(|mut f| f.write_all(&script.output))
            .map_err(|e| ProcessError(e.to_string()))?;
        // The events file is in the run folder, as the output file is. The current folder of a real child is the copy.
        let events = spec.output.with_file_name("events.jsonl");
        let mut text = String::new();
        for line in &script.events {
            text.push_str(line);
            text.push('\n');
        }
        std::fs::write(&events, text).map_err(|e| ProcessError(e.to_string()))?;
        if let Some((after, exit)) = script.exit {
            let state = state.clone();
            tokio::spawn(async move {
                tokio::time::sleep(after).await;
                state.ended.send_if_modified(|v| {
                    let first = v.is_none();
                    if first {
                        *v = Some(exit);
                    }
                    first
                });
            });
        }
        Ok(FakeChild { identity: ProcessIdentity { pid, start_time: 77, boot_id: BOOT.to_string() }, state })
    }

    fn probe(&self, identity: &ProcessIdentity) -> Probe {
        let inner = self.inner.lock().unwrap();
        match inner.children.get(&identity.pid) {
            Some(state) if identity.boot_id == BOOT && identity.start_time == 77 && state.ended.borrow().is_none() => {
                Probe::Alive
            }
            _ => Probe::Gone,
        }
    }

    fn signal(&self, identity: &ProcessIdentity, signal: StopSignal) -> Result<(), ProcessError> {
        let mut inner = self.inner.lock().unwrap();
        inner.signals.push((identity.pid, signal));
        if let Some(state) = inner.children.get(&identity.pid) {
            let ends = match signal {
                StopSignal::Term => !state.ignore_term,
                StopSignal::Kill => true,
            };
            if ends {
                let exit = match signal {
                    StopSignal::Term => Exit::Signal(15),
                    StopSignal::Kill => Exit::Signal(9),
                };
                state.ended.send_if_modified(|v| {
                    let first = v.is_none();
                    if first {
                        *v = Some(exit);
                    }
                    first
                });
            }
        }
        Ok(())
    }
}
