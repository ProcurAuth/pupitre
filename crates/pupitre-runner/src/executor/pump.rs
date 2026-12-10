// SPDX-License-Identifier: MIT OR Apache-2.0
//! The pump of a run: it reads `output.log` and `events.jsonl`, scrubs them (4.26), and adds them to
//! the store in chunks (4.27).
//!
//! A `tick` adds at most one chunk of output and one chunk of events. The supervisor ticks each
//! second, so the store gets a chunk at most one time each second. `drain` adds all that remains
//! at the end of the run. The files stay on the runner node. After a restart (4.31), the pump reads
//! them again. A small file `progress.json` in the run folder keeps the place of the pump, so an
//! adopted run does not read the whole file again. Each write to the store carries the fence of the
//! lease term of the run (2.21).

use std::collections::{BTreeMap, VecDeque};
use std::fs::File;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use pupitre_core::ids::RunId;
use pupitre_core::json::{self, Json, Members, ReadLimits};
use pupitre_core::run::HostStats;
use pupitre_core::time::UtcMillis;
use pupitre_store::store::{AnyRunStore, RunStore};
use pupitre_store::types::{Fence, StoreError};

use crate::events::{CallbackEvent, EventReader, Refusal as ReaderRefusal, line_bound, read_line};
use crate::scrub::{Scrubber, StreamScrubber};

/// The most bytes of one chunk of output or of events (2.23, 4.27).
pub(crate) const CHUNK_BYTES: usize = 65_536;

/// The bounds of one pump (4.25, 4.27), and `playbooks.modules` (4.25).
#[derive(Debug, Clone)]
pub(crate) struct PumpLimits {
    pub max_log_bytes: u64,
    pub max_events: u64,
    pub max_event_bytes: usize,
    /// The bound of a line `stats` (4.27): `runner.max_hosts` x 512 + 65,536.
    pub max_stats_bytes: usize,
    pub modules: Arc<Vec<String>>,
}

/// The place of the pump after a flush, in `progress.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Progress {
    /// The offset in `output.log` where the stream scrubber starts again.
    pub out_offset: u64,
    /// The stored length of the output at that offset.
    pub out_stored: u64,
    /// The offset in `events.jsonl` of the next line.
    pub ev_offset: u64,
    /// The number of the last event of the lines before that offset.
    pub ev_seq: u64,
}

impl Progress {
    fn to_json(self) -> Json {
        let int = |v: u64| Json::Int(i64::try_from(v).unwrap_or(json::MAX_SAFE_INTEGER));
        Json::object([
            ("ev_offset", int(self.ev_offset)),
            ("ev_seq", int(self.ev_seq)),
            ("format", Json::Int(1)),
            ("out_offset", int(self.out_offset)),
            ("out_stored", int(self.out_stored)),
        ])
    }

    /// Read the file. A file that is absent or not valid gives `None`. The pump then starts at the
    /// start of the files and skips the bytes that the store already holds.
    pub(crate) fn read(path: &Path) -> Option<Progress> {
        let bytes = std::fs::read(path).ok()?;
        let value = json::parse(&bytes, ReadLimits::bytes(4096)).ok()?;
        let mut m = Members::of(&value).ok()?;
        let int = |m: &mut Members, n: &str| match m.take(n)? {
            Json::Int(i) => u64::try_from(i).ok(),
            _ => None,
        };
        if m.take("format") != Some(Json::Int(1)) {
            return None;
        }
        let progress = Progress {
            out_offset: int(&mut m, "out_offset")?,
            out_stored: int(&mut m, "out_stored")?,
            ev_offset: int(&mut m, "ev_offset")?,
            ev_seq: int(&mut m, "ev_seq")?,
        };
        m.finish().is_empty().then_some(progress)
    }
}

/// A store error that the pump gives back.
pub(crate) type PumpResult<T> = Result<T, StoreError>;

/// The cause of a stop with `module_refused` (4.25).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// A task whose module is not in `playbooks.modules`: the name of the task and the module, after
    /// the scrubber.
    Module { task: String, action: String },
    /// A line that the strict reader refuses and that can be a `task_start`: its length in bytes.
    Line { length: usize },
}

impl Refusal {
    /// The line of the output of the run that tells the cause.
    pub(crate) fn output_line(&self) -> String {
        match self {
            Refusal::Module { task, action } => format!(
                "the task \"{task}\" uses the module {action}, which is not in playbooks.modules: the run stops (4.25)"
            ),
            Refusal::Line { length } => format!(
                "the reader refuses a line of {length} bytes, and the line is not an event of another kind than task_start, so the runner cannot check its module: the run stops (4.25)"
            ),
        }
    }

    /// The module of the refusal, for the log event `run.module_refused` (6.30).
    pub(crate) fn action(&self) -> String {
        match self {
            Refusal::Module { action, .. } => action.clone(),
            Refusal::Line { .. } => String::new(),
        }
    }
}

