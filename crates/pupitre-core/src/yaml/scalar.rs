// SPDX-License-Identifier: MIT OR Apache-2.0
//! The type of a plain scalar with the rules of YAML 1.1, as PyYAML and Ansible give it (2.5).
//!
//! The functions follow the implicit resolvers and the constructors of PyYAML 6, one for one.
//! A text that PyYAML types but cannot build, for example an integer with no digit, is an error
//! here too. The reader never changes a text to make it fit.

use super::Value;

/// The type of a plain scalar, or a reason why the scalar is not valid.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Typed {
    /// A value of the tree.
    Value(Value),
    /// The merge key `<<` (2.5).
    Merge,
    /// The value `=` of YAML 1.1. ansible-core refuses it.
    Equals,
    /// A text that PyYAML types and cannot build.
    Invalid(&'static str),
}

const BOOLS: [(&str, bool); 18] = [
    ("yes", true),
    ("Yes", true),
    ("YES", true),
    ("no", false),
    ("No", false),
    ("NO", false),
    ("true", true),
    ("True", true),
    ("TRUE", true),
    ("false", false),
    ("False", false),
    ("FALSE", false),
    ("on", true),
    ("On", true),
    ("ON", true),
    ("off", false),
    ("Off", false),
    ("OFF", false),
];

/// The type of the text of a plain scalar, with the order of the resolvers of PyYAML: bool,
/// float, int, merge, null, timestamp, value.
pub(crate) fn resolve(text: &str) -> Typed {
    if let Some((_, b)) = BOOLS.iter().find(|(word, _)| *word == text) {
        return Typed::Value(Value::Bool(*b));
    }
    if is_float(text) {
        return float(text);
    }
    if is_int(text) {
        return int(text);
    }
    match text {
        "<<" => return Typed::Merge,
        "~" | "null" | "Null" | "NULL" | "" => return Typed::Value(Value::Null),
        "=" => return Typed::Equals,
        _ => {}
    }
    if let Some(stamp) = timestamp(text) {
        return stamp;
    }
    Typed::Value(Value::Str(text.to_string()))
}

/// True when the text is not a string for the implicit resolvers. Python matches `$` before a
/// last U+000A too, so a text with a last U+000A counts with and without it.
pub(crate) fn resolves_to_non_string(text: &str) -> bool {
    let non_string = |t: &str| !matches!(resolve(t), Typed::Value(Value::Str(_)));
    non_string(text) || text.strip_suffix('\n').is_some_and(non_string)
}

fn digits(b: &[u8], allowed: impl Fn(u8) -> bool) -> usize {
    b.iter().take_while(|c| allowed(**c)).count()
}

fn is_digit(c: u8) -> bool {
    c.is_ascii_digit()
}

fn is_digit_or_underscore(c: u8) -> bool {
    c.is_ascii_digit() || c == b'_'
}

/// The float resolver of PyYAML.
fn is_float(text: &str) -> bool {
    let b = text.as_bytes();
    let Some(&first) = b.first() else { return false };
    if !(first == b'-' || first == b'+' || first == b'.' || first.is_ascii_digit()) {
        return false;
    }
    let (signed, rest) = match first {
        b'-' | b'+' => (true, &b[1..]),
        _ => (false, b),
    };
    // [-+]?\.(?:inf|Inf|INF)  and  \.(?:nan|NaN|NAN)
    if matches!(rest, b".inf" | b".Inf" | b".INF") {
        return true;
    }
    if !signed && matches!(rest, b".nan" | b".NaN" | b".NAN") {
        return true;
    }
    // \.[0-9][0-9_]*(?:[eE][-+][0-9]+)?   (no sign)
    if !signed && rest.first() == Some(&b'.') {
        let r = &rest[1..];
        if r.first().is_some_and(|c| c.is_ascii_digit()) {
            let n = digits(r, is_digit_or_underscore);
            return exponent_ok(&r[n..]);
        }
        return false;
    }
    // [-+]?[0-9][0-9_]*  then  \.[0-9_]*(?:[eE][-+][0-9]+)?   or   (?::[0-5]?[0-9])+\.[0-9_]*
    if !rest.first().is_some_and(|c| c.is_ascii_digit()) {
        return false;
    }
    let n = digits(rest, is_digit_or_underscore);
    let after = &rest[n..];
    if after.first() == Some(&b'.') {
        let r = &after[1..];
        let m = digits(r, is_digit_or_underscore);
        return exponent_ok(&r[m..]);
    }
    if after.first() == Some(&b':') {
        let (groups, tail) = sexagesimal_groups(after);
        return groups > 0 && tail.first() == Some(&b'.') && tail[1..].iter().all(|c| is_digit_or_underscore(*c));
    }
    false
}

