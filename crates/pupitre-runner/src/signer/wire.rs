// SPDX-License-Identifier: MIT OR Apache-2.0
//! The data types of the SSH protocol (RFC 4251, 5): `byte`, `boolean`, `uint32`, `string`,
//! `mpint` and `name-list`. The broker, the signer and the codec of `PROTOCOL.mux` use them.
//! Each read checks its bounds, and a reader that has bytes left at its end is an error.

use std::fmt;

/// A message that does not have the form of its type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WireError;

impl fmt::Display for WireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a message does not have the form of its type")
    }
}

impl std::error::Error for WireError {}

/// A reader of the data types.
#[derive(Debug, Clone)]
pub struct Reader<'a> {
    bytes: &'a [u8],
}

impl<'a> Reader<'a> {
    /// A reader of the bytes.
    pub fn new(bytes: &'a [u8]) -> Reader<'a> {
        Reader { bytes }
    }

    /// The bytes that are not read yet.
    pub fn rest(&self) -> &'a [u8] {
        self.bytes
    }

    /// True when each byte is read.
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// The count of bytes.
    pub fn take(&mut self, n: usize) -> Result<&'a [u8], WireError> {
        let (head, rest) = self.bytes.split_at_checked(n).ok_or(WireError)?;
        self.bytes = rest;
        Ok(head)
    }

    /// A `byte`.
    pub fn u8(&mut self) -> Result<u8, WireError> {
        Ok(self.take(1)?[0])
    }

    /// A `boolean`: 0 is false, each other value is true (RFC 4251, 5).
    pub fn bool(&mut self) -> Result<bool, WireError> {
        Ok(self.u8()? != 0)
    }

    /// A `uint32`.
    pub fn u32(&mut self) -> Result<u32, WireError> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// A `uint64`.
    pub fn u64(&mut self) -> Result<u64, WireError> {
        let b = self.take(8)?;
        let mut bytes = [0u8; 8];
        bytes.copy_from_slice(b);
        Ok(u64::from_be_bytes(bytes))
    }

    /// A `string`.
    pub fn string(&mut self) -> Result<&'a [u8], WireError> {
        let len = usize::try_from(self.u32()?).map_err(|_| WireError)?;
        self.take(len)
    }

    /// A `string` of UTF-8 text.
    pub fn text(&mut self) -> Result<&'a str, WireError> {
        std::str::from_utf8(self.string()?).map_err(|_| WireError)
    }

    /// A `name-list`: names separated by commas, each one 1 or more bytes of printable ASCII
    /// with no comma (RFC 4251, 5).
    pub fn name_list(&mut self) -> Result<Vec<&'a str>, WireError> {
        let text = self.text()?;
        if text.is_empty() {
            return Ok(Vec::new());
        }
        let names: Vec<&str> = text.split(',').collect();
        if names.iter().any(|n| n.is_empty() || !n.bytes().all(|b| (0x21..=0x7e).contains(&b))) {
            return Err(WireError);
        }
        Ok(names)
    }

    /// A positive `mpint` with no sign byte that is not needed: the magnitude, big-endian.
    pub fn mpint_positive(&mut self) -> Result<&'a [u8], WireError> {
        let n = self.string()?;
        match n {
            [] => Ok(n),
            [first, ..] if first & 0x80 != 0 => Err(WireError),
            [0] => Err(WireError),
            [0, second, ..] if second & 0x80 == 0 => Err(WireError),
            [0, rest @ ..] => Ok(rest),
            _ => Ok(n),
        }
    }

    /// The end: no byte may remain.
    pub fn finish(&self) -> Result<(), WireError> {
        if self.bytes.is_empty() { Ok(()) } else { Err(WireError) }
    }
}

/// A writer of the data types.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Writer(pub Vec<u8>);

impl Writer {
    /// An empty writer.
    pub fn new() -> Writer {
        Writer(Vec::new())
    }

    /// The bytes.
    pub fn into_bytes(self) -> Vec<u8> {
        self.0
    }