pub(crate) struct Pump {
    store: Arc<AnyRunStore>,
    fence: Fence,
    id: RunId,
    limits: PumpLimits,
    scrub: Scrubber,
    run_folder: PathBuf,
    output_path: PathBuf,
    progress_path: PathBuf,
    // The output.
    stream: StreamScrubber,
    out_base: u64,
    out_read: u64,
    out_stored: u64,
    out_pending: Vec<u8>,
    out_skip: u64,
    out_truncated: bool,
    /// The length of `output.log` when the child ended (4.27): the pump reads up to it and no more.
    out_end: Option<u64>,
    // The events: the strict reader of 4.25 and 4.27, and the lines that it gave and the store does not hold yet.
    reader: EventReader,
    ev_queue: VecDeque<(u64, Vec<u8>)>,
    ev_truncated: bool,
    // The state for the record.
    progress: Progress,
    /// The first event `task_start` that stops the run (4.25).
    refused: Option<Refusal>,
}

/// How an adopted run starts the pump again (4.31): the place of the last flush, and the marks
/// `output_truncated` and `events_truncated` of the record.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Resume {
    pub progress: Option<Progress>,
    pub marks: (bool, bool),
}

impl Pump {
    /// A pump for a new run: the files are empty or absent. `stored_output` is the length of the
    /// output that the store already holds: the lines of the runner before the child, for example the
    /// reason of a failed plan.
    pub(crate) fn fresh(
        store: Arc<AnyRunStore>,
        fence: Fence,
        id: RunId,
        run_folder: &Path,
        scrub: Scrubber,
        limits: PumpLimits,
        stored_output: u64,
    ) -> Pump {
        let progress = Progress { out_stored: stored_output, ..Progress::default() };
        let pump = Pump::build(store, fence, id, run_folder, scrub, limits, progress, stored_output, 0, (false, false));
        // A restart before the first flush finds the place of the pump: the store holds `stored_output` bytes that the
        // file does not hold, and the adoption must not drop that many bytes of the output of the child.
        pump.save_progress();
        pump
    }

    /// A pump for an adopted run (4.31). The store tells the length of its output and the number of
    /// its events.
    pub(crate) async fn resume(
        store: Arc<AnyRunStore>,
        fence: Fence,
        id: RunId,
        run_folder: &Path,
        scrub: Scrubber,
        limits: PumpLimits,
        again: Resume,
    ) -> PumpResult<Pump> {
        let progress = again.progress.unwrap_or_default();
        let stored_len = store.read_output(&id, 0, 0).await?.length;
        // The events that the store holds above the place of the progress.
        let mut through = progress.ev_seq;
        loop {
            let page = store.read_events(&id, through, 1000).await?;
            match page.last() {
                Some(last) => through = last.seq,
                None => break,
            }
        }
        Ok(Pump::build(store, fence, id, run_folder, scrub, limits, progress, stored_len, through, again.marks))
    }

    #[allow(clippy::too_many_arguments)]
    fn build(
        store: Arc<AnyRunStore>,
        fence: Fence,
        id: RunId,
        run_folder: &Path,
        scrub: Scrubber,
        limits: PumpLimits,
        progress: Progress,
        stored_len: u64,
        stored_events: u64,
        marks: (bool, bool),
    ) -> Pump {
        let ev_truncated = marks.1 || stored_events >= limits.max_events;
        let reader = EventReader::resume_at(
            &run_folder.join("events.jsonl"),
            limits.max_event_bytes as u64,
            limits.max_stats_bytes as u64,
            limits.max_events,
            progress.ev_offset,
            progress.ev_seq,
            stored_events,
        );
        Pump {
            store,
            fence,
            id,
            limits,
            stream: StreamScrubber::new(scrub.clone()),
            scrub,
            run_folder: run_folder.to_path_buf(),
            output_path: run_folder.join("output.log"),
            progress_path: run_folder.join("progress.json"),
            out_base: progress.out_offset,
            out_read: progress.out_offset,
            out_stored: stored_len.max(progress.out_stored),
            out_pending: Vec::new(),
            out_skip: stored_len.saturating_sub(progress.out_stored),
            out_truncated: marks.0,
            out_end: None,
            reader,
            ev_queue: VecDeque::new(),
            ev_truncated,
            progress,
            refused: None,
        }
    }

    /// The first task that stops the run with `module_refused` (4.25).
    pub(crate) fn refused_module(&self) -> Option<&Refusal> {
        self.refused.as_ref()
    }

    /// True after the bound of the stored output (4.27).
    pub(crate) fn output_truncated(&self) -> bool {
        self.out_truncated
    }

    /// True after the bound of the stored events (4.27).
    pub(crate) fn events_truncated(&self) -> bool {
        self.ev_truncated || self.reader.truncated()
    }

    /// The child ended (4.27): note the lengths of `output.log` and `events.jsonl`. `drain` stores the bytes up to these
    /// lengths and no more, so a process that stays after the child and goes on to write cannot keep the run `running`.
    pub(crate) fn child_ended(&mut self) {
        self.out_end = Some(Self::file_len(&self.output_path));
        self.reader.end_at(Self::file_len(&self.run_folder.join("events.jsonl")));
    }

