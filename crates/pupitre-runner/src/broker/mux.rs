// SPDX-License-Identifier: MIT OR Apache-2.0
//! The messages of the protocol of the shared connections of OpenSSH, version 4 (the file
//! `PROTOCOL.mux` of OpenSSH), on the side of the master (4.22 socket rules 2 to 5).
//!
//! A message is a `uint32` length, then its body: a `uint32` type and its fields. The broker reads
//! the messages of the client below and refuses each other message.
//!
//! | Type | Name | Fields after the type |
//! | --- | --- | --- |
//! | `0x00000001` | `MUX_MSG_HELLO` | `uint32` version, then pairs of `string` name and `string` value |
//! | `0x10000002` | `MUX_C_NEW_SESSION` | `uint32` request id, `string` reserved, `uint32` want tty, `uint32` want X11, `uint32` want agent, `uint32` subsystem, `uint32` escape char, `string` terminal, `string` command, `string` environment... |
//! | `0x10000004` | `MUX_C_ALIVE_CHECK` | `uint32` request id |
//! | `0x10000005` | `MUX_C_TERMINATE` | `uint32` request id |
//! | `0x10000009` | `MUX_C_STOP_LISTENING` | `uint32` request id |
//!
//! The client of OpenSSH sends the descriptors of its standard input, output and error after
//! `MUX_C_NEW_SESSION`, each one with one byte of data and a control message `SCM_RIGHTS`.

use crate::signer::wire::{Reader, WireError, Writer};

/// `MUX_MSG_HELLO`
pub const MSG_HELLO: u32 = 0x0000_0001;
/// `MUX_C_NEW_SESSION`
pub const C_NEW_SESSION: u32 = 0x1000_0002;
/// `MUX_C_ALIVE_CHECK`
pub const C_ALIVE_CHECK: u32 = 0x1000_0004;
/// `MUX_C_TERMINATE`
pub const C_TERMINATE: u32 = 0x1000_0005;
/// `MUX_C_OPEN_FWD`
pub const C_OPEN_FWD: u32 = 0x1000_0006;
/// `MUX_C_CLOSE_FWD`
pub const C_CLOSE_FWD: u32 = 0x1000_0007;
/// `MUX_C_NEW_STDIO_FWD`
pub const C_NEW_STDIO_FWD: u32 = 0x1000_0008;
/// `MUX_C_STOP_LISTENING`
pub const C_STOP_LISTENING: u32 = 0x1000_0009;
/// `MUX_C_PROXY`
pub const C_PROXY: u32 = 0x1000_000f;
/// `MUX_S_OK`
pub const S_OK: u32 = 0x8000_0001;
/// `MUX_S_PERMISSION_DENIED`
pub const S_PERMISSION_DENIED: u32 = 0x8000_0002;
/// `MUX_S_FAILURE`
pub const S_FAILURE: u32 = 0x8000_0003;
/// `MUX_S_EXIT_MESSAGE`
pub const S_EXIT_MESSAGE: u32 = 0x8000_0004;
/// `MUX_S_ALIVE`
pub const S_ALIVE: u32 = 0x8000_0005;
/// `MUX_S_SESSION_OPENED`
pub const S_SESSION_OPENED: u32 = 0x8000_0006;
/// `MUX_S_TTY_ALLOC_FAIL`
pub const S_TTY_ALLOC_FAIL: u32 = 0x8000_0008;

/// The version of the protocol.
pub const VERSION: u32 = 4;

/// The largest body of a message (4.22 socket rule 5).
pub const MAX_MESSAGE: usize = 262_144;

/// The request `MUX_C_NEW_SESSION`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewSession {
    /// The request id.
    pub id: u32,
    /// A terminal on the host (`ssh -t`).
    pub want_tty: bool,
    /// The forward of X11.
    pub want_x11: bool,
    /// The forward of the agent.
    pub want_agent: bool,
    /// The command is a subsystem, for example `sftp`.
    pub subsystem: bool,
    /// The terminal type.
    pub term: Vec<u8>,
    /// The command, or the name of the subsystem. Empty for a shell.
    pub command: Vec<u8>,
    /// The environment strings `NAME=VALUE`.
    pub env: Vec<Vec<u8>>,
}

/// A message of a client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientMessage {
    /// `MUX_MSG_HELLO`
    Hello {
        /// The version of the client.
        version: u32,
    },
    /// `MUX_C_NEW_SESSION`
    NewSession(NewSession),
    /// `MUX_C_ALIVE_CHECK`
    AliveCheck {
        /// The request id.
        id: u32,
    },
    /// `MUX_C_TERMINATE`
    Terminate {
        /// The request id.
        id: u32,
    },
    /// `MUX_C_STOP_LISTENING`
    StopListening {
        /// The request id.
        id: u32,
    },
    /// Each other message: the forwards, the mode proxy, and the unknown types. The broker
    /// refuses it (4.22 socket rule 4).
    Other {
        /// The type.
        kind: u32,
        /// The request id, when the body has one.
        id: u32,
    },
}

