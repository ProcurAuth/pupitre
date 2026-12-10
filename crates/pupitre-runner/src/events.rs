// SPDX-License-Identifier: MIT OR Apache-2.0
//! The lines of the callback plugin (4.25) and their stored form (4.27).
//!
//! The plugin is the file `callback/pupitre_events.py`. The binary holds its bytes in
//! [`crate::plan::EVENTS_PLUGIN`], with the step key of `plan/step_key.py` in place of its marker
//! line (10.9, `build.rs`). The runner writes them into each run folder (`child::run::write_plugin`).
//!
//! | Item | Role |
//! | --- | --- |
//! | [`read_line`] | One line of the plugin, read with the strict reader and the closed members of 4.25 |
//! | [`stored_line`] | The stored form: the line with `seq` and `t` (4.27) |
//! | [`task_allowed`] | The module check of 4.25 |
//! | [`EventReader`] | The reader of `<run>/events.jsonl` while the child runs (4.27) |

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use pupitre_core::folder::model::HostName;
use pupitre_core::json::{self, Json, Members, ReadLimits};
use pupitre_core::run::HostStats;
use pupitre_core::time::UtcMillis;

use crate::scrub::Scrubber;

/// The version of the line format: the member `v` (4.25).
pub const EVENT_VERSION: i64 = 1;

/// The longest text of `diff` or `message` (4.25).
pub const MAX_TEXT_BYTES: usize = 16_384;

/// The module of the task that ansible-core adds before the tasks of a role with an argument
/// specification (4.25).
pub const ARGUMENT_CHECK_MODULE: &str = "ansible.builtin.validate_argument_spec";

/// True for a step key of 10.9: 64 lower-case hexadecimal characters.
fn is_step_key(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The status of a host result (4.25).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostStatus {
    /// `ok`
    Ok,
    /// `changed`
    Changed,
    /// `failed`
    Failed,
    /// `skipped`
    Skipped,
    /// `unreachable`
    Unreachable,
}

impl HostStatus {
    /// The name of the status in a line.
    pub fn name(self) -> &'static str {
        match self {
            HostStatus::Ok => "ok",
            HostStatus::Changed => "changed",
            HostStatus::Failed => "failed",
            HostStatus::Skipped => "skipped",
            HostStatus::Unreachable => "unreachable",
        }
    }

    fn from_name(name: &str) -> Option<HostStatus> {
        [HostStatus::Ok, HostStatus::Changed, HostStatus::Failed, HostStatus::Skipped, HostStatus::Unreachable]
            .into_iter()
            .find(|s| s.name() == name)
    }
}

/// True when the module of an event `task_start` is in `playbooks.modules` of the runner node (4.25,
/// 6.13). The comparison is exact: the plugin gives the full name that Ansible resolves.
pub fn module_allowed(modules: &[String], action: &str) -> bool {
    modules.iter().any(|m| m == action)
}

/// True when the runner node permits the task of an event `task_start` (4.25): its module is in
/// `playbooks.modules`, or the event has `argument_check` and its module is
/// [`ARGUMENT_CHECK_MODULE`]. The mark permits no other module, and a task of the code that calls
/// this module needs it in `playbooks.modules`.
pub fn task_allowed(modules: &[String], action: &str, argument_check: bool) -> bool {
    module_allowed(modules, action) || (argument_check && action == ARGUMENT_CHECK_MODULE)
}

/// One line of the plugin, after the strict read (4.25).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallbackEvent {
    /// `playbook_start`
    PlaybookStart {
        /// The file name of the playbook.
        playbook: String,
        /// True in the mode `check`.
        check: bool,
    },
    /// `play_start`
    PlayStart {
        /// The name of the play.
        play: String,
    },
    /// `task_start`
    TaskStart {
        /// The name of the task.
        task: String,
        /// The full name of the module of the task, as Ansible resolves it (4.25).
        action: String,
        /// The step key of the task (10.9), when the plugin can make it.
        step: Option<String>,
        /// True for the task that ansible-core adds before the tasks of a role with an argument
        /// specification: the member `argument_check` (4.25).
        argument_check: bool,
    },
    /// `host_result`
    HostResult {
        /// The inventory name of the host.
        host: String,
        /// The name of the task.
        task: String,
        /// The status.
        status: HostStatus,
        /// The difference of the task.
        diff: Option<String>,
        /// The message of a failed or unreachable result.
        message: Option<String>,
        /// True when the plugin left out a text above 16,384 bytes.
        omitted: bool,
        /// The step key of the task (10.9), when the plugin can make it.
        step: Option<String>,
    },
    /// `stats`: the counts of each host.
    Stats {
        /// The counts, by host name.
        hosts: BTreeMap<String, HostStats>,
    },
}