/// `(?:[eE][-+][0-9]+)?$`
fn exponent_ok(b: &[u8]) -> bool {
    match b {
        [] => true,
        [e, sign, rest @ ..] if (*e == b'e' || *e == b'E') && (*sign == b'-' || *sign == b'+') => {
            !rest.is_empty() && rest.iter().all(|c| c.is_ascii_digit())
        }
        _ => false,
    }
}

/// `(?::[0-5]?[0-9])+` at the start of `b`: the number of groups and the rest. The match is
/// greedy with the one back step that a regex does: a group is one digit or two digits.
fn sexagesimal_groups(b: &[u8]) -> (usize, &[u8]) {
    let mut groups = 0;
    let mut rest = b;
    while rest.first() == Some(&b':') {
        let r = &rest[1..];
        let take = match (r.first(), r.get(1)) {
            (Some(a), Some(c)) if (b'0'..=b'5').contains(a) && c.is_ascii_digit() => 2,
            (Some(a), _) if a.is_ascii_digit() => 1,
            _ => break,
        };
        groups += 1;
        rest = &r[take..];
    }
    (groups, rest)
}

fn float(text: &str) -> Typed {
    let lower: String = text.chars().filter(|c| *c != '_').collect::<String>().to_ascii_lowercase();
    let (sign, body) = match lower.as_bytes()[0] {
        b'-' => (-1.0, &lower[1..]),
        b'+' => (1.0, &lower[1..]),
        _ => (1.0, &lower[..]),
    };
    if body == ".inf" {
        return Typed::Value(Value::Float(sign * f64::INFINITY));
    }
    if body == ".nan" {
        return Typed::Value(Value::Float(f64::NAN));
    }
    if body.contains(':') {
        let mut total = 0.0_f64;
        let mut base = 1.0_f64;
        for part in body.rsplit(':') {
            match parse_float(part) {
                Some(v) => total += v * base,
                None => return Typed::Invalid("a float that Python cannot read"),
            }
            base *= 60.0;
        }
        return Typed::Value(Value::Float(sign * total));
    }
    match parse_float(body) {
        Some(v) => Typed::Value(Value::Float(sign * v)),
        None => Typed::Invalid("a float that Python cannot read"),
    }
}

/// The `float()` of Python for the forms that the resolver lets through.
fn parse_float(text: &str) -> Option<f64> {
    if text.is_empty() {
        return None;
    }
    text.parse::<f64>().ok()
}

/// The int resolver of PyYAML.
fn is_int(text: &str) -> bool {
    let b = text.as_bytes();
    let Some(&first) = b.first() else { return false };
    if !(first == b'-' || first == b'+' || first.is_ascii_digit()) {
        return false;
    }
    let rest = if first == b'-' || first == b'+' { &b[1..] } else { b };
    if rest.is_empty() {
        return false;
    }
    // [-+]?0b[0-1_]+
    if let Some(r) = rest.strip_prefix(b"0b")
        && !r.is_empty()
        && r.iter().all(|c| matches!(c, b'0' | b'1' | b'_'))
    {
        return true;
    }
    // [-+]?0x[0-9a-fA-F_]+
    if let Some(r) = rest.strip_prefix(b"0x")
        && !r.is_empty()
        && r.iter().all(|c| c.is_ascii_hexdigit() || *c == b'_')
    {
        return true;
    }
    // [-+]?0[0-7_]+
    if rest[0] == b'0' && rest.len() > 1 && rest[1..].iter().all(|c| matches!(c, b'0'..=b'7' | b'_')) {
        return true;
    }
    // [-+]?(?:0|[1-9][0-9_]*)
    if rest == b"0" {
        return true;
    }
    if (b'1'..=b'9').contains(&rest[0]) {
        let n = digits(rest, is_digit_or_underscore);
        if n == rest.len() {
            return true;
        }
        // [-+]?[1-9][0-9_]*(?::[0-5]?[0-9])+
        let (groups, tail) = sexagesimal_groups(&rest[n..]);
        return groups > 0 && tail.is_empty();
    }
    false
}

