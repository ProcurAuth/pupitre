// SPDX-License-Identifier: MIT OR Apache-2.0
//! The ids of 2.1 that this module keeps: the run id. Each type checks its rule at parse and never changes
//! a text to make it fit.

use std::fmt;

/// An id that breaks its rule (2.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdError {
    /// The name of the id, for example `a run id`.
    pub what: &'static str,
    /// The rule, for example the rule of a run id.
    pub rule: &'static str,
    /// The text that the caller gave, as a JSON string.
    pub found: String,
}

impl fmt::Display for IdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "expected {} that matches {}, found {}", self.what, self.rule, self.found)
    }
}

impl std::error::Error for IdError {}

pub(crate) fn error(what: &'static str, rule: &'static str, text: &str) -> IdError {
    IdError { what, rule, found: crate::json::string_form(text) }
}

/// A run id: a UUID version 7 in the form `8-4-4-4-12`, lower-case hexadecimal (2.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RunId([u8; 16]);

/// The rule of a run id.
pub const RUN_ID_RULE: &str = "a UUID version 7 in the form 8-4-4-4-12, lower-case hexadecimal";

impl RunId {
    /// Make a run id from a time in milliseconds since the Unix epoch and 10 random bytes.
    /// The caller gives the random bytes: this crate has no source of randomness.
    pub fn from_parts(unix_ms: u64, random: [u8; 10]) -> RunId {
        let mut b = [0u8; 16];
        let ms = unix_ms.to_be_bytes();
        b[..6].copy_from_slice(&ms[2..]);
        b[6..].copy_from_slice(&random);
        b[6] = 0x70 | (b[6] & 0x0f);
        b[8] = 0x80 | (b[8] & 0x3f);
        RunId(b)
    }

    /// Read the text form of 2.1.
    pub fn parse(text: &str) -> Result<RunId, IdError> {
        let bad = || error("a run id", RUN_ID_RULE, text);
        let bytes = text.as_bytes();
        if bytes.len() != 36 {
            return Err(bad());
        }
        let mut out = [0u8; 16];
        let mut n = 0;
        let mut i = 0;
        while i < 36 {
            if matches!(i, 8 | 13 | 18 | 23) {
                if bytes[i] != b'-' {
                    return Err(bad());
                }
                i += 1;
                continue;
            }
            let hex = |c: u8| match c {
                b'0'..=b'9' => Some(c - b'0'),
                b'a'..=b'f' => Some(c - b'a' + 10),
                _ => None,
            };
            let (Some(hi), Some(lo)) = (hex(bytes[i]), hex(bytes[i + 1])) else {
                return Err(bad());
            };
            out[n] = (hi << 4) | lo;
            n += 1;
            i += 2;
        }
        if out[6] >> 4 != 7 || out[8] >> 6 != 0b10 {
            return Err(bad());
        }
        Ok(RunId(out))
    }

    /// The time of the id, in milliseconds since the Unix epoch.
    pub fn unix_ms(&self) -> u64 {
        let mut ms = [0u8; 8];
        ms[2..].copy_from_slice(&self.0[..6]);
        u64::from_be_bytes(ms)
    }
}

impl fmt::Display for RunId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, byte) in self.0.iter().enumerate() {
            if matches!(i, 4 | 6 | 8 | 10) {
                f.write_str("-")?;
            }
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p2_1_run_ids_round_trip_and_keep_the_time() {
        let id = RunId::from_parts(1_795_514_400_000, [0xff; 10]);
        let text = id.to_string();
        assert_eq!(text.len(), 36);
        assert_eq!(&text[14..15], "7");
        assert_eq!(RunId::parse(&text).unwrap(), id);
        assert_eq!(id.unix_ms(), 1_795_514_400_000);
        let later = RunId::from_parts(1_795_514_400_001, [0; 10]);
        assert!(later > id);
        assert!(RunId::parse(&text.to_uppercase()).is_err());
        assert!(RunId::parse("0193a1f2-7c4e-4d10-8a3b-5c2e9f0d1a42").is_err());
    }
}