fn count(n: u64) -> Json {
    Json::Int(i64::try_from(n).unwrap_or(json::MAX_SAFE_INTEGER).min(json::MAX_SAFE_INTEGER))
}

impl CallbackEvent {
    /// The members of the line, with `kind` and `v` (4.25). The runner adds `seq` and `t` (4.27).
    pub fn to_json(&self) -> Json {
        let mut m: BTreeMap<String, Json> = BTreeMap::new();
        let mut put = |k: &str, v: Json| {
            m.insert(k.to_string(), v);
        };
        put("v", Json::Int(EVENT_VERSION));
        match self {
            CallbackEvent::PlaybookStart { playbook, check } => {
                put("kind", Json::str("playbook_start"));
                put("playbook", Json::str(playbook.clone()));
                put("check", Json::Bool(*check));
            }
            CallbackEvent::PlayStart { play } => {
                put("kind", Json::str("play_start"));
                put("play", Json::str(play.clone()));
            }
            CallbackEvent::TaskStart { task, action, step, argument_check } => {
                put("kind", Json::str("task_start"));
                put("task", Json::str(task.clone()));
                put("action", Json::str(action.clone()));
                if let Some(key) = step {
                    put("step", Json::str(key.clone()));
                }
                if *argument_check {
                    put("argument_check", Json::Bool(true));
                }
            }
            CallbackEvent::HostResult { host, task, status, diff, message, omitted, step } => {
                put("kind", Json::str("host_result"));
                put("host", Json::str(host.clone()));
                put("task", Json::str(task.clone()));
                put("status", Json::str(status.name()));
                if let Some(d) = diff {
                    put("diff", Json::str(d.clone()));
                }
                if let Some(t) = message {
                    put("message", Json::str(t.clone()));
                }
                if *omitted {
                    put("omitted", Json::Bool(true));
                }
                if let Some(key) = step {
                    put("step", Json::str(key.clone()));
                }
            }
            CallbackEvent::Stats { hosts } => {
                put("kind", Json::str("stats"));
                let hosts = hosts.iter().map(|(name, s)| {
                    let counts = Json::object([
                        ("changed", count(s.changed)),
                        ("failed", count(s.failed)),
                        ("ignored", count(s.ignored)),
                        ("ok", count(s.ok)),
                        ("rescued", count(s.rescued)),
                        ("skipped", count(s.skipped)),
                        ("unreachable", count(s.unreachable)),
                    ]);
                    (name.clone(), counts)
                });
                put("hosts", Json::Obj(hosts.collect()));
            }
        }
        Json::Obj(m)
    }

    /// The step key of an event `task_start` or `host_result` (10.9), or `None`.
    pub fn step(&self) -> Option<&str> {
        match self {
            CallbackEvent::TaskStart { step, .. } | CallbackEvent::HostResult { step, .. } => step.as_deref(),
            _ => None,
        }
    }
}

fn stats_of(hosts: &Json) -> Option<BTreeMap<String, HostStats>> {
    hosts
        .as_object()?
        .iter()
        .map(|(h, v)| {
            HostName::parse(h).ok()?;
            let mut m = Members::of(v).ok()?;
            let stats = HostStats {
                changed: m.take("changed")?.as_u64()?,
                failed: m.take("failed")?.as_u64()?,
                ignored: m.take("ignored")?.as_u64()?,
                ok: m.take("ok")?.as_u64()?,
                rescued: m.take("rescued")?.as_u64()?,
                skipped: m.take("skipped")?.as_u64()?,
                unreachable: m.take("unreachable")?.as_u64()?,
            };
            m.finish().is_empty().then(|| (h.clone(), stats))
        })
        .collect()
}

fn text(m: &mut Members, name: &str) -> Option<String> {
    match m.take(name)? {
        Json::Str(t) => Some(t),
        _ => None,
    }
}