fn int(text: &str) -> Typed {
    let clean: String = text.chars().filter(|c| *c != '_').collect();
    let (negative, body) = match clean.as_bytes()[0] {
        b'-' => (true, &clean[1..]),
        b'+' => (false, &clean[1..]),
        _ => (false, &clean[..]),
    };
    let magnitude: Option<u128> = if body == "0" {
        Some(0)
    } else if let Some(r) = body.strip_prefix("0b") {
        parse_radix(r, 2)
    } else if let Some(r) = body.strip_prefix("0x") {
        parse_radix(r, 16)
    } else if body.starts_with('0') {
        parse_radix(body, 8)
    } else if body.contains(':') {
        let mut total: u128 = 0;
        let mut base: u128 = 1;
        let mut ok = true;
        for part in body.rsplit(':') {
            match part.parse::<u128>().ok().and_then(|v| v.checked_mul(base)).and_then(|v| total.checked_add(v)) {
                Some(t) => total = t,
                None => {
                    ok = false;
                    break;
                }
            }
            base = base.saturating_mul(60);
        }
        ok.then_some(total)
    } else {
        parse_radix(body, 10)
    };
    let Some(m) = magnitude else {
        return Typed::Invalid("an integer that is not valid or that has more than 127 bits");
    };
    let signed = if negative {
        if m == 1u128 << 127 { Some(i128::MIN) } else { i128::try_from(m).map(|v| -v).ok() }
    } else {
        i128::try_from(m).ok()
    };
    match signed {
        Some(v) => Typed::Value(Value::Int(v)),
        None => Typed::Invalid("an integer that is not valid or that has more than 127 bits"),
    }
}

fn parse_radix(text: &str, radix: u32) -> Option<u128> {
    if text.is_empty() {
        return None;
    }
    u128::from_str_radix(text, radix).ok()
}

