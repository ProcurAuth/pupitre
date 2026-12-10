// SPDX-License-Identifier: MIT OR Apache-2.0
//! Tests of the event lines of the plugin and of their reader (4.25, 4.27).

use std::fs::{self, OpenOptions};
use std::io::Write;

use pupitre_core::json::{self, Json, ReadLimits};
use pupitre_core::time::UtcMillis;
use pupitre_runner::events::{
    ARGUMENT_CHECK_MODULE, CallbackEvent, EventReader, HostStatus, Refusal, read_line, stats_line_bound, stored_line,
    task_allowed,
};
use pupitre_runner::scrub::Scrubber;

const KEY_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const KEY_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const NOW: UtcMillis = UtcMillis(1_800_000_000_123);

fn modules() -> Vec<String> {
    vec!["ansible.builtin.debug".to_string(), "ansible.builtin.copy".to_string()]
}

fn task_line(action: &str) -> String {
    format!(r#"{{"action":"{action}","kind":"task_start","task":"Show","v":1}}"#)
}

fn parse(bytes: &[u8]) -> Json {
    json::parse(bytes, ReadLimits::bytes(1 << 20)).unwrap()
}

/// 4.25: each kind of line reads back, and the writer gives the same members.
#[test]
fn p4_25_each_kind_reads_back() {
    let lines = [
        r#"{"check":true,"kind":"playbook_start","playbook":"site.yml","v":1}"#.to_string(),
        r#"{"kind":"play_start","play":"Web","v":1}"#.to_string(),
        format!(r#"{{"action":"ansible.builtin.debug","kind":"task_start","step":"{KEY_A}","task":"Show","v":1}}"#),
        r#"{"action":"ansible.builtin.validate_argument_spec","argument_check":true,"kind":"task_start","task":"Validating arguments against arg spec 'main'","v":1}"#.to_string(),
        format!(
            r#"{{"diff":"-a\n+b","host":"web-01","kind":"host_result","message":"done","omitted":true,"status":"changed","step":"{KEY_B}","task":"Show","v":1}}"#
        ),
        r#"{"hosts":{"db-01":{"changed":0,"failed":1,"ignored":0,"ok":2,"rescued":0,"skipped":0,"unreachable":0}},"kind":"stats","v":1}"#
            .to_string(),
    ];
    for line in lines {
        let event = read_line(line.as_bytes(), 65_536).unwrap_or_else(|| panic!("a valid line: {line}"));
        assert_eq!(event.to_json(), parse(line.as_bytes()), "{line}");
    }
    let event = read_line(lines_host_result().as_bytes(), 65_536).unwrap();
    assert!(matches!(event, CallbackEvent::HostResult { status: HostStatus::Failed, .. }));
}

fn lines_host_result() -> String {
    r#"{"host":"web-01","kind":"host_result","status":"failed","task":"Show","v":1}"#.to_string()
}

/// 2.10, 4.25: the strict reader refuses a line that is not exact.
#[test]
fn p4_25_the_reader_refuses_a_line_that_is_not_valid() {
    let long = "x".repeat(16_385);
    let ok = "x".repeat(16_384);
    let refused = [
        String::new(),
        "[]".to_string(),
        "not json".to_string(),
        r#"{"kind":"play_start","play":"Web","v":2}"#.to_string(),
        r#"{"kind":"play_start","play":"Web"}"#.to_string(),
        r#"{"kind":"play_start","play":"Web","v":1,"extra":1}"#.to_string(),
        r#"{"kind":"play_start","kind":"play_start","play":"Web","v":1}"#.to_string(),
        r#"{"kind":"play_start","play":7,"v":1}"#.to_string(),
        r#"{"kind":"other","v":1}"#.to_string(),
        r#"{"kind":"play_start","play":"Web","v":1} x"#.to_string(),
        // The member `step` has 64 lower-case hexadecimal characters.
        format!(r#"{{"action":"a","kind":"task_start","step":"{}","task":"t","v":1}}"#, KEY_A.to_uppercase()),
        format!(r#"{{"action":"a","kind":"task_start","step":"{}","task":"t","v":1}}"#, &KEY_A[1..]),
        // `argument_check` is only `true`.
        r#"{"action":"a","argument_check":false,"kind":"task_start","task":"t","v":1}"#.to_string(),
        r#"{"host":"web-01","kind":"host_result","status":"great","task":"t","v":1}"#.to_string(),
        // A text above 16,384 bytes is a line that is not valid: the plugin leaves it out.
        format!(r#"{{"host":"web-01","kind":"host_result","message":"{long}","status":"failed","task":"t","v":1}}"#),
        r#"{"hosts":{"web-01":{"changed":0}},"kind":"stats","v":1}"#.to_string(),
    ];
    for line in &refused {
        assert!(read_line(line.as_bytes(), 65_536).is_none(), "{}", &line[..line.len().min(120)]);
    }
    let edge = format!(r#"{{"diff":"{ok}","host":"web-01","kind":"host_result","status":"ok","task":"t","v":1}}"#);
    assert!(read_line(edge.as_bytes(), 65_536).is_some());
    // A line above `runner.max_event_bytes` is refused.
    assert!(read_line(edge.as_bytes(), 1000).is_none());
}

/// 4.27: the stored line has `seq` and `t`, keeps `step` as the plugin wrote it, and has no `plan_step`.
#[test]
fn p4_27_the_stored_form() {
    let line =
        format!(r#"{{"action":"ansible.builtin.debug","kind":"task_start","step":"{KEY_A}","task":"Show","v":1}}"#);
    let event = read_line(line.as_bytes(), 65_536).unwrap();
    let plain = stored_line(Some(&event), line.len(), 3, NOW);
    assert_eq!(
        String::from_utf8(plain.clone()).unwrap(),
        format!(
            r#"{{"action":"ansible.builtin.debug","kind":"task_start","seq":3,"step":"{KEY_A}","t":"2027-01-15T08:00:00.123Z","task":"Show","v":1}}"#
        )
    );
    let value = parse(&plain);
    assert_eq!(value.as_object().unwrap()["step"], Json::str(KEY_A));
    assert!(!value.as_object().unwrap().contains_key("plan_step"));
    // An invalid line has its length and no other member of the line.
    let invalid = stored_line(None, 77, 5, NOW);
    assert_eq!(
        String::from_utf8(invalid).unwrap(),
        r#"{"kind":"invalid","length":77,"seq":5,"t":"2027-01-15T08:00:00.123Z"}"#
    );
}

/// 4.25: the module check and the mark `argument_check`.
#[test]
fn p4_25_the_module_check() {
    let list = modules();
    assert!(task_allowed(&list, "ansible.builtin.copy", false));
    assert!(!task_allowed(&list, "ansible.builtin.shell", false));
    // `copy` and `ansible.legacy.copy` are two names: the exact name decides.
    assert!(!task_allowed(&list, "copy", false));
    assert!(!task_allowed(&list, "ansible.legacy.copy", false));
    // The mark permits the argument check and no other module.
    assert!(task_allowed(&list, ARGUMENT_CHECK_MODULE, true));
    assert!(!task_allowed(&list, ARGUMENT_CHECK_MODULE, false));
    assert!(!task_allowed(&list, "ansible.builtin.shell", true));
}

fn append(path: &std::path::Path, bytes: &[u8]) {
    let mut file = OpenOptions::new().create(true).append(true).open(path).unwrap();
    file.write_all(bytes).unwrap();
}

fn reader(path: &std::path::Path) -> EventReader {
    EventReader::new(path, 65_536, stats_line_bound(1000), 100_000)
}

fn poll(reader: &mut EventReader, scrub: &Scrubber, last: bool) -> Vec<String> {
    let out = reader.poll(NOW, &modules(), scrub, last).unwrap();
    out.lines.into_iter().map(|l| String::from_utf8(l).unwrap()).collect()
}

/// 4.27: the reader numbers the lines from 1, takes a line when it has its end, and goes on from
/// its offset.
#[test]
fn p4_27_the_reader_numbers_the_lines_and_waits_for_the_line_end() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("events.jsonl");
    let mut r = reader(&path);
    let scrub = Scrubber::default();
    // No file: no line, no error.
    assert!(poll(&mut r, &scrub, false).is_empty());
    append(&path, br#"{"kind":"play_start","play":"Web","v":1}"#);
    assert!(poll(&mut r, &scrub, false).is_empty(), "no line end yet");
    append(&path, b"\n");
    append(&path, task_line("ansible.builtin.debug").as_bytes());
    append(&path, b"\n\n");
    let lines = poll(&mut r, &scrub, false);
    assert_eq!(lines.len(), 2, "an empty line is no event");
    assert!(lines[0].contains(r#""seq":1"#) && lines[1].contains(r#""seq":2"#), "{lines:?}");
    assert!(lines[0].contains(r#""t":"2027-01-15T08:00:00.123Z""#));
    assert_eq!(r.next_seq(), 3);
    assert!(poll(&mut r, &scrub, false).is_empty());
    // A last line with no line end is taken when the child has ended.
    append(&path, br#"{"kind":"play_start","play":"Db","v":1}"#);
    assert!(poll(&mut r, &scrub, false).is_empty());
    let last = poll(&mut r, &scrub, true);
    assert_eq!(last.len(), 1);
    assert!(last[0].contains(r#""seq":3"#));
    assert!(r.refusal().is_none());
}

/// 4.27: a line that is not valid, and a line above `runner.max_event_bytes`, become `invalid` with
/// their length. A refused line of another kind stops nothing.
#[test]
fn p4_27_an_invalid_line_keeps_its_length() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("events.jsonl");
    let mut r = EventReader::new(&path, 200, 200, 100);
    let long = format!(r#"{{"kind":"play_start","play":"{}","v":1}}"#, "p".repeat(300));
    // The members of `play_start` that the table does not name: refused, with a kind that stops nothing.
    let bad = br#"{"kind":"play_start","play":7,"v":1}"#;
    append(&path, bad);
    append(&path, b"\n");
    append(&path, long.as_bytes());
    append(&path, b"\n");
    append(&path, br#"{"kind":"play_start","play":"Web","v":1}"#);
    append(&path, b"\n");
    let lines = r.poll(NOW, &modules(), &Scrubber::default(), false).unwrap().lines;
    let lines: Vec<String> = lines.into_iter().map(|l| String::from_utf8(l).unwrap()).collect();
    assert_eq!(
        lines[0],
        format!(r#"{{"kind":"invalid","length":{},"seq":1,"t":"2027-01-15T08:00:00.123Z"}}"#, bad.len())
    );
    assert_eq!(
        lines[1],
        format!(r#"{{"kind":"invalid","length":{},"seq":2,"t":"2027-01-15T08:00:00.123Z"}}"#, long.len())
    );
    assert!(lines[2].contains(r#""kind":"play_start""#));
    assert!(r.refusal().is_none(), "a refused line of another kind stops nothing");
}

/// 4.25: the first refused module wins. A line `task_start` that the reader refuses also fails
/// closed, also when it is above the bound.
#[test]
fn p4_25_a_refused_module_and_a_refused_task_start_stop_the_run() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("events.jsonl");
    let mut r = reader(&path);
    append(
        &path,
        format!(
            "{}\n{}\n{}\n",
            task_line("ansible.builtin.debug"),
            task_line("ansible.builtin.shell"),
            task_line("ansible.builtin.raw")
        )
        .as_bytes(),
    );
    poll(&mut r, &Scrubber::default(), false);
    assert_eq!(r.refusal(), Some(&Refusal::Module("ansible.builtin.shell".to_string())));

    // A member that the table does not name.
    let path = dir.path().join("two.jsonl");
    let mut r = reader(&path);
    append(&path, br#"{"action":"ansible.builtin.debug","extra":1,"kind":"task_start","task":"t","v":1}"#);
    append(&path, b"\n");
    poll(&mut r, &Scrubber::default(), false);
    assert_eq!(r.refusal(), Some(&Refusal::Unreadable));

    // A line above the bound that holds `"kind":"task_start"`.
    let path = dir.path().join("three.jsonl");
    let mut r = EventReader::new(&path, 200, 200, 100);
    let line =
        format!(r#"{{"action":"ansible.builtin.debug","kind":"task_start","task":"{}","v":1}}"#, "t".repeat(400));
    append(&path, format!("{line}\n").as_bytes());
    poll(&mut r, &Scrubber::default(), false);
    assert_eq!(r.refusal(), Some(&Refusal::Unreadable));

    // A long line of another kind stops nothing.
    let path = dir.path().join("four.jsonl");
    let mut r = EventReader::new(&path, 200, 200, 100);
    append(&path, format!(r#"{{"kind":"play_start","play":"{}","v":1}}{}"#, "p".repeat(400), "\n").as_bytes());
    poll(&mut r, &Scrubber::default(), false);
    assert!(r.refusal().is_none());

    // The check applies when the child ended before the read: the last line has no line end.
    let path = dir.path().join("five.jsonl");
    let mut r = reader(&path);
    append(&path, task_line("ansible.builtin.shell").as_bytes());
    poll(&mut r, &Scrubber::default(), true);
    assert!(r.refusal().is_some());
}

/// 4.25: the task of an argument check needs no entry in the list.
#[test]
fn p4_25_the_argument_check_is_allowed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("events.jsonl");
    let mut r = reader(&path);
    let line = format!(
        r#"{{"action":"{ARGUMENT_CHECK_MODULE}","argument_check":true,"kind":"task_start","task":"Validating arguments against arg spec 'main'","v":1}}"#
    );
    append(&path, format!("{line}\n").as_bytes());
    poll(&mut r, &Scrubber::default(), false);
    assert!(r.refusal().is_none());
    // The same line with no mark is refused.
    let path = dir.path().join("other.jsonl");
    let mut r = reader(&path);
    append(&path, format!("{}\n", task_line(ARGUMENT_CHECK_MODULE)).as_bytes());
    poll(&mut r, &Scrubber::default(), false);
    assert!(r.refusal().is_some());
}

/// 4.26, 4.27: the stored line has the vault password replaced, in the raw and the JSON form.
#[test]
fn p4_27_the_stored_line_is_scrubbed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("events.jsonl");
    let mut r = reader(&path);
    let scrub = Scrubber::new([b"pa\"ss word 1".as_slice()]);
    append(
        &path,
        br#"{"host":"web-01","kind":"host_result","message":"bad pa\"ss word 1 here","status":"failed","task":"t","v":1}"#,
    );
    append(&path, b"\n");
    let lines = poll(&mut r, &scrub, false);
    assert!(lines[0].contains("bad [secret] here"), "{}", lines[0]);
    assert!(!lines[0].contains("word 1"));
}

/// 4.27: the counts of `stats` stay in the reader.
#[test]
fn p4_27_the_reader_keeps_the_stats() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("events.jsonl");
    let mut r = reader(&path);
    assert!(r.stats().is_none());
    append(&path, br#"{"hosts":{"web-01":{"changed":1,"failed":0,"ignored":0,"ok":3,"rescued":0,"skipped":2,"unreachable":0}},"kind":"stats","v":1}"#);
    append(&path, b"\n");
    poll(&mut r, &Scrubber::default(), false);
    let stats = r.stats().unwrap();
    assert_eq!(stats["web-01"].changed, 1);
    assert_eq!(stats["web-01"].ok, 3);
    assert_eq!(stats["web-01"].skipped, 2);
}

/// 4.27: after `runner.max_events` the reader stores no more line, goes on to read and says so.
#[test]
fn p4_27_the_bound_of_events() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("events.jsonl");
    let mut r = EventReader::new(&path, 65_536, stats_line_bound(1000), 2);
    let play = |n: u32| format!(r#"{{"kind":"play_start","play":"p{n}","v":1}}{}"#, "\n");
    append(&path, format!("{}{}{}", play(1), play(2), play(3)).as_bytes());
    let lines = poll(&mut r, &Scrubber::default(), false);
    assert_eq!(lines.len(), 2);
    assert!(r.truncated());
    // A refused module after the bound still stops the run.
    append(&path, format!("{}\n", task_line("ansible.builtin.shell")).as_bytes());
    assert!(poll(&mut r, &Scrubber::default(), false).is_empty());
    assert!(r.refusal().is_some());
}

/// 4.27: a file that becomes shorter than the offset ends the read with one more event.
#[test]
fn p4_27_a_shorter_file_ends_the_read() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("events.jsonl");
    let mut r = reader(&path);
    append(&path, b"{\"kind\":\"play_start\",\"play\":\"Web\",\"v\":1}\n");
    assert_eq!(poll(&mut r, &Scrubber::default(), false).len(), 1);
    fs::write(&path, b"{}\n").unwrap();
    let lines = poll(&mut r, &Scrubber::default(), false);
    assert_eq!(lines, [r#"{"kind":"invalid","length":0,"seq":2,"t":"2027-01-15T08:00:00.123Z"}"#]);
    // The read has ended: no other line, also when the file grows.
    append(&path, b"{\"kind\":\"play_start\",\"play\":\"Web\",\"v\":1}\n");
    assert!(poll(&mut r, &Scrubber::default(), false).is_empty());
}

/// 4.31: a reader of an adopted run stores no line that the store has.
#[test]
fn p4_31_a_resumed_reader_skips_the_stored_lines() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("events.jsonl");
    let play = |n: u32| format!(r#"{{"kind":"play_start","play":"p{n}","v":1}}{}"#, "\n");
    append(&path, format!("{}{}{}", play(1), play(2), play(3)).as_bytes());
    let mut r = EventReader::resume(&path, 65_536, stats_line_bound(1000), 100_000, 2);
    let out = r.poll(NOW, &modules(), &Scrubber::default(), false).unwrap();
    assert_eq!(out.first_seq, 3);
    assert_eq!(out.lines.len(), 1);
    assert!(String::from_utf8(out.lines[0].clone()).unwrap().contains(r#""seq":3"#));
}

/// The line of the plugin: the member `kind` first, then the other members in the order of their names (4.25).
fn plugin_line(kind: &str, members: &str) -> String {
    format!(r#"{{"kind":"{kind}",{members},"v":1}}"#)
}

/// A `stats` line with `n` hosts, as the plugin writes it (4.25).
fn stats_line(n: usize) -> String {
    let counts = r#"{"changed":0,"failed":0,"ignored":0,"ok":1,"rescued":0,"skipped":0,"unreachable":0}"#;
    let hosts: Vec<String> = (0..n).map(|i| format!(r#""web-{i:05}":{counts}"#)).collect();
    plugin_line("stats", &format!(r#""hosts":{{{}}}"#, hosts.join(",")))
}

/// 4.27: a line that starts with `{"kind":"stats"` has the bound `runner.max_hosts` x 512 + 65,536 bytes, in
/// place of `runner.max_event_bytes`. With the default bound of 65,536 bytes, a run of 700 hosts gives a line above it.
/// Before the change, such a line became an event `invalid` and the run had no counts, so an adopted run ended
/// `lost_exit`.
#[test]
fn p4_27_a_stats_line_above_max_event_bytes_is_read_with_its_own_bound() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("events.jsonl");
    let mut r = reader(&path);
    let line = stats_line(700);
    assert!(line.len() > 65_536, "the line is above the default bound: {}", line.len());
    assert!(line.len() as u64 <= stats_line_bound(1000), "the line is inside the bound of 1,000 hosts");
    append(&path, format!("{line}\n").as_bytes());
    let lines = poll(&mut r, &Scrubber::default(), false);
    assert_eq!(lines.len(), 1);
    assert!(lines[0].contains(r#""kind":"stats""#), "{}", &lines[0][..80]);
    assert_eq!(r.stats().map(|s| s.len()), Some(700), "the reader keeps the counts");
    assert!(r.refusal().is_none());
}

/// 4.27: the bound of a `stats` line is `runner.max_hosts` x 512 + 65,536. A line of one byte more is an event
/// `invalid`, and it stops nothing (4.25). A line with another start has `runner.max_event_bytes`, also when its text
/// holds `"kind":"stats"` later.
#[test]
fn p4_27_the_stats_bound_is_exact_and_belongs_to_the_start_of_the_line() {
    assert_eq!(stats_line_bound(1), 66_048);
    assert_eq!(stats_line_bound(1000), 577_536);
    let line = stats_line(300);
    let exact = u64::try_from(line.len()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    for (bound, valid) in [(exact, true), (exact - 1, false)] {
        let path = dir.path().join(format!("events-{bound}.jsonl"));
        let mut r = EventReader::new(&path, 1024, bound, 100);
        append(&path, format!("{line}\n").as_bytes());
        let lines = poll(&mut r, &Scrubber::default(), false);
        assert_eq!(lines[0].contains(r#""kind":"stats""#), valid, "bound {bound}");
        assert_eq!(r.stats().is_some(), valid, "bound {bound}");
        assert!(r.refusal().is_none(), "a refused line of the kind stats stops nothing");
    }
    // The member `kind` is not first: the line has `runner.max_event_bytes`.
    let moved = line.replacen(r#"{"kind":"stats","#, r#"{"v":1,"kind":"stats","#, 1).replacen(r#","v":1}"#, "}", 1);
    let path = dir.path().join("events-moved.jsonl");
    let mut r = EventReader::new(&path, 1024, stats_line_bound(1000), 100);
    append(&path, format!("{moved}\n").as_bytes());
    let lines = poll(&mut r, &Scrubber::default(), false);
    assert!(lines[0].contains(r#""kind":"invalid""#), "{}", &lines[0][..60]);
    assert!(r.stats().is_none());
}

/// 4.25: a `stats` line above its own bound is a refused line of the kind `stats`. It stops nothing. The reader keeps
/// at most the bound of the line.
#[test]
fn p4_25_a_stats_line_above_its_bound_stops_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("events.jsonl");
    // `runner.max_hosts` = 1: the bound is 66,048 bytes.
    let mut r = EventReader::new(&path, 65_536, stats_line_bound(1), 100_000);
    let line = stats_line(700);
    assert!(line.len() as u64 > stats_line_bound(1), "the line is above the bound: {}", line.len());
    append(&path, format!("{line}\n").as_bytes());
    let lines = poll(&mut r, &Scrubber::default(), false);
    assert_eq!(lines.len(), 1);
    assert!(lines[0].contains(r#""kind":"invalid""#), "{}", lines[0]);
    assert!(r.refusal().is_none(), "a refused line of the kind stats stops nothing");
}

/// 4.25: a `host_result` line with a diff of 2,000 bytes and the lowest bound, 1,024, stops nothing.
#[test]
fn p4_25_a_long_diff_stops_nothing_with_a_low_bound() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("events.jsonl");
    let mut r = EventReader::new(&path, 1024, 1024, 100);
    let diff = "d".repeat(2000);
    let line = plugin_line("host_result", &format!(r#""diff":"{diff}","host":"web-01","status":"changed","task":"t""#));
    append(&path, format!("{line}\n").as_bytes());
    let lines = poll(&mut r, &Scrubber::default(), false);
    assert_eq!(lines.len(), 1);
    assert!(lines[0].contains(r#""kind":"invalid""#), "{}", lines[0]);
    assert!(r.refusal().is_none());
}

/// 4.25: a byte with no line end, then a `task_start` of the plugin with a module that the list does not name.
/// The two make one line that the reader refuses, and the line does not start with the kind of another event: it fails
/// closed. Before the fix, `refused_kind` parsed the whole line, which is not JSON, and the line stopped nothing.
#[test]
fn p4_25_a_task_start_after_a_partial_line_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("events.jsonl");
    let mut r = reader(&path);
    append(&path, b"x");
    assert!(poll(&mut r, &Scrubber::default(), false).is_empty());
    let line = plugin_line("task_start", r#""action":"ansible.builtin.raw","task":"t""#);
    append(&path, format!("{line}\n").as_bytes());
    poll(&mut r, &Scrubber::default(), false);
    assert_eq!(r.refusal(), Some(&Refusal::Unreadable));
}

/// 4.25: a refused line stops the run unless it starts with `{"kind":"<name>"` where the name is a lower-case
/// word other than `task_start`, and it holds no `"kind":"task_start"`. A name with an escape, a start that ends inside the name, a start with another member,
/// a space and a name in capital letters fail closed.
#[test]
fn p4_25_a_refused_line_stops_nothing_only_with_the_start_of_another_kind() {
    let cases: [(&str, bool); 15] = [
        // A refused line that starts with the kind of another event.
        (r#"{"kind":"stats","hosts":7,"v":1}"#, false),
        (r#"{"kind":"host_result","extra":1,"v":1}"#, false),
        (r#"{"kind":"play_start" garbage"#, false),
        // A JSON string escapes each quote, so a text with the marker spelled in a string never holds the bytes.
        (r#"{"kind":"stats","extra":"\"kind\":\"task_start\""}"#, false),
        // A refused line that holds `"kind":"task_start"` at any place stops the run.
        (r#"{"kind":"play_start"{"action":"ansible.builtin.raw","kind":"task_start","task":"t","v":1}"#, true),
        (r#"{"kind":"stats","hosts":7,"x":"a"b"kind":"task_start"}"#, true),
        // The kind task_start, also with a member that the table does not name.
        (r#"{"kind":"task_start","action":"a","extra":1,"task":"t","v":1}"#, true),
        // Another start.
        (r#"{"action":"ansible.builtin.raw","extra":1,"kind":"task_start","task":"t","v":1}"#, true),
        (r#"{"hosts":7,"kind":"stats","v":1}"#, true),
        (r#" {"kind":"stats","extra":1}"#, true),
        (r#"{ "kind":"stats","extra":1}"#, true),
        // A name that is not a plain lower-case word: an escape can spell `task_start`.
        (r#"{"kind":"task\u005fstart","extra":1}"#, true),
        (r#"{"kind":"Stats","extra":1}"#, true),
        // The kept start ends inside the name.
        (r#"{"kind":"stat"#, true),
        (r#"{"kind":""#, true),
    ];
    for (line, stops) in cases {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("events.jsonl");
        let mut r = reader(&path);
        append(&path, format!("{line}\n").as_bytes());
        poll(&mut r, &Scrubber::default(), false);
        assert_eq!(r.refusal().is_some(), stops, "{line}");
    }
}

/// 4.25: a writer in the controller appends `{"kind":"play_start"` with no line end. The next line of the plugin,
/// a `task_start` of a refused module, joins it. The joined line starts with the kind `play_start`, and before the change
/// it stopped nothing. Now the marker `"kind":"task_start"` in the refused line stops the run. The marker can also come
/// above the kept bytes of a line, and it can be split between two polls.
#[test]
fn p4_25_a_refused_line_with_the_task_start_marker_stops_the_run_at_any_place() {
    let scrub = Scrubber::default();
    // The joined line.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("events.jsonl");
    let mut r = reader(&path);
    append(&path, br#"{"kind":"play_start""#);
    assert!(poll(&mut r, &scrub, false).is_empty());
    let line = plugin_line("task_start", r#""action":"ansible.builtin.raw","task":"t""#);
    append(&path, format!("{line}\n").as_bytes());
    poll(&mut r, &scrub, false);
    assert_eq!(r.refusal(), Some(&Refusal::Unreadable));
    // The marker is above the kept bytes of the line (the bound is 1,024 bytes).
    let path = dir.path().join("long.jsonl");
    let mut r = EventReader::new(&path, 1024, 1024, 100);
    let long = format!(r#"{{"kind":"play_start","pad":"{}"{line}"#, "x".repeat(5000));
    append(&path, format!("{long}\n").as_bytes());
    let lines = poll(&mut r, &scrub, false);
    assert!(lines[0].contains(r#""kind":"invalid""#), "{}", lines[0]);
    assert_eq!(r.refusal(), Some(&Refusal::Unreadable));
    // The marker is split between two polls.
    let path = dir.path().join("split.jsonl");
    let mut r = reader(&path);
    append(&path, br#"{"kind":"play_start","a":1,"kind":"task_"#);
    assert!(poll(&mut r, &scrub, false).is_empty());
    assert!(r.refusal().is_none());
    append(&path, b"start\"}\n");
    poll(&mut r, &scrub, false);
    assert_eq!(r.refusal(), Some(&Refusal::Unreadable));
    // A line of another kind, refused, with no marker, still stops nothing, and the state of the marker does not leak
    // into the next line.
    let path = dir.path().join("clean.jsonl");
    let mut r = reader(&path);
    append(&path, br#"{"kind":"play_start","a":1,"kind":"task_start""#);
    append(&path, b"\n");
    append(&path, br#"{"kind":"play_start","a":1}"#);
    append(&path, b"\n");
    poll(&mut r, &scrub, false);
    assert_eq!(r.refusal(), Some(&Refusal::Unreadable), "the first line stops the run");
    let path = dir.path().join("leak.jsonl");
    let mut r = reader(&path);
    append(&path, br#"{"kind":"play_start","a":1,"kind":"task_start"#);
    append(&path, b"\n");
    append(&path, br#"{"kind":"play_start","a":1}"#);
    append(&path, b"\n");
    poll(&mut r, &scrub, false);
    assert!(r.refusal().is_none(), "the tail of one line does not join the next line");
}