/// A string with no byte 0: OpenSSH reads these fields as C strings.
fn cstring(r: &mut Reader<'_>) -> Result<Vec<u8>, WireError> {
    let s = r.string()?;
    if s.contains(&0) {
        return Err(WireError);
    }
    Ok(s.to_vec())
}

/// Read the body of a message of a client.
pub fn parse_client(body: &[u8]) -> Result<ClientMessage, WireError> {
    let mut r = Reader::new(body);
    let kind = r.u32()?;
    let message = match kind {
        MSG_HELLO => {
            let version = r.u32()?;
            // The extensions are pairs of strings. The broker knows none of them.
            while !r.is_empty() {
                r.string()?;
                r.string()?;
            }
            ClientMessage::Hello { version }
        }
        C_NEW_SESSION => {
            let id = r.u32()?;
            let _reserved = r.string()?;
            let want_tty = r.u32()? != 0;
            let want_x11 = r.u32()? != 0;
            let want_agent = r.u32()? != 0;
            let subsystem = r.u32()? != 0;
            let _escape = r.u32()?;
            let term = cstring(&mut r)?;
            let command = cstring(&mut r)?;
            let mut env = Vec::new();
            while !r.is_empty() {
                env.push(cstring(&mut r)?);
            }
            ClientMessage::NewSession(NewSession { id, want_tty, want_x11, want_agent, subsystem, term, command, env })
        }
        C_ALIVE_CHECK => ClientMessage::AliveCheck { id: r.u32()? },
        C_TERMINATE => ClientMessage::Terminate { id: r.u32()? },
        C_STOP_LISTENING => ClientMessage::StopListening { id: r.u32()? },
        _ => {
            // The other bodies are not read: the request id is the first field of each one.
            let id = r.u32().unwrap_or(0);
            return Ok(ClientMessage::Other { kind, id });
        }
    };
    r.finish()?;
    Ok(message)
}

fn body(kind: u32, fill: impl FnOnce(&mut Writer)) -> Vec<u8> {
    let mut w = Writer::new();
    w.u32(kind);
    fill(&mut w);
    w.into_bytes()
}

/// `MUX_MSG_HELLO` of the master, with no extension.
pub fn hello() -> Vec<u8> {
    body(MSG_HELLO, |w| {
        w.u32(VERSION);
    })
}

/// `MUX_S_OK`
pub fn ok(id: u32) -> Vec<u8> {
    body(S_OK, |w| {
        w.u32(id);
    })
}

/// `MUX_S_PERMISSION_DENIED` with a reason of the closed list of 4.22.
pub fn permission_denied(id: u32, reason: &str) -> Vec<u8> {
    body(S_PERMISSION_DENIED, |w| {
        w.u32(id).text(reason);
    })
}

/// `MUX_S_FAILURE` with a reason of the closed list of 4.22.
pub fn failure(id: u32, reason: &str) -> Vec<u8> {
    body(S_FAILURE, |w| {
        w.u32(id).text(reason);
    })
}

/// `MUX_S_ALIVE` with the pid of the master.
pub fn alive(id: u32, pid: u32) -> Vec<u8> {
    body(S_ALIVE, |w| {
        w.u32(id).u32(pid);
    })
}

/// `MUX_S_SESSION_OPENED`
pub fn session_opened(id: u32, session: u32) -> Vec<u8> {
    body(S_SESSION_OPENED, |w| {
        w.u32(id).u32(session);
    })
}

/// `MUX_S_EXIT_MESSAGE`
pub fn exit_message(session: u32, status: u32) -> Vec<u8> {
    body(S_EXIT_MESSAGE, |w| {
        w.u32(session).u32(status);
    })
}

/// `MUX_S_TTY_ALLOC_FAIL`
pub fn tty_alloc_fail(session: u32) -> Vec<u8> {
    body(S_TTY_ALLOC_FAIL, |w| {
        w.u32(session);
    })
}

