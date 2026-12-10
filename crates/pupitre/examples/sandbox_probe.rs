// SPDX-License-Identifier: MIT OR Apache-2.0
//! A test tool of the sandbox: apply the sandbox of one phase to this process, then run probes and print
//! the result of each one. It lets the real tests of `tests/sandbox_real.rs` check the phases that
//! `sandbox-exec` does not start: `configs`, `fetch`, `ssh` and `signer` (4.20, 4.22, 9.37, 9.42).
//!
//! Use: `sandbox_probe <rules.json> <phase> <probe>...`. A probe is one of these:
//!
//! - `read:<path>`: open the file and read it.
//! - `list:<path>`: list the folder.
//! - `write:<path>`: make or open the file and write one byte.
//! - `connect:<ip>:<port>`: a TCP connect.
//! - `tcp-socket`: make a TCP socket with `bind` on port 0.
//! - `unix-bind:<path>`: bind a Unix socket with a path.
//! - `unix-pair`: make a socket pair.
//!
//! Each probe prints one line `<probe> ok` or `<probe> err <errno>`. The tool is not part of the
//! product. It exists in the tree for the tests only.
#![forbid(unsafe_code)]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::process::ExitCode;

use pupitre_runner::child::sandbox::{self, SandboxPhase};

fn describe(error: &std::io::Error) -> String {
    match error.raw_os_error() {
        Some(libc_errno) => format!("err errno={libc_errno} {}", error.kind()),
        None => format!("err {}", error.kind()),
    }
}

fn probe(spec: &str) -> String {
    let (kind, value) = spec.split_once(':').unwrap_or((spec, ""));
    let result: std::io::Result<()> = match kind {
        "read" => std::fs::File::open(value).and_then(|mut f| f.read(&mut [0u8; 1]).map(|_| ())),
        "list" => std::fs::read_dir(value).map(|_| ()),
        "write" => {
            std::fs::OpenOptions::new().create(true).append(true).open(value).and_then(|mut f| f.write_all(b"x"))
        }
        "connect" => match value.parse::<SocketAddr>() {
            Ok(addr) => TcpStream::connect(addr).map(|_| ()),
            Err(e) => return format!("{spec} bad-probe {e}"),
        },
        "tcp-socket" => TcpListener::bind("127.0.0.1:0").map(|_| ()),
        "unix-bind" => UnixListener::bind(Path::new(value)).map(|_| ()),
        "unix-pair" => UnixStream::pair().map(|_| ()),
        _ => return format!("{spec} bad-probe unknown"),
    };
    match result {
        Ok(()) => format!("{spec} ok"),
        Err(e) => format!("{spec} {}", describe(&e)),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(rules_path), Some(phase_name)) = (args.first(), args.get(1)) else {
        eprintln!("use: sandbox_probe <rules.json> <phase> <probe>...");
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
    for spec in &args[2..] {
        println!("{}", probe(spec));
    }
    ExitCode::SUCCESS
}