/// The optional member `step` (10.9): a key of 64 lower-case hexadecimal characters. Another value
/// makes the line not valid.
fn optional_step(m: &mut Members) -> Result<Option<String>, ()> {
    match m.take("step") {
        None => Ok(None),
        Some(Json::Str(t)) if is_step_key(&t) => Ok(Some(t)),
        Some(_) => Err(()),
    }
}

fn optional_text(m: &mut Members, name: &str) -> Result<Option<String>, ()> {
    match m.take(name) {
        None => Ok(None),
        Some(Json::Str(t)) if t.len() <= MAX_TEXT_BYTES => Ok(Some(t)),
        Some(_) => Err(()),
    }
}

/// Read one line of the plugin with the strict reader of 2.10 and the closed members of 4.25.
/// `None` means a line that is not valid: the runner then stores the event `invalid`.
pub fn read_line(line: &[u8], max_bytes: usize) -> Option<CallbackEvent> {
    let value = json::parse(line, ReadLimits::bytes(max_bytes)).ok()?;
    let mut m = Members::of(&value).ok()?;
    if m.take("v") != Some(Json::Int(EVENT_VERSION)) {
        return None;
    }
    let kind = text(&mut m, "kind")?;
    let event = match kind.as_str() {
        "playbook_start" => {
            let playbook = text(&mut m, "playbook")?;
            let Some(Json::Bool(check)) = m.take("check") else { return None };
            CallbackEvent::PlaybookStart { playbook, check }
        }
        "play_start" => CallbackEvent::PlayStart { play: text(&mut m, "play")? },
        "task_start" => CallbackEvent::TaskStart {
            task: text(&mut m, "task")?,
            action: text(&mut m, "action")?,
            step: optional_step(&mut m).ok()?,
            // The plugin writes the member only with the value `true` (4.25).
            argument_check: match m.take("argument_check") {
                None => false,
                Some(Json::Bool(true)) => true,
                Some(_) => return None,
            },
        },
        "host_result" => {
            let host = text(&mut m, "host")?;
            let task = text(&mut m, "task")?;
            let status = HostStatus::from_name(&text(&mut m, "status")?)?;
            let diff = optional_text(&mut m, "diff").ok()?;
            let message = optional_text(&mut m, "message").ok()?;
            let omitted = match m.take("omitted") {
                None => false,
                Some(Json::Bool(true)) => true,
                Some(_) => return None,
            };
            let step = optional_step(&mut m).ok()?;
            CallbackEvent::HostResult { host, task, status, diff, message, omitted, step }
        }
        "stats" => {
            let hosts = stats_of(&m.take("hosts")?)?;
            CallbackEvent::Stats { hosts }
        }
        _ => return None,
    };
    if !m.finish().is_empty() {
        return None;
    }
    Some(event)
}

/// The stored form of a line (4.27): the compact bytes of the members of the line, with `seq` and
/// `t`. `event` is `None` for a line that is not valid, and `length` is then the byte length of
/// that line. The member `step` stays as the plugin wrote it (4.27).
pub fn stored_line(event: Option<&CallbackEvent>, length: usize, seq: u64, t: UtcMillis) -> Vec<u8> {
    let mut value = match event {
        Some(e) => e.to_json(),
        None => Json::object([("kind", Json::str("invalid")), ("length", count(length as u64))]),
    };
    if let Json::Obj(map) = &mut value {
        map.insert("seq".to_string(), count(seq));
        map.insert("t".to_string(), Json::str(t.to_string()));
    }
    json::to_compact(&value)
}

/// The bytes that one poll reads from the file at most.
const READ_BYTES: usize = 1 << 20;

/// The first bytes of a line `stats`: the plugin writes the member `kind` first (4.25). The reader knows a line `stats`
/// from these bytes, so it can give the line its own bound (4.27).
pub const STATS_PREFIX: &[u8] = b"{\"kind\":\"stats\"";

/// The bytes `"kind":"task_start"`. A line of the plugin holds them only at the start of its own line `task_start`,
/// because a JSON string escapes each `"`. A refused line that holds them at any place stops the run (4.25).
pub const TASK_START_MARKER: &[u8] = b"\"kind\":\"task_start\"";