/// A timestamp: the resolver of PyYAML and the checks of `datetime`. A date with no time keeps
/// its text. A value with a time is a timestamp with no text: the two parsers agree on the type
/// and the tree needs no more.
fn timestamp(text: &str) -> Option<Typed> {
    let b = text.as_bytes();
    if !b.first().is_some_and(u8::is_ascii_digit) {
        return None;
    }
    let num = |s: &[u8]| -> u32 { s.iter().fold(0u32, |a, c| a * 10 + u32::from(c - b'0')) };
    // YYYY-MM-DD
    if b.len() == 10 && b[4] == b'-' && b[7] == b'-' && [0, 1, 2, 3, 5, 6, 8, 9].iter().all(|i| b[*i].is_ascii_digit())
    {
        let (y, m, d) = (num(&b[0..4]), num(&b[5..7]), num(&b[8..10]));
        return Some(if valid_date(y, m, d) {
            Typed::Value(Value::Timestamp(text.to_string()))
        } else {
            Typed::Invalid("a date that Python cannot build")
        });
    }
    // YYYY-M(M)-D(D) then T, t or blanks, h(h):mm:ss, an optional fraction and an optional zone.
    if b.len() < 4 || !b[..4].iter().all(u8::is_ascii_digit) || b.get(4) != Some(&b'-') {
        return None;
    }
    let y = num(&b[0..4]);
    let mut i = 5;
    let n = digits(&b[i..], is_digit).min(2);
    if n == 0 {
        return None;
    }
    let m = num(&b[i..i + n]);
    i += n;
    if b.get(i) != Some(&b'-') {
        return None;
    }
    i += 1;
    let n = digits(&b[i..], is_digit).min(2);
    if n == 0 {
        return None;
    }
    let d = num(&b[i..i + n]);
    i += n;
    match b.get(i) {
        Some(b'T' | b't') => i += 1,
        Some(b' ' | b'\t') => i += digits(&b[i..], |c| c == b' ' || c == b'\t'),
        _ => return None,
    }
    let n = digits(&b[i..], is_digit).min(2);
    if n == 0 {
        return None;
    }
    let hour = num(&b[i..i + n]);
    i += n;
    let two = |i: usize| -> Option<u32> {
        (b.len() >= i + 2 && b[i].is_ascii_digit() && b[i + 1].is_ascii_digit()).then(|| num(&b[i..i + 2]))
    };
    if b.get(i) != Some(&b':') {
        return None;
    }
    let minute = two(i + 1)?;
    i += 3;
    if b.get(i) != Some(&b':') {
        return None;
    }
    let second = two(i + 1)?;
    i += 3;
    if b.get(i) == Some(&b'.') {
        i += 1;
        i += digits(&b[i..], is_digit);
    }
    // (?:[ \t]*(?:Z|[-+][0-9][0-9]?(?::[0-9][0-9])?))?$
    let tail = &b[i..];
    let after = &tail[digits(tail, |c| c == b' ' || c == b'\t')..];
    let zone_ok = match after {
        [] => after.len() == tail.len(),
        [b'Z'] => true,
        [b'-' | b'+', r @ ..] => {
            let h = digits(r, is_digit).min(2);
            h > 0
                && match &r[h..] {
                    [] => true,
                    [b':', x, y] => x.is_ascii_digit() && y.is_ascii_digit(),
                    _ => false,
                }
        }
        _ => false,
    };
    if !zone_ok {
        return None;
    }
    Some(if valid_date(y, m, d) && hour < 24 && minute < 60 && second < 60 {
        Typed::Value(Value::Timestamp(String::new()))
    } else {
        Typed::Invalid("a date or a time that Python cannot build")
    })
}