/// A message on the socket: the length, then the body.
pub fn frame(body: &[u8]) -> Vec<u8> {
    let mut out = u32::try_from(body.len()).unwrap_or(u32::MAX).to_be_bytes().to_vec();
    out.extend_from_slice(body);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bytes that the client of OpenSSH sends for `ssh -tt host 'sudo id'` with `TERM=xterm`
    /// and one variable of `SendEnv`: the layout of `mux_client_request_session` in `mux.c`.
    fn new_session_bytes(tty: u32, x11: u32, agent: u32, subsystem: u32) -> Vec<u8> {
        let mut w = Writer::new();
        w.u32(C_NEW_SESSION).u32(7).text("").u32(tty).u32(x11).u32(agent).u32(subsystem).u32(0xffff_ffff);
        w.text("xterm").text("sudo id").text("LANG=C.UTF-8");
        w.into_bytes()
    }

    #[test]
    fn a_new_session_reads_each_field() {
        let m = parse_client(&new_session_bytes(1, 0, 0, 0)).unwrap();
        assert_eq!(
            m,
            ClientMessage::NewSession(NewSession {
                id: 7,
                want_tty: true,
                want_x11: false,
                want_agent: false,
                subsystem: false,
                term: b"xterm".to_vec(),
                command: b"sudo id".to_vec(),
                env: vec![b"LANG=C.UTF-8".to_vec()],
            })
        );
        let ClientMessage::NewSession(s) = parse_client(&new_session_bytes(0, 1, 1, 1)).unwrap() else { panic!() };
        assert!(s.want_x11 && s.want_agent && s.subsystem && !s.want_tty);
    }

    #[test]
    fn hello_check_stop_and_terminate() {
        // The hello of the client of OpenSSH: the type and the version 4, no extension.
        assert_eq!(parse_client(&[0, 0, 0, 1, 0, 0, 0, 4]).unwrap(), ClientMessage::Hello { version: 4 });
        let mut w = Writer::new();
        w.u32(MSG_HELLO).u32(4).text("ext@example").text("value");
        assert_eq!(parse_client(&w.0).unwrap(), ClientMessage::Hello { version: 4 });
        assert_eq!(parse_client(&[0x10, 0, 0, 4, 0, 0, 0, 2]).unwrap(), ClientMessage::AliveCheck { id: 2 });
        assert_eq!(parse_client(&[0x10, 0, 0, 5, 0, 0, 0, 3]).unwrap(), ClientMessage::Terminate { id: 3 });
        assert_eq!(parse_client(&[0x10, 0, 0, 9, 0, 0, 0, 4]).unwrap(), ClientMessage::StopListening { id: 4 });
        // A byte more is an error.
        assert!(parse_client(&[0x10, 0, 0, 4, 0, 0, 0, 2, 0]).is_err());
    }

    #[test]
    fn the_forwards_and_the_proxy_are_other_messages() {
        for kind in [C_OPEN_FWD, C_CLOSE_FWD, C_NEW_STDIO_FWD, C_PROXY, 0x1000_0003, 0x7fff_ffff] {
            let mut w = Writer::new();
            w.u32(kind).u32(11).text("127.0.0.1").u32(8080);
            assert_eq!(parse_client(&w.0).unwrap(), ClientMessage::Other { kind, id: 11 }, "{kind:x}");
        }
    }

    #[test]
    fn a_string_with_a_zero_byte_is_refused() {
        let mut w = Writer::new();
        w.u32(C_NEW_SESSION).u32(1).text("").u32(0).u32(0).u32(0).u32(0).u32(0).text("xterm").string(b"id\0x");
        assert!(parse_client(&w.0).is_err());
    }

    #[test]
    fn the_answers_of_the_master_have_the_layout_of_mux_c() {
        assert_eq!(frame(&hello()), vec![0, 0, 0, 8, 0, 0, 0, 1, 0, 0, 0, 4]);
        assert_eq!(ok(5), vec![0x80, 0, 0, 1, 0, 0, 0, 5]);
        assert_eq!(alive(5, 0x1234), vec![0x80, 0, 0, 5, 0, 0, 0, 5, 0, 0, 0x12, 0x34]);
        assert_eq!(session_opened(5, 9), vec![0x80, 0, 0, 6, 0, 0, 0, 5, 0, 0, 0, 9]);
        assert_eq!(exit_message(9, 2), vec![0x80, 0, 0, 4, 0, 0, 0, 9, 0, 0, 0, 2]);
        assert_eq!(tty_alloc_fail(9), vec![0x80, 0, 0, 8, 0, 0, 0, 9]);
        assert_eq!(
            permission_denied(5, "request"),
            [&[0x80, 0, 0, 2, 0, 0, 0, 5, 0, 0, 0, 7][..], b"request"].concat()
        );
        assert_eq!(failure(5, "limit"), [&[0x80, 0, 0, 3, 0, 0, 0, 5, 0, 0, 0, 5][..], b"limit"].concat());
    }
}
