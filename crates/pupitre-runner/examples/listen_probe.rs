// SPDX-License-Identifier: MIT OR Apache-2.0
//! A test tool of the sandbox: apply the sandbox of one phase to this process, then call `listen` on three sockets
//! that were never bound, and print the result of each call (4.20).
//!
//! Use: `listen_probe <rules.json> <phase>`. The tool prints three lines:
//!
//! - `pair <result>`: `listen` on one end of a socket pair. The kernel gives `EINVAL`. The seccomp filter gives
//!   `EPERM` first where the phase has no `listen`.
//! - `inet <result>`: a TCP socket, then `listen` with no `bind`. The kernel takes a free port.
//! - `unix <result>`: a Unix socket, then `listen` with no `bind`.
//!
//! A result is `ok` or `err errno=<n>`. The step of the socket can fail too, for example with `EAFNOSUPPORT`.
//! The tool is not part of the product. It exists in the tree for the tests only.
#![forbid(unsafe_code)]

use std::path::Path;
use std::process::ExitCode;

use nix::sys::socket::{AddressFamily, Backlog, SockFlag, SockType, listen, socket, socketpair};
use pupitre_runner::child::sandbox::{self, SandboxPhase};

fn describe(result: nix::Result<()>) -> String {
    match result {
        Ok(()) => "ok".to_string(),
        Err(e) => format!("err errno={}", e as i32),
    }
}

fn listen_on(family: AddressFamily) -> String {
    match socket(family, SockType::Stream, SockFlag::empty(), None) {
        Ok(fd) => describe(Backlog::new(1).and_then(|backlog| listen(&fd, backlog))),
        Err(e) => format!("err errno={} (socket)", e as i32),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(rules_path), Some(phase_name)) = (args.first(), args.get(1)) else {
        eprintln!("use: listen_probe <rules.json> <phase>");
        return ExitCode::from(2);
    };
    let Some(phase) = SandboxPhase::from_name(phase_name) else {
        eprintln!("unknown phase {phase_name}");
        return ExitCode::from(2);
    };
    let rules = match sandbox::read_rules(Path::new(rules_path)) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(125);
        }
    };
    let Some(phase_rules) = rules.phase(phase) else {
        eprintln!("no rules for the phase");
        return ExitCode::from(125);
    };
    if let Err(e) = sandbox::apply_steps(rules.mode, phase_rules, None) {
        eprintln!("sandbox_failed: {e}");
        return ExitCode::from(125);
    }
    let pair = match socketpair(AddressFamily::Unix, SockType::Stream, None, SockFlag::empty()) {
        Ok((a, _b)) => describe(Backlog::new(1).and_then(|backlog| listen(&a, backlog))),
        Err(e) => format!("err errno={} (socketpair)", e as i32),
    };
    println!("pair {pair}");
    println!("inet {}", listen_on(AddressFamily::Inet));
    println!("unix {}", listen_on(AddressFamily::Unix));
    ExitCode::SUCCESS
}