/// The bound of a line `stats`: `runner.max_hosts` x 512 + 65,536 bytes (4.27). A host entry of the line is at most about
/// 340 bytes: a name of 253 bytes and seven counts.
pub fn stats_line_bound(max_hosts: u32) -> u64 {
    u64::from(max_hosts) * 512 + 65_536
}

/// The bound of a line, from its first bytes (4.27): a line that starts with [`STATS_PREFIX`] has `max_stats_bytes`, and
/// each other line has `max_event_bytes`.
pub fn line_bound(start: &[u8], max_event_bytes: usize, max_stats_bytes: usize) -> usize {
    if start.starts_with(STATS_PREFIX) { max_stats_bytes } else { max_event_bytes }
}

/// The first refused task of a run (4.25): the run stops with the reason `module_refused`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The module of a `task_start` is not in `playbooks.modules`.
    Module(String),
    /// A line that the strict reader refused and that can be a `task_start`: the module is not readable. The line
    /// does not start with the kind of another event (4.25).
    Unreadable,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::Module(action) => write!(f, "the module {action:?} is not in playbooks.modules"),
            Refusal::Unreadable => f.write_str("the reader refused a line that can be a task_start"),
        }
    }
}

/// True when a line that the strict reader refused stops the run (4.25). The plugin writes the member `kind` first, so
/// each of its lines starts with `{"kind":"<kind>"`. The runner node reads the kind at the start of the line, and it
/// never parses the rest of a refused line. Only a line that starts with the name of a kind other than `task_start`
/// stops nothing. Each other refused line fails closed, because the runner node cannot read its module: a line that
/// starts with another text, a name with a byte other than a lower-case letter or `_` (an escape), and a start that
/// ends inside the name. `line` is the kept start of the line: at most `runner.max_event_bytes` bytes. The reader also
/// stops the run for a refused line that holds [`TASK_START_MARKER`] at any place (the field `marker`).
fn refused_line_stops_run(line: &[u8]) -> bool {
    const START: &[u8] = b"{\"kind\":\"";
    let Some(rest) = line.strip_prefix(START) else { return true };
    let Some(end) = rest.iter().position(|b| *b == b'"') else { return true };
    let name = &rest[..end];
    if name.is_empty() || !name.iter().all(|b| b.is_ascii_lowercase() || *b == b'_') {
        return true;
    }
    name == b"task_start"
}

/// What one poll found (4.27).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Polled {
    /// The stored lines, scrubbed, without the line end. The first has the number `first_seq`.
    pub lines: Vec<Vec<u8>>,
    /// The number of the first line of `lines`.
    pub first_seq: u64,
    /// True when the file holds more bytes than the poll read. The caller polls again at once.
    pub more: bool,
}

/// The reader of `<run>/events.jsonl` (4.27). It keeps the read offset, the number of the next line
/// and the first refusal of 4.25. It stores no more line than `runner.max_events`, and it goes on to
/// read: the check of the modules and the event `stats` need each line.
#[derive(Debug)]
pub struct EventReader {
    path: PathBuf,
    max_event_bytes: usize,
    /// The bound of a line `stats` (4.27), in place of `max_event_bytes`.
    max_stats_bytes: usize,
    max_events: u64,
    offset: u64,
    /// The bytes of the line that has no end yet: at most `max_event_bytes`, or `max_stats_bytes` for a line `stats`.
    partial: Vec<u8>,
    /// The last bytes of the line that has no end yet, at most as many as [`TASK_START_MARKER`] has. The reader looks
    /// for the marker in each byte of a line, also above the kept bytes (4.25).
    tail: std::collections::VecDeque<u8>,
    /// True when the line that has no end yet holds [`TASK_START_MARKER`].
    marker: bool,
    /// The byte length of the line that has no end yet, also above the bound.
    partial_length: usize,
    /// The count of lines that the store holds (an adopted run): the reader stores no line up to this number.
    stored: u64,
    /// The count of the lines that the reader took into account, from the start of the file.
    count: u64,
    refusal: Option<Refusal>,
    /// The name of the task of the first refusal, as the plugin wrote it. `None` for a line that the reader refused.
    refused_task: Option<String>,
    /// The byte length of the line of the first refusal.
    refused_length: usize,
    stats: Option<BTreeMap<String, HostStats>>,
    truncated: bool,
    ended: bool,
    /// The length of the file when the child ended: the reader reads up to it and no more (4.27).
    end: Option<u64>,
}

