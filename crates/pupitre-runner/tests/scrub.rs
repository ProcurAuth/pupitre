// SPDX-License-Identifier: MIT OR Apache-2.0
//! Tests of the scrubber (4.26) through its public interface.

use pupitre_runner::scrub::{REPLACEMENT, Scrubber, StreamScrubber};

const PASSWORD: &[u8] = b"pa\"ss\\word'x1";

fn stream(scrubber: &Scrubber, input: &[u8], chunk: usize) -> Vec<u8> {
    let mut stream = StreamScrubber::new(scrubber.clone());
    let mut out = Vec::new();
    for part in input.chunks(chunk) {
        out.extend(stream.push(part));
    }
    out.extend(stream.finish());
    out
}

/// 4.26: each form that the section names is replaced: the raw bytes, the JSON string form, the
/// JSON form of the JSON form, the Python `repr` and its JSON form.
#[test]
fn p4_26_each_form_is_replaced() {
    let scrubber = Scrubber::new([PASSWORD]);
    assert_eq!(REPLACEMENT, b"[secret]");
    let cases: [(&[u8], &[u8]); 5] = [
        // The raw bytes.
        (b"a pa\"ss\\word'x1 b", b"a [secret] b"),
        // The JSON form, as in an event line.
        (br#"{"message":"pa\"ss\\word'x1"}"#, br#"{"message":"[secret]"}"#),
        // The JSON form of the JSON form: a `diff` that the plugin made with `json.dumps`.
        (br#"{"diff":"{\"a\": \"pa\\\"ss\\\\word'x1\"}"}"#, br#"{"diff":"{\"a\": \"[secret]\"}"}"#),
        // The `repr` form that Python makes for a text with `str()` of a dictionary.
        (br#"{'a': 'pa"ss\\word\'x1'}"#, br#"{'a': '[secret]'}"#),
        // The JSON form of the `repr` form.
        (br#"{"message":"{'a': 'pa\"ss\\\\word\\'x1'}"}"#, br#"{"message":"{'a': '[secret]'}"}"#),
    ];
    for (input, expected) in cases {
        assert_eq!(scrubber.scrub(input), expected, "{}", String::from_utf8_lossy(input));
    }
}

/// 4.26: the match is exact, on bytes. Another form of the password stays: the scrubber does not
/// find it.
#[test]
fn p4_26_the_match_is_exact_and_other_forms_stay() {
    let scrubber = Scrubber::new([b"correct horse".as_slice()]);
    assert_eq!(scrubber.scrub(b"correct  horse"), b"correct  horse");
    assert_eq!(scrubber.scrub(b"Correct horse"), b"Correct horse");
    // A base64 form is not found.
    let base64 = b"Y29ycmVjdCBob3JzZQ==";
    assert_eq!(scrubber.scrub(base64), base64);
    // A scrubber with no value changes nothing.
    assert_eq!(Scrubber::default().scrub(b"anything"), b"anything");
    assert_eq!(Scrubber::default().longest(), 0);
}

/// 4.26: copies that overlap become one `[secret]`, so no part stays. Copies that touch with no
/// overlap become one `[secret]` each.
#[test]
fn p4_26_overlapping_and_touching_copies() {
    let scrubber = Scrubber::new([b"hunter-22".as_slice()]);
    assert_eq!(scrubber.scrub(b"hunter-22hunter-22"), b"[secret][secret]");
    let overlap = Scrubber::new([b"abcdefgh".as_slice(), b"efghijkl".as_slice()]);
    assert_eq!(overlap.scrub(b"abcdefghijkl"), b"[secret]");
    let itself = Scrubber::new([b"aaaaaaaa".as_slice()]);
    assert_eq!(itself.scrub(b"aaaaaaaaaaa"), b"[secret]");
}

/// 4.26: the stream keeps the last bytes of a chunk, so a value across two chunks is replaced. The
/// output does not depend on the size of the chunks.
#[test]
fn p4_26_a_value_across_the_chunks_is_replaced() {
    let scrubber = Scrubber::new([PASSWORD]);
    let mut input = Vec::new();
    for n in 0..40 {
        input.extend_from_slice(format!("line {n} ").as_bytes());
        input.extend_from_slice(if n % 3 == 0 { PASSWORD } else { b"plain text" });
        input.extend_from_slice(b"\n");
    }
    let whole = scrubber.scrub(&input);
    assert!(!String::from_utf8_lossy(&whole).contains("word'x1"));
    for chunk in [1, 2, 3, 5, 7, 8, 13, 64, 1000] {
        assert_eq!(stream(&scrubber, &input, chunk), whole, "chunks of {chunk} bytes");
    }
}

/// 4.26: the stream never holds more than `longest() - 1` bytes, so a chunk is stored with a
/// short delay and the end of the stream gives the rest.
#[test]
fn p4_26_the_stream_holds_few_bytes() {
    let scrubber = Scrubber::new([b"hunter-22".as_slice()]);
    let mut stream = StreamScrubber::new(scrubber.clone());
    let out = stream.push(b"0123456789");
    assert!(stream.held() < scrubber.longest());
    let rest = stream.finish();
    assert_eq!([out, rest].concat(), b"0123456789");
}

/// 4.31: an adopted run builds its scrubber from the same password, so it gives the same output.
#[test]
fn p4_26_the_same_password_gives_the_same_scrubber() {
    let first = Scrubber::new([PASSWORD]);
    let second = Scrubber::new([PASSWORD]);
    let text = br#"{"message":"pa\"ss\\word'x1"} and pa"ss\word'x1"#;
    assert_eq!(first.scrub(text), second.scrub(text));
    assert_eq!(first.longest(), second.longest());
}

/// A value that is not valid UTF-8 has its raw form only.
#[test]
fn p4_26_a_value_that_is_not_text_has_its_raw_form() {
    let value = [0xff_u8, 0xfe, 0x41, 0x42, 0x43, 0x44, 0x45, 0x46];
    let scrubber = Scrubber::new([value.as_slice()]);
    assert_eq!(scrubber.scrub(&[b'x', 0xff, 0xfe, 0x41, 0x42, 0x43, 0x44, 0x45, 0x46, b'y']), b"x[secret]y");
}