    /// The length of `events.jsonl` that [`Pump::child_ended`] noted (4.27).
    pub(crate) fn events_end(&self) -> Option<u64> {
        self.reader.end()
    }

    /// The counts of the last event `stats`.
    pub(crate) fn stats(&self) -> Option<&BTreeMap<String, HostStats>> {
        self.reader.stats()
    }

    fn read_at(path: &Path, offset: u64, max: usize) -> Vec<u8> {
        let Ok(file) = File::open(path) else { return Vec::new() };
        let mut buf = vec![0u8; max];
        match file.read_at(&mut buf, offset) {
            Ok(n) => {
                buf.truncate(n);
                buf
            }
            Err(_) => Vec::new(),
        }
    }

    fn file_len(path: &Path) -> u64 {
        std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
    }

    /// One step of the output: read at most one chunk of the file, then add one chunk to the
    /// store. The answer is true when the step moved something.
    async fn output_step(&mut self, finish: bool) -> PumpResult<bool> {
        let mut moved = false;
        if !self.out_truncated && self.out_pending.len() < CHUNK_BYTES {
            // After the end of the child, the file counts up to its noted length only (4.27).
            let file_end = match self.out_end {
                Some(end) => Self::file_len(&self.output_path).min(end),
                None => Self::file_len(&self.output_path),
            };
            if self.out_stored + self.out_pending.len() as u64 >= self.limits.max_log_bytes {
                // The bound of 4.27: the run goes on, the full output stays in the file.
                if file_end > self.out_read {
                    self.out_truncated = true;
                }
            } else {
                let room = match self.out_end {
                    Some(end) => usize::try_from(end.saturating_sub(self.out_read)).unwrap_or(usize::MAX),
                    None => CHUNK_BYTES,
                };
                let raw = Self::read_at(&self.output_path, self.out_read, CHUNK_BYTES.min(room));
                if !raw.is_empty() {
                    moved = true;
                    self.out_read += raw.len() as u64;
                    let mut scrubbed = self.stream.push(&raw);
                    self.take_skip(&mut scrubbed);
                    self.out_pending.extend_from_slice(&scrubbed);
                } else if finish {
                    let mut rest = self.stream.finish();
                    self.take_skip(&mut rest);
                    moved |= !rest.is_empty();
                    self.out_pending.extend_from_slice(&rest);
                }
                let room = self.limits.max_log_bytes.saturating_sub(self.out_stored);
                if self.out_pending.len() as u64 > room {
                    self.out_pending.truncate(usize::try_from(room).unwrap_or(usize::MAX));
                    self.out_truncated = true;
                }
            }
        }
        if !self.out_pending.is_empty() {
            let n = self.out_pending.len().min(CHUNK_BYTES);
            let chunk = self.out_pending[..n].to_vec();
            match self.store.append_output(&self.id, self.out_stored, &chunk, Some(&self.fence)).await {
                Ok(length) => self.out_stored = length,
                Err(StoreError::Conflict { .. }) => {
                    // A call that failed after the store kept the bytes: the length tells.
                    let length = self.store.read_output(&self.id, 0, 0).await?.length;
                    if length != self.out_stored + n as u64 {
                        return Err(StoreError::Conflict { current: None });
                    }
                    self.out_stored = length;
                }
                Err(e) => return Err(e),
            }
            self.out_pending.drain(..n);
            moved = true;
        }
        // A new stream can start at this offset only when no value covers a held byte (4.31).
        if self.out_pending.is_empty() && self.out_skip == 0 && self.stream.is_clear() {
            self.progress.out_offset = self.out_base + self.stream.decided();
            self.progress.out_stored = self.out_stored;
        }
        Ok(moved)
    }

    /// Drop the scrubbed bytes that the store already holds (4.31).
    fn take_skip(&mut self, scrubbed: &mut Vec<u8>) {
        if self.out_skip > 0 {
            let n = usize::try_from(self.out_skip).unwrap_or(usize::MAX).min(scrubbed.len());
            scrubbed.drain(..n);
            self.out_skip -= n as u64;
        }
    }

    /// Read the lines that the plugin wrote since the last read (4.27). The first refusal of 4.25 comes from the reader.
    fn events_read(&mut self, finish: bool) -> bool {
        let before = (self.reader.offset(), self.reader.counted());
        let Ok(polled) = self.reader.poll(UtcMillis::now(), &self.limits.modules, &self.scrub, finish) else {
            return false;
        };
        let moved = !polled.lines.is_empty() || (self.reader.offset(), self.reader.counted()) != before;
        for (n, line) in polled.lines.into_iter().enumerate() {
            self.ev_queue.push_back((polled.first_seq + n as u64, line));
        }
        if self.refused.is_none()
            && let Some(refusal) = self.reader.refusal()
        {
            let text = |t: &str| String::from_utf8_lossy(&self.scrub.scrub(t.as_bytes())).into_owned();
            self.refused = Some(match refusal {
                ReaderRefusal::Module(action) => {
                    Refusal::Module { task: text(self.reader.refused_task().unwrap_or_default()), action: text(action) }
                }
                ReaderRefusal::Unreadable => Refusal::Line { length: self.reader.refused_length() },
            });
        }
        self.save_events_place();
        moved
    }

