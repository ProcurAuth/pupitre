// SPDX-License-Identifier: MIT OR Apache-2.0
//! The log events of the runner node (6.30). The runner builds a `LogEvent` of `pupitre-core` and
//! gives it to the sink. The default sink writes one JSON object on each line of the standard error. A
//! line never holds a secret or a value (7.9).

use std::io::Write;
use std::sync::{Arc, Mutex};

use pupitre_core::json::{self, Json};
use pupitre_core::log_event::LogEvent;
use pupitre_core::time::UtcMillis;

/// Where the log events of the runner node go.
#[derive(Clone, Default)]
pub enum LogSink {
    /// One JSON line for each event on the standard error.
    #[default]
    Stderr,
    /// The events in a list in memory. A test reads it.
    Memory(Arc<Mutex<Vec<LogEvent>>>),
    /// A function that takes each event. The server gives its own logger, so the runner and the
    /// server write one format with one level filter (6.17).
    Func(Arc<dyn Fn(LogEvent) + Send + Sync>),
}

impl std::fmt::Debug for LogSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LogSink::Stderr => f.write_str("LogSink::Stderr"),
            LogSink::Memory(_) => f.write_str("LogSink::Memory"),
            LogSink::Func(_) => f.write_str("LogSink::Func"),
        }
    }
}

impl LogSink {
    /// A sink that keeps the events in memory, and the list that a test reads.
    pub fn memory() -> (LogSink, Arc<Mutex<Vec<LogEvent>>>) {
        let list = Arc::new(Mutex::new(Vec::new()));
        (LogSink::Memory(list.clone()), list)
    }

    /// Write one event. A failed write is ignored: a log never stops a run.
    pub fn emit(&self, event: LogEvent) {
        match self {
            LogSink::Stderr => {
                let bytes = line(&event);
                let _ = std::io::stderr().lock().write_all(&bytes);
            }
            LogSink::Memory(list) => {
                if let Ok(mut list) = list.lock() {
                    list.push(event);
                }
            }
            LogSink::Func(func) => func(event),
        }
    }

    /// Write `runner.store_error` (6.30) for a failed call of the store.
    pub fn store_error(&self, what: &str, error: &dyn std::fmt::Display) {
        self.emit(LogEvent::RunnerStoreError { error: format!("{what}: {error}") });
    }
}

/// A time in the form of the configuration (6.5): `250ms`, `45s`, `10m` or `2h`.
pub(crate) fn duration_text(time: std::time::Duration) -> String {
    let ms = time.as_millis();
    if !ms.is_multiple_of(1000) {
        return format!("{ms}ms");
    }
    let secs = ms / 1000;
    match secs {
        s if s != 0 && s.is_multiple_of(3600) => format!("{}h", s / 3600),
        s if s != 0 && s.is_multiple_of(60) => format!("{}m", s / 60),
        s => format!("{s}s"),
    }
}

/// The bytes of the line of an event, with a line end.
pub(crate) fn line(event: &LogEvent) -> Vec<u8> {
    let mut pairs: Vec<(String, Json)> = vec![
        ("event".to_string(), Json::str(event.name())),
        ("level".to_string(), Json::str(event.level().name())),
        ("t".to_string(), Json::str(UtcMillis::now().to_string())),
    ];
    pairs.extend(event.fields().into_iter().map(|(k, v)| (k.to_string(), v)));
    let mut out = json::to_compact(&Json::object(pairs));
    out.push(b'\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use pupitre_core::ids::RunId;

    #[test]
    fn a_time_has_the_form_of_the_configuration() {
        use std::time::Duration;
        assert_eq!(duration_text(Duration::from_millis(250)), "250ms");
        assert_eq!(duration_text(Duration::from_secs(45)), "45s");
        assert_eq!(duration_text(Duration::from_secs(600)), "10m");
        assert_eq!(duration_text(Duration::from_secs(7200)), "2h");
        assert_eq!(duration_text(Duration::from_secs(90)), "90s");
    }

    /// 6.17: a function sink gives each event to the function, and its debug form names the kind.
    #[test]
    fn p4_37_a_function_sink_gives_each_event_to_its_function() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let copy = seen.clone();
        let sink = LogSink::Func(Arc::new(move |event| copy.lock().unwrap().push(event)));
        let id = RunId::parse("018bcfe5-6801-7101-8101-010101010101").unwrap();
        sink.clone().emit(LogEvent::RunCancel { run: id });
        sink.emit(LogEvent::RunCancel { run: id });
        assert_eq!(seen.lock().unwrap().len(), 2);
        assert_eq!(format!("{:?}", LogSink::Func(Arc::new(|_| {}))), "LogSink::Func");
    }

    #[test]
    fn a_line_has_time_level_and_event() {
        let id = RunId::parse("018bcfe5-6801-7101-8101-010101010101").unwrap();
        let text = String::from_utf8(line(&LogEvent::RunCancel { run: id })).unwrap();
        assert!(
            text.starts_with(
                r#"{"event":"run.cancel","level":"info","run":"018bcfe5-6801-7101-8101-010101010101","t":"20"#
            ),
            "{text}"
        );
        assert!(text.ends_with("}\n"));
    }
}