    /// A `byte`.
    pub fn u8(&mut self, v: u8) -> &mut Writer {
        self.0.push(v);
        self
    }

    /// A `boolean`.
    pub fn bool(&mut self, v: bool) -> &mut Writer {
        self.u8(u8::from(v))
    }

    /// A `uint32`.
    pub fn u32(&mut self, v: u32) -> &mut Writer {
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }

    /// A `uint64`.
    pub fn u64(&mut self, v: u64) -> &mut Writer {
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }

    /// Raw bytes with no length.
    pub fn raw(&mut self, v: &[u8]) -> &mut Writer {
        self.0.extend_from_slice(v);
        self
    }

    /// A `string`. A string above `u32::MAX` bytes cannot exist in the protocol: the callers
    /// bound each length far below it.
    pub fn string(&mut self, v: &[u8]) -> &mut Writer {
        self.u32(u32::try_from(v.len()).unwrap_or(u32::MAX));
        self.raw(v)
    }

    /// A `string` of text.
    pub fn text(&mut self, v: &str) -> &mut Writer {
        self.string(v.as_bytes())
    }

    /// A `name-list`.
    pub fn name_list(&mut self, names: &[&str]) -> &mut Writer {
        self.text(&names.join(","))
    }

    /// An `mpint` of a positive number, given big-endian. Leading zero bytes are removed, and a
    /// zero byte comes first when the top bit is set.
    pub fn mpint_positive(&mut self, n: &[u8]) -> &mut Writer {
        let first = n.iter().position(|b| *b != 0).unwrap_or(n.len());
        let n = &n[first..];
        if n.first().is_some_and(|b| b & 0x80 != 0) {
            self.u32(u32::try_from(n.len() + 1).unwrap_or(u32::MAX));
            self.u8(0);
            self.raw(n)
        } else {
            self.string(n)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The examples of RFC 4251, section 5.
    #[test]
    fn the_examples_of_rfc_4251() {
        let cases: [(&[u8], &[u8]); 5] = [
            (&[], &[0, 0, 0, 0]),
            (
                &[0x09, 0xa3, 0x78, 0xf9, 0xb2, 0xe3, 0x32, 0xa7],
                &[0, 0, 0, 8, 0x09, 0xa3, 0x78, 0xf9, 0xb2, 0xe3, 0x32, 0xa7],
            ),
            (&[0x80], &[0, 0, 0, 2, 0, 0x80]),
            (&[0, 0, 0x80], &[0, 0, 0, 2, 0, 0x80]),
            (&[0x7f], &[0, 0, 0, 1, 0x7f]),
        ];
        for (n, wire) in cases {
            let mut w = Writer::new();
            w.mpint_positive(n);
            assert_eq!(w.0, wire, "{n:?}");
            let first = n.iter().position(|b| *b != 0).unwrap_or(n.len());
            assert_eq!(Reader::new(wire).mpint_positive().unwrap(), &n[first..]);
        }
        // A negative number and a sign byte that is not needed.
        assert!(Reader::new(&[0, 0, 0, 1, 0x80]).mpint_positive().is_err());
        assert!(Reader::new(&[0, 0, 0, 2, 0, 0x7f]).mpint_positive().is_err());
        let mut w = Writer::new();
        w.name_list(&["zlib", "none"]);
        assert_eq!(w.0, b"\0\0\0\x09zlib,none");
        assert_eq!(Reader::new(&w.0).name_list().unwrap(), vec!["zlib", "none"]);
        assert_eq!(Reader::new(b"\0\0\0\0").name_list().unwrap(), Vec::<&str>::new());
        assert!(Reader::new(b"\0\0\0\x05zlib,").name_list().is_err());
    }

    #[test]
    fn each_read_checks_its_bounds() {
        let mut r = Reader::new(&[0, 0, 0, 9, 1, 2]);
        assert!(r.string().is_err());
        let mut r = Reader::new(&[0, 0, 0]);
        assert!(r.u32().is_err());
        let mut r = Reader::new(&[1, 2]);
        assert!(r.u8().is_ok());
        assert!(r.finish().is_err());
    }
}