    /// The place of the events in `progress.json`: a line start that no queued line follows (4.31).
    fn save_events_place(&mut self) {
        if self.ev_queue.is_empty() {
            self.progress.ev_offset = self.reader.line_start();
            self.progress.ev_seq = self.reader.counted();
        }
    }

    async fn events_flush(&mut self) -> PumpResult<bool> {
        if self.ev_queue.is_empty() {
            return Ok(false);
        }
        // At most one chunk of bytes, and one line at least.
        let mut count = 0;
        let mut bytes = 0;
        for (_, line) in &self.ev_queue {
            if count > 0 && bytes + line.len() > CHUNK_BYTES {
                break;
            }
            bytes += line.len();
            count += 1;
        }
        let first = self.ev_queue[0].0;
        let lines: Vec<Vec<u8>> = self.ev_queue.iter().take(count).map(|(_, b)| b.clone()).collect();
        match self.store.append_events(&self.id, first, &lines, Some(&self.fence)).await {
            Ok(()) => drop(self.ev_queue.drain(..count)),
            Err(StoreError::Conflict { .. }) => {
                // The store may hold the first lines already: drop them from the queue.
                let held =
                    self.store.read_events(&self.id, first - 1, u32::try_from(lines.len()).unwrap_or(u32::MAX)).await?;
                if held.is_empty() {
                    return Err(StoreError::Conflict { current: None });
                }
                drop(self.ev_queue.drain(..held.len().min(count)));
            }
            Err(e) => return Err(e),
        }
        self.save_events_place();
        Ok(true)
    }

    fn save_progress(&self) {
        let path = self.progress_path.with_extension("json.tmp");
        let bytes = json::to_canonical(&self.progress.to_json());
        if crate::disk::write_file(&path, &bytes, 0o600).is_ok() {
            let _ = std::fs::rename(&path, &self.progress_path);
        }
    }

    /// One tick: at most one chunk of output and one chunk of events (4.27).
    pub(crate) async fn tick(&mut self) -> PumpResult<()> {
        let before = self.progress;
        let out = self.output_step(false).await;
        if self.ev_queue.is_empty() {
            self.events_read(false);
        }
        let ev = self.events_flush().await;
        if self.progress != before {
            self.save_progress();
        }
        out?;
        ev?;
        Ok(())
    }

    /// Add all that remains: the end of the run (4.27). The stream scrubber ends too.
    pub(crate) async fn drain(&mut self) -> PumpResult<()> {
        loop {
            let moved_out = self.output_step(true).await?;
            let mut moved_ev = false;
            if self.ev_queue.is_empty() {
                moved_ev |= self.events_read(true);
            }
            moved_ev |= self.events_flush().await?;
            if !moved_out && !moved_ev {
                break;
            }
        }
        self.save_progress();
        Ok(())
    }
}

/// Read the last event `stats` of the file from the start, up to the length `end` (4.31). The length is the one that
/// [`Pump::child_ended`] noted, so a process that stays after the child and goes on to write cannot make the read longer.
/// A line that is not valid is ignored. A line above its bound ([`line_bound`]) is read through `take` up to its end and
/// skipped: the reader holds at most the largest bound and one byte of a line.
pub(crate) fn scan_stats(
    path: &Path,
    max_event_bytes: usize,
    max_stats_bytes: usize,
    end: u64,
) -> Option<BTreeMap<String, HostStats>> {
    scan_stats_counted(path, max_event_bytes, max_stats_bytes, end, &mut 0)
}