impl EventReader {
    /// A reader of the file at `path` from its start. `max_event_bytes` is `runner.max_event_bytes`,
    /// `max_stats_bytes` is the bound of a line `stats` ([`stats_line_bound`]) and `max_events` is `runner.max_events`.
    pub fn new(path: &Path, max_event_bytes: u64, max_stats_bytes: u64, max_events: u64) -> EventReader {
        EventReader::resume(path, max_event_bytes, max_stats_bytes, max_events, 0)
    }

    /// A reader for a run that a restart adopts (4.31): the store holds `stored` lines already. The
    /// reader reads the file from its start and stores no line of the first `stored` lines.
    pub fn resume(
        path: &Path,
        max_event_bytes: u64,
        max_stats_bytes: u64,
        max_events: u64,
        stored: u64,
    ) -> EventReader {
        EventReader::resume_at(path, max_event_bytes, max_stats_bytes, max_events, 0, 0, stored)
    }

    /// A reader for a run that a restart adopts, from a saved place (4.31): the file offset `offset` starts a line, the
    /// lines before it have the numbers up to `seq`, and the store holds `stored` lines in all. The reader stores no
    /// line with a number up to `stored`.
    pub fn resume_at(
        path: &Path,
        max_event_bytes: u64,
        max_stats_bytes: u64,
        max_events: u64,
        offset: u64,
        seq: u64,
        stored: u64,
    ) -> EventReader {
        EventReader {
            path: path.to_path_buf(),
            max_event_bytes: usize::try_from(max_event_bytes).unwrap_or(usize::MAX),
            max_stats_bytes: usize::try_from(max_stats_bytes).unwrap_or(usize::MAX),
            max_events,
            offset,
            partial: Vec::new(),
            tail: std::collections::VecDeque::with_capacity(TASK_START_MARKER.len()),
            marker: false,
            partial_length: 0,
            stored,
            count: seq,
            refusal: None,
            refused_task: None,
            refused_length: 0,
            stats: None,
            truncated: false,
            ended: false,
            end: None,
        }
    }

    /// The length that [`EventReader::end_at`] noted, or `None` while the child runs.
    pub fn end(&self) -> Option<u64> {
        self.end
    }

    /// The child ended and the file had `length` bytes (4.27). The reader reads up to this length and no more: a process
    /// that stays after the child cannot make the reader read for ever.
    pub fn end_at(&mut self, length: u64) {
        self.end = Some(length);
    }

    /// The offset in the file where the line that has no end yet starts, or the read offset when no byte of a line
    /// waits. The pump saves it, so a new reader starts at a line (4.31).
    pub fn line_start(&self) -> u64 {
        self.offset.saturating_sub(self.partial_length as u64)
    }

    /// The name of the task of the first refusal `Module`, as the plugin wrote it.
    pub fn refused_task(&self) -> Option<&str> {
        self.refused_task.as_deref()
    }

    /// The byte length of the line of the first refusal `Unreadable`.
    pub fn refused_length(&self) -> usize {
        self.refused_length
    }

    /// The first refusal of 4.25, when a line gave one. It wins also when the child ended before
    /// the read.
    pub fn refusal(&self) -> Option<&Refusal> {
        self.refusal.as_ref()
    }

    /// The counts of the last event `stats` that the reader found (4.27, 4.28).
    pub fn stats(&self) -> Option<&BTreeMap<String, HostStats>> {
        self.stats.as_ref()
    }

    /// True after the reader reached `runner.max_events` and dropped a line (4.27).
    pub fn truncated(&self) -> bool {
        self.truncated
    }

    /// The number of the next stored line.
    pub fn next_seq(&self) -> u64 {
        self.count.max(self.stored) + 1
    }

    /// The count of the lines that the reader took into account: the number of the last line, also a line that the
    /// store held already. The pump saves it with `line_start` (4.31).
    pub fn counted(&self) -> u64 {
        self.count
    }

    /// The count of the bytes that the reader read from the file.
    pub fn offset(&self) -> u64 {
        self.offset
    }