fn valid_date(year: u32, month: u32, day: u32) -> bool {
    if !(1..=9999).contains(&year) || !(1..=12).contains(&month) || day == 0 {
        return false;
    }
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days = match month {
        2 => 28 + u32::from(leap),
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    day <= days
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(text: &str) -> Value {
        match resolve(text) {
            Typed::Value(v) => v,
            other => panic!("{text}: {other:?}"),
        }
    }

    #[test]
    fn booleans_and_null_of_yaml_1_1() {
        for word in ["yes", "Yes", "YES", "true", "True", "TRUE", "on", "On", "ON"] {
            assert_eq!(typed(word), Value::Bool(true), "{word}");
        }
        for word in ["no", "No", "NO", "false", "False", "FALSE", "off", "Off", "OFF"] {
            assert_eq!(typed(word), Value::Bool(false), "{word}");
        }
        for word in ["y", "Y", "n", "N", "yEs", "tRUE", "oN", "t", "f"] {
            assert_eq!(typed(word), Value::Str(word.to_string()), "{word}");
        }
        for word in ["~", "null", "Null", "NULL", ""] {
            assert_eq!(typed(word), Value::Null, "{word}");
        }
        assert_eq!(typed("nUll"), Value::Str("nUll".into()));
    }

    #[test]
    fn integers_of_yaml_1_1() {
        assert_eq!(typed("0644"), Value::Int(0o644));
        assert_eq!(typed("0o14"), Value::Str("0o14".into()));
        assert_eq!(typed("0x1F"), Value::Int(31));
        assert_eq!(typed("0b101"), Value::Int(5));
        assert_eq!(typed("1_000"), Value::Int(1000));
        assert_eq!(typed("-12"), Value::Int(-12));
        assert_eq!(typed("+7"), Value::Int(7));
        assert_eq!(typed("-0"), Value::Int(0));
        assert_eq!(typed("0"), Value::Int(0));
        assert_eq!(typed("00"), Value::Int(0));
        assert_eq!(typed("1:30"), Value::Int(90));
        assert_eq!(typed("1:30:15"), Value::Int(5415));
        assert_eq!(typed("-1:00"), Value::Int(-60));
        assert_eq!(typed("08"), Value::Str("08".into()));
        assert_eq!(typed("0_8"), Value::Str("0_8".into()));
        assert_eq!(typed("1:60"), Value::Str("1:60".into()));
        assert_eq!(typed("1__0"), Value::Int(10));
        assert_eq!(typed("12abc"), Value::Str("12abc".into()));
        assert!(matches!(resolve("0b_"), Typed::Invalid(_)));
        assert!(matches!(resolve("0x_"), Typed::Invalid(_)));
        assert!(matches!(resolve("99999999999999999999999999999999999999999"), Typed::Invalid(_)));
        assert_eq!(typed("-170141183460469231731687303715884105728"), Value::Int(i128::MIN));
        assert_eq!(typed("170141183460469231731687303715884105727"), Value::Int(i128::MAX));
        assert!(matches!(resolve("170141183460469231731687303715884105728"), Typed::Invalid(_)));
    }

    #[test]
    fn floats_of_yaml_1_1() {
        assert_eq!(typed("1.5"), Value::Float(1.5));
        assert_eq!(typed("-1.5"), Value::Float(-1.5));
        assert_eq!(typed(".5"), Value::Float(0.5));
        assert_eq!(typed("1."), Value::Float(1.0));
        assert_eq!(typed("1.0e+3"), Value::Float(1000.0));
        assert_eq!(typed("1.0E-2"), Value::Float(0.01));
        assert_eq!(typed("1_0.5"), Value::Float(10.5));
        assert_eq!(typed("1:30.5"), Value::Float(90.5));
        assert_eq!(typed(".inf"), Value::Float(f64::INFINITY));
        assert_eq!(typed("-.INF"), Value::Float(f64::NEG_INFINITY));
        assert!(matches!(typed(".NaN"), Value::Float(f) if f.is_nan()));
        // The exponent needs a sign in YAML 1.1, so these are strings.
        assert_eq!(typed("1e3"), Value::Str("1e3".into()));
        assert_eq!(typed("1.0e3"), Value::Str("1.0e3".into()));
        assert_eq!(typed("-.nan"), Value::Str("-.nan".into()));
        assert_eq!(typed("."), Value::Str(".".into()));
        assert_eq!(typed("+.5"), Value::Str("+.5".into()));
    }

    #[test]
    fn merge_and_value_have_no_value() {
        assert_eq!(resolve("<<"), Typed::Merge);
        assert_eq!(resolve("="), Typed::Equals);
    }

    #[test]
    fn timestamps() {
        assert_eq!(typed("2001-12-14"), Value::Timestamp("2001-12-14".into()));
        assert_eq!(typed("2001-12-14t21:59:43.10-05:00"), Value::Timestamp(String::new()));
        assert_eq!(typed("2001-12-14 21:59:43.10 -5"), Value::Timestamp(String::new()));
        assert_eq!(typed("2001-12-15 2:59:43.10"), Value::Timestamp(String::new()));
        assert_eq!(typed("2001-12-14 21:59:43 Z"), Value::Timestamp(String::new()));
        assert_eq!(typed("2001-1-1"), Value::Str("2001-1-1".into()));
        assert_eq!(typed("2001-12-14x"), Value::Str("2001-12-14x".into()));
        assert!(matches!(resolve("2001-13-14"), Typed::Invalid(_)));
        assert!(matches!(resolve("2001-02-29"), Typed::Invalid(_)));
        assert!(matches!(resolve("2001-02-28T24:00:00"), Typed::Invalid(_)));
        assert_eq!(typed("2000-02-29"), Value::Timestamp("2000-02-29".into()));
    }

    #[test]
    fn a_last_line_end_counts_for_the_non_string_check() {
        assert!(resolves_to_non_string("yes"));
        assert!(resolves_to_non_string("yes\n"));
        assert!(resolves_to_non_string("5\n"));
        assert!(!resolves_to_non_string("{{ x }}"));
        assert!(!resolves_to_non_string("hello\n"));
    }
}