/// [`scan_stats`], and `held` gets the most bytes of a line that the reader held at one time. A test reads it.
fn scan_stats_counted(
    path: &Path,
    max_event_bytes: usize,
    max_stats_bytes: usize,
    end: u64,
    held: &mut usize,
) -> Option<BTreeMap<String, HostStats>> {
    use std::io::{BufRead, BufReader, Read};
    let file = File::open(path).ok()?;
    // The file counts up to the noted length only.
    let mut reader = BufReader::new(file.take(end));
    let largest = max_event_bytes.max(max_stats_bytes);
    let limit = u64::try_from(largest).unwrap_or(u64::MAX).saturating_add(1);
    let mut found = None;
    let mut line = Vec::new();
    loop {
        line.clear();
        match reader.by_ref().take(limit).read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        *held = (*held).max(line.len());
        if line.last() != Some(&b'\n') && line.len() as u64 >= limit {
            // The line is above the bound: skip the rest of it.
            loop {
                let (used, done) = match reader.fill_buf() {
                    Ok([]) | Err(_) => (0, true),
                    Ok(buf) => match buf.iter().position(|b| *b == b'\n') {
                        Some(at) => (at + 1, true),
                        None => (buf.len(), false),
                    },
                };
                reader.consume(used);
                if done {
                    break;
                }
            }
            continue;
        }
        let content = line.strip_suffix(b"\n").unwrap_or(&line);
        let bound = line_bound(content, max_event_bytes, max_stats_bytes);
        // A cheap test before the parse: the kind is in each line.
        if content.len() <= bound
            && content.windows(7).any(|w| w == b"\"stats\"")
            && let Some(CallbackEvent::Stats { hosts }) = read_line(content, bound)
        {
            found = Some(hosts);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use pupitre_store::conformance::harness::{Profile, RunHarness, holds, local_host, run_record};

    const PASSWORD: &[u8] = b"Tr0ub4dor&3xyz";

    fn limits() -> PumpLimits {
        PumpLimits {
            max_log_bytes: 1 << 20,
            max_events: 1000,
            max_event_bytes: 4096,
            max_stats_bytes: 4096,
            modules: Arc::new(Vec::new()),
        }
    }

    async fn stored(store: &AnyRunStore, id: &RunId) -> Vec<u8> {
        let length = store.read_output(id, 0, 0).await.unwrap().length;
        store.read_output(id, 0, u32::try_from(length).unwrap()).await.unwrap().bytes
    }

    struct Fixture {
        _harness: RunHarness,
        store: Arc<AnyRunStore>,
        record: pupitre_core::run::RunRecord,
        fence: Fence,
        dir: tempfile::TempDir,
    }

    async fn fixture() -> Fixture {
        let harness = RunHarness::open(Profile::Volume).await;
        let store = Arc::new(harness.reopen(&pupitre_store::conformance::harness::SECRET).await.unwrap());
        let record = run_record(1, &["web-01"]);
        store.create_run(&record, &holds(false, vec![local_host("web-01")], 100), None).await.unwrap();
        let seal = pupitre_store::types::SealKey { key_id: "e".repeat(64), public_key: [9; 32] };
        let fence = match store.acquire_lease("node", std::time::Duration::from_secs(30), &seal).await.unwrap() {
            pupitre_store::types::LeaseOutcome::Acquired { generation } => {
                Fence { holder: "node".to_string(), generation }
            }
            other => panic!("{other:?}"),
        };
        Fixture { _harness: harness, store, record, fence, dir: tempfile::tempdir().unwrap() }
    }

    impl Fixture {
        fn fresh(&self, scrub: &Scrubber) -> Pump {
            Pump::fresh(
                self.store.clone(),
                self.fence.clone(),
                self.record.id,
                self.dir.path(),
                scrub.clone(),
                limits(),
                0,
            )
        }

        async fn resume(&self, scrub: &Scrubber) -> Pump {
            let progress = Progress::read(&self.dir.path().join("progress.json"));
            let again = Resume { progress, marks: (false, false) };
            Pump::resume(
                self.store.clone(),
                self.fence.clone(),
                self.record.id,
                self.dir.path(),
                scrub.clone(),
                limits(),
                again,
            )
            .await
            .unwrap()
        }

        fn write(&self, name: &str, bytes: &[u8]) {
            std::fs::write(self.dir.path().join(name), bytes).unwrap();
        }

        async fn events(&self) -> Vec<String> {
            let page = self.store.read_events(&self.record.id, 0, 1000).await.unwrap();
            page.into_iter().map(|e| String::from_utf8(e.line).unwrap()).collect()
        }
    }

    /// 4.31: the progress of a flush must not start the stream again in the middle of a value. The pump flushes
    /// the output when a value starts in the decided bytes and ends in the held bytes. The pump that an adopted run
    /// builds from this progress would write the end of the value in clear.
    #[tokio::test]
    async fn p4_31_the_progress_never_cuts_a_value_in_two() {
        let fx = fixture().await;
        let scrub = Scrubber::new([PASSWORD]);
        let mut first = fx.fresh(&scrub);
        let mut text = b"AAAA".to_vec();
        text.extend_from_slice(PASSWORD);
        text.extend_from_slice(b"B");
        fx.write("output.log", &text);
        first.tick().await.unwrap();
        assert_eq!(stored(&fx.store, &fx.record.id).await, b"AAAA[secret]".to_vec());
        // The new pump of an adopted run reads the progress and the file again.
        text.extend_from_slice(b" end\n");
        fx.write("output.log", &text);
        let mut second = fx.resume(&scrub).await;
        second.drain().await.unwrap();
        let all = String::from_utf8(stored(&fx.store, &fx.record.id).await).unwrap();
        assert_eq!(all, "AAAA[secret]B end\n");
        assert!(!all.contains("r0ub4dor"), "{all}");
    }

    /// `scan_stats` over the whole file, as the pump noted its length.
    fn scan(path: &Path, max_event_bytes: usize, max_stats_bytes: usize) -> Option<BTreeMap<String, HostStats>> {
        scan_stats(path, max_event_bytes, max_stats_bytes, std::fs::metadata(path).unwrap().len())
    }

    const PLAY_A: &str = r#"{"v":1,"kind":"play_start","play":"a"}"#;
    const PLAY_B: &str = r#"{"v":1,"kind":"play_start","play":"b"}"#;
    const PLAY_C: &str = r#"{"v":1,"kind":"play_start","play":"c"}"#;

    /// 4.27, 4.31: the pump reads the events with the reader of the module `events`. The saved place is the start
    /// of a line: a line that has no end yet is read again, and the new pump numbers the lines as the first pump did.
    #[tokio::test]
    async fn p4_27_the_pump_saves_the_start_of_a_line_and_the_new_pump_goes_on_from_it() {
        let fx = fixture().await;
        let scrub = Scrubber::default();
        let mut first = fx.fresh(&scrub);
        let half = &PLAY_C[..20];
        fx.write("events.jsonl", format!("{PLAY_A}\n{PLAY_B}\n{half}").as_bytes());
        first.tick().await.unwrap();
        assert_eq!(fx.events().await.len(), 2);
        let place = Progress::read(&fx.dir.path().join("progress.json")).unwrap();
        assert_eq!(place.ev_offset, (PLAY_A.len() + PLAY_B.len() + 2) as u64, "the start of the open line");
        assert_eq!(place.ev_seq, 2);
        fx.write("events.jsonl", format!("{PLAY_A}\n{PLAY_B}\n{PLAY_C}\n").as_bytes());
        let mut second = fx.resume(&scrub).await;
        second.drain().await.unwrap();
        let events = fx.events().await;
        assert_eq!(events.len(), 3, "{events:?}");
        assert!(events[2].contains(r#""play":"c""#) && events[2].contains(r#""seq":3"#), "{events:?}");
    }

    /// 4.25, 4.27: a task with a module that `playbooks.modules` does not name stops the run, with the text of
    /// the task scrubbed. A secret in a stored line goes away, also in the JSON form.
    #[tokio::test]
    async fn p4_25_the_pump_refuses_a_module_and_scrubs_the_task_and_the_lines() {
        let fx = fixture().await;
        let scrub = Scrubber::new([PASSWORD]);
        let mut pump = fx.fresh(&scrub);
        let task = r#"{"v":1,"kind":"task_start","task":"use Tr0ub4dor&3xyz","action":"ansible.builtin.shell"}"#;
        fx.write("events.jsonl", format!("{PLAY_A}\n{task}\n").as_bytes());
        pump.tick().await.unwrap();
        match pump.refused_module() {
            Some(Refusal::Module { task, action }) => {
                assert_eq!(task, "use [secret]");
                assert_eq!(action, "ansible.builtin.shell");
            }
            other => panic!("{other:?}"),
        }
        let events = fx.events().await;
        assert_eq!(events.len(), 2);
        assert!(events.iter().all(|e| !e.contains("Tr0ub4dor")), "{events:?}");
        // A line that the reader refuses and that names a `task_start` stops the run too.
        let fx = fixture().await;
        let mut pump = fx.fresh(&scrub);
        fx.write("events.jsonl", br#"{"v":1,"kind":"task_start","task":1}"#.as_slice().iter().chain(b"\n").copied().collect::<Vec<u8>>().as_slice());
        pump.tick().await.unwrap();
        assert!(matches!(pump.refused_module(), Some(Refusal::Line { .. })));
    }

    /// 4.31: `scan_stats` reads a line through a bound. A line above `max_event_bytes` is skipped to its end, so
    /// the memory stays small, and the events around it still count.
    #[test]
    fn p4_31_scan_stats_skips_a_line_above_the_bound() {
        let stats = |ok: u64| {
            format!(
                r#"{{"v":1,"kind":"stats","hosts":{{"web-01":{{"changed":0,"failed":0,"ignored":0,"ok":{ok},"rescued":0,"skipped":0,"unreachable":0}}}}}}"#
            )
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("events.jsonl");
        let huge = format!(r#"{{"v":1,"kind":"stats","pad":"{}"}}"#, "x".repeat(300_000));
        let text = format!("{}\n{huge}\n{PLAY_A}\n{}\n{huge}\n", stats(3), stats(5));
        std::fs::write(&path, &text).unwrap();
        let found = scan(&path, 4096, 4096).unwrap();
        assert_eq!(found["web-01"].ok, 5, "the last valid stats before and after the huge lines");
        // A last line with no end, above the bound.
        std::fs::write(&path, format!("{}\n{}", stats(7), "y".repeat(10_000))).unwrap();
        assert_eq!(scan(&path, 4096, 4096).unwrap()["web-01"].ok, 7);
        // A line that has exactly the bound still counts.
        let exact = stats(9);
        std::fs::write(&path, format!("{exact}\n")).unwrap();
        assert_eq!(scan(&path, exact.len(), exact.len()).unwrap()["web-01"].ok, 9);
        assert!(scan(&path, exact.len() - 1, exact.len() - 1).is_none());
    }

    /// 4.25: the pump does not stop a run for a long `stats` line. The line is above `runner.max_event_bytes`, so
    /// the store keeps the event `invalid`, and the run goes on. The plugin writes the member `kind` first.
    #[tokio::test]
    async fn p4_25_the_pump_stops_nothing_for_a_long_stats_line() {
        let fx = fixture().await;
        let mut pump = fx.fresh(&Scrubber::default());
        let counts = r#"{"changed":0,"failed":0,"ignored":0,"ok":1,"rescued":0,"skipped":0,"unreachable":0}"#;
        let hosts: Vec<String> = (0..100).map(|i| format!(r#""web-{i:03}":{counts}"#)).collect();
        let stats = format!(r#"{{"kind":"stats","hosts":{{{}}},"v":1}}"#, hosts.join(","));
        assert!(stats.len() > limits().max_event_bytes, "the line is above the bound of the test");
        fx.write("events.jsonl", format!("{PLAY_A}\n{stats}\n").as_bytes());
        pump.tick().await.unwrap();
        assert!(pump.refused_module().is_none());
        let events = fx.events().await;
        assert_eq!(events.len(), 2, "{events:?}");
        assert!(events[1].contains(r#""kind":"invalid""#), "{events:?}");
    }

    /// 4.27: `drain` reads up to the lengths that `child_ended` noted. A process that stays after the child and
    /// goes on to write to `output.log` and `events.jsonl` cannot keep the run `running`.
    #[tokio::test]
    async fn p4_27_drain_stops_at_the_lengths_of_the_end_of_the_child() {
        let fx = fixture().await;
        let mut pump = fx.fresh(&Scrubber::default());
        fx.write("output.log", b"one\ntwo\n");
        fx.write("events.jsonl", format!("{PLAY_A}\n{PLAY_B}\n").as_bytes());
        pump.child_ended();
        // A process of the run that stays writes at once and for ever.
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let writer = {
            let (stop, dir) = (stop.clone(), fx.dir.path().to_path_buf());
            std::thread::spawn(move || {
                use std::io::Write;
                while !stop.load(std::sync::atomic::Ordering::SeqCst) {
                    for (name, text) in [("output.log", "late\n".to_string()), ("events.jsonl", format!("{PLAY_C}\n"))]
                    {
                        let file = std::fs::OpenOptions::new().append(true).open(dir.join(name));
                        if let Ok(mut file) = file {
                            let _ = file.write_all(text.as_bytes());
                        }
                    }
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
            })
        };
        let drained = tokio::time::timeout(std::time::Duration::from_secs(5), pump.drain()).await;
        stop.store(true, std::sync::atomic::Ordering::SeqCst);
        writer.join().unwrap();
        drained.expect("the drain ends").unwrap();
        assert_eq!(stored(&fx.store, &fx.record.id).await, b"one\ntwo\n".to_vec());
        let events = fx.events().await;
        assert_eq!(events.len(), 2, "{events:?}");
    }

    /// 4.27: a line that has no end at the noted length is taken as the last line, and the bytes after it stay.
    #[tokio::test]
    async fn p4_27_drain_takes_the_last_line_with_no_end_at_the_noted_length() {
        let fx = fixture().await;
        let mut pump = fx.fresh(&Scrubber::default());
        fx.write("output.log", b"one\ntw");
        fx.write("events.jsonl", PLAY_A.as_bytes());
        pump.child_ended();
        fx.write("output.log", b"one\ntwo more\n");
        fx.write("events.jsonl", format!("{PLAY_A}\n{PLAY_B}\n").as_bytes());
        pump.drain().await.unwrap();
        assert_eq!(stored(&fx.store, &fx.record.id).await, b"one\ntw".to_vec());
        assert_eq!(fx.events().await.len(), 1);
    }

    /// 4.27: a new pump writes `progress.json` at once. A restart before the first flush finds it, and the adopted
    /// run does not drop the bytes that the store holds before the child, for example the line of a failed plan.
    #[tokio::test]
    async fn p4_27_a_new_pump_writes_the_progress_at_once() {
        let fx = fixture().await;
        let pump = Pump::fresh(
            fx.store.clone(),
            fx.fence.clone(),
            fx.record.id,
            fx.dir.path(),
            Scrubber::default(),
            limits(),
            40,
        );
        let place = Progress::read(&fx.dir.path().join("progress.json")).expect("the file exists before any tick");
        assert_eq!(place, Progress { out_stored: 40, ..Progress::default() });
        drop(pump);
    }

    /// 4.31: `scan_stats` holds at most `max_event_bytes + 1` bytes of a line, also for a line of 100 times the
    /// bound.
    #[test]
    fn p4_31_scan_stats_holds_at_most_the_bound_and_one_byte() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("events.jsonl");
        let bound = 4096;
        let huge = format!(r#"{{"v":1,"kind":"stats","pad":"{}"}}"#, "x".repeat(100 * bound));
        std::fs::write(&path, format!("{huge}\n{PLAY_A}\n{huge}")).unwrap();
        let mut held = 0;
        let end = std::fs::metadata(&path).unwrap().len();
        assert!(scan_stats_counted(&path, bound, bound, end, &mut held).is_none());
        assert!(held > 0 && held <= bound + 1, "the reader held {held} bytes");
    }

    /// 4.31: `scan_stats` reads `events.jsonl` up to the length that the pump noted at the end of the child. A
    /// process that stays after the child and appends lines, also an event `stats`, cannot make the read longer. Before
    /// the change, the read went to the end of the file as it was at that time.
    #[test]
    fn p4_31_scan_stats_reads_only_to_the_noted_length() {
        let stats = |ok: u64| {
            format!(
                r#"{{"kind":"stats","hosts":{{"web-01":{{"changed":0,"failed":0,"ignored":0,"ok":{ok},"rescued":0,"skipped":0,"unreachable":0}}}},"v":1}}"#
            )
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("events.jsonl");
        let first = format!("{}\n", stats(3));
        std::fs::write(&path, format!("{first}{PLAY_A}\n")).unwrap();
        let noted = std::fs::metadata(&path).unwrap().len();
        // Bytes that a later process appends: a line `stats` and 1 MiB of lines.
        let mut more = format!("{}\n", stats(9)).into_bytes();
        more.extend(std::iter::repeat_n(b"{\"kind\":\"play_start\"}\n".as_slice(), 50_000).flatten());
        let mut file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        std::io::Write::write_all(&mut file, &more).unwrap();
        assert_eq!(
            scan_stats(&path, 4096, 4096, noted).unwrap()["web-01"].ok,
            3,
            "the line after the noted length is not read"
        );
        // A line that the noted length cuts is not a line.
        let cut = u64::try_from(first.len() + PLAY_A.len() + 10).unwrap();
        assert_eq!(scan_stats(&path, 4096, 4096, cut).unwrap()["web-01"].ok, 3);
        let inside = u64::try_from(first.len() - 20).unwrap();
        assert!(scan_stats(&path, 4096, 4096, inside).is_none(), "a cut stats line is not read");
        // With the length of the whole file, the last line wins.
        assert_eq!(scan(&path, 4096, 4096).unwrap()["web-01"].ok, 9);
        // The noted length zero reads nothing.
        assert!(scan_stats(&path, 4096, 4096, 0).is_none());
    }

    /// 4.27: `scan_stats` and the pump give a line `stats` its own bound too. The line is above
    /// `max_event_bytes` and inside `max_stats_bytes`. Before the change, the adopted run found no counts and ended with
    /// the reason `lost_exit`.
    #[test]
    fn p4_27_scan_stats_uses_the_stats_bound_for_a_line_that_starts_with_the_kind() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("events.jsonl");
        let counts = r#"{"changed":0,"failed":0,"ignored":0,"ok":1,"rescued":0,"skipped":0,"unreachable":0}"#;
        let hosts: Vec<String> = (0..100).map(|i| format!(r#""web-{i:03}":{counts}"#)).collect();
        let line = format!(r#"{{"kind":"stats","hosts":{{{}}},"v":1}}"#, hosts.join(","));
        assert!(line.len() > 4096 && line.len() < 65_536);
        std::fs::write(&path, format!("{line}\n")).unwrap();
        assert_eq!(scan(&path, 4096, 65_536).unwrap().len(), 100);
        assert!(scan(&path, 4096, 4096).is_none(), "above the stats bound");
        // A line that does not start with the kind has `max_event_bytes`.
        let moved = format!(r#"{{"v":1,"kind":"stats","hosts":{{{}}}}}"#, hosts.join(","));
        std::fs::write(&path, format!("{moved}\n")).unwrap();
        assert!(scan(&path, 4096, 65_536).is_none());
        assert_eq!(scan(&path, 65_536, 4096).unwrap().len(), 100);
    }

    /// 4.27: the pump reads a line `stats` above `max_event_bytes` with the bound of the line, stores it as an
    /// event `stats` and keeps the counts, so the run has its `stats` (4.28).
    #[tokio::test]
    async fn p4_27_the_pump_keeps_the_counts_of_a_stats_line_above_max_event_bytes() {
        let fx = fixture().await;
        let limits = PumpLimits { max_stats_bytes: 65_536, ..limits() };
        let mut pump = Pump::fresh(
            fx.store.clone(),
            fx.fence.clone(),
            fx.record.id,
            fx.dir.path(),
            Scrubber::default(),
            limits.clone(),
            0,
        );
        let counts = r#"{"changed":0,"failed":0,"ignored":0,"ok":1,"rescued":0,"skipped":0,"unreachable":0}"#;
        let hosts: Vec<String> = (0..100).map(|i| format!(r#""web-{i:03}":{counts}"#)).collect();
        let stats = format!(r#"{{"kind":"stats","hosts":{{{}}},"v":1}}"#, hosts.join(","));
        assert!(stats.len() > limits.max_event_bytes);
        fx.write("events.jsonl", format!("{PLAY_A}\n{stats}\n").as_bytes());
        pump.tick().await.unwrap();
        assert!(pump.refused_module().is_none());
        assert_eq!(pump.stats().map(BTreeMap::len), Some(100));
        let events = fx.events().await;
        assert!(events[1].contains(r#""kind":"stats""#), "{}", &events[1][..60]);
    }
}