    /// Read the lines that the plugin wrote since the last poll (4.27). `now` is the time of the
    /// read. `modules` is `playbooks.modules`. `scrub` replaces
    /// the vault password in each stored line (4.26). With `last` the reader also takes a last
    /// line that has no line end: the child has ended and writes no more.
    pub fn poll(&mut self, now: UtcMillis, modules: &[String], scrub: &Scrubber, last: bool) -> io::Result<Polled> {
        let mut out = Polled { first_seq: self.next_seq(), ..Polled::default() };
        if self.ended {
            return Ok(out);
        }
        let mut file = match File::open(&self.path) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(out),
            Err(e) => return Err(e),
        };
        let real = file.metadata()?.len();
        if real < self.offset {
            // A file that becomes shorter than the offset ends the read (4.27).
            self.ended = true;
            self.emit(&mut out, now, None, 0, scrub);
            return Ok(out);
        }
        // After the end of the child, the file counts up to its noted length only (4.27).
        let length = self.end.map_or(real, |end| real.min(end));
        file.seek(SeekFrom::Start(self.offset))?;
        let mut buffer = Vec::new();
        file.take((READ_BYTES as u64).min(length.saturating_sub(self.offset))).read_to_end(&mut buffer)?;
        self.offset += buffer.len() as u64;
        out.more = self.offset < length;
        for byte in buffer {
            if byte == b'\n' {
                self.finish_line(&mut out, now, modules, scrub);
            } else {
                self.partial_length += 1;
                self.watch(byte);
                // A line `stats` has its own bound. The reader knows it from its first bytes (4.27).
                if self.partial.len() < self.max_event_bytes
                    || (self.partial.len() < self.max_stats_bytes && self.partial.starts_with(STATS_PREFIX))
                {
                    self.partial.push(byte);
                }
            }
        }
        if last && !out.more && self.partial_length > 0 {
            self.finish_line(&mut out, now, modules, scrub);
        }
        Ok(out)
    }

    /// Look for [`TASK_START_MARKER`] in the bytes of the line, one byte at a time. The reader keeps no more than the
    /// last bytes of the marker length, so the memory stays bounded (4.25).
    fn watch(&mut self, byte: u8) {
        if self.tail.len() == TASK_START_MARKER.len() {
            self.tail.pop_front();
        }
        self.tail.push_back(byte);
        if byte == b'"' && self.tail.iter().eq(TASK_START_MARKER.iter()) {
            self.marker = true;
        }
    }

    fn finish_line(&mut self, out: &mut Polled, now: UtcMillis, modules: &[String], scrub: &Scrubber) {
        let line = std::mem::take(&mut self.partial);
        let length = std::mem::take(&mut self.partial_length);
        let marker = std::mem::take(&mut self.marker);
        self.tail.clear();
        if length == 0 {
            // An empty line is no event.
            return;
        }
        let bound = line_bound(&line, self.max_event_bytes, self.max_stats_bytes);
        let event = if length > bound { None } else { read_line(&line, bound) };
        match &event {
            Some(CallbackEvent::TaskStart { task, action, argument_check, .. }) => {
                if !task_allowed(modules, action, *argument_check) && self.refusal.is_none() {
                    self.refusal = Some(Refusal::Module(action.clone()));
                    self.refused_task = Some(task.clone());
                }
            }
            Some(CallbackEvent::Stats { hosts }) => self.stats = Some(hosts.clone()),
            Some(_) => {}
            None => {
                if (marker || refused_line_stops_run(&line)) && self.refusal.is_none() {
                    self.refusal = Some(Refusal::Unreadable);
                    self.refused_length = length;
                }
            }
        }
        self.emit(out, now, event.as_ref(), length, scrub);
    }

    fn emit(
        &mut self,
        out: &mut Polled,
        now: UtcMillis,
        event: Option<&CallbackEvent>,
        length: usize,
        scrub: &Scrubber,
    ) {
        if self.count >= self.max_events {
            self.truncated = true;
            return;
        }
        self.count += 1;
        if self.count <= self.stored {
            // The store has this line already (an adopted run).
            return;
        }
        let stored = stored_line(event, length, self.count, now);
        // The scrubber also replaces the JSON string form of a value (4.26). A line that is no longer valid JSON after it
        // is stored as `invalid`: no secret stays.
        let scrubbed = scrub.scrub(&stored);
        let line = if json::parse(&scrubbed, ReadLimits::bytes(scrubbed.len())).is_ok() {
            scrubbed
        } else {
            scrub.scrub(&stored_line(None, length, self.count, now))
        };
        out.lines.push(line);
    }
}
