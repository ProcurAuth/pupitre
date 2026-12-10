// SPDX-License-Identifier: MIT OR Apache-2.0
//! The three descriptors of a session (4.22 socket rule 2): the standard input, output and error
//! of the client, which it sends with `MUX_C_NEW_SESSION`.
//!
//! The broker sets `O_NONBLOCK` on a descriptor and waits for it with the loop of `tokio`, as the
//! master of OpenSSH sets each descriptor of a session to non-blocking. A descriptor that the loop
//! cannot wait for, for example a regular file or `/dev/null`, is read and written in a blocking
//! thread.

use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::sync::Arc;

use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
use tokio::io::unix::AsyncFd;

/// The size of one read.
const CHUNK: usize = 32 * 1024;

/// One descriptor of a session.
pub enum SessionFd {
    /// A descriptor that the loop waits for: a pipe, a terminal or a socket.
    Polled(AsyncFd<OwnedFd>),
    /// Another descriptor, with blocking calls in a thread.
    Blocking(Arc<OwnedFd>),
}

impl SessionFd {
    /// Take a descriptor of a client.
    pub fn new(fd: OwnedFd) -> SessionFd {
        let flags = fcntl_getfl(&fd).unwrap_or(OFlags::empty());
        if fcntl_setfl(&fd, flags | OFlags::NONBLOCK).is_err() {
            return SessionFd::Blocking(Arc::new(fd));
        }
        // `try_new` is deprecated because a generic inner value can change its descriptor. An
        // `OwnedFd` keeps one open descriptor while the `AsyncFd` owns it, so the call is sound.
        #[allow(deprecated)]
        let registered = AsyncFd::try_new(fd);
        match registered {
            Ok(polled) => SessionFd::Polled(polled),
            Err(e) => {
                // The loop cannot wait for this kind of file: blocking calls in a thread.
                let (fd, _) = e.into_parts();
                let _ = fcntl_setfl(&fd, flags);
                SessionFd::Blocking(Arc::new(fd))
            }
        }
    }

    /// Read up to one chunk. An empty answer is the end of the input.
    pub async fn read(&self) -> io::Result<Vec<u8>> {
        match self {
            SessionFd::Polled(afd) => loop {
                let mut guard = afd.readable().await?;
                let mut buf = vec![0u8; CHUNK];
                match guard.try_io(|inner| rustix::io::read(inner.get_ref(), &mut buf).map_err(io::Error::from)) {
                    Ok(Ok(n)) => {
                        buf.truncate(n);
                        return Ok(buf);
                    }
                    Ok(Err(e)) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Ok(Err(e)) => return Err(e),
                    Err(_would_block) => continue,
                }
            },
            SessionFd::Blocking(fd) => {
                let fd = fd.clone();
                tokio::task::spawn_blocking(move || {
                    let mut buf = vec![0u8; CHUNK];
                    let n = rustix::io::read(fd.as_fd(), &mut buf).map_err(io::Error::from)?;
                    buf.truncate(n);
                    Ok(buf)
                })
                .await
                .map_err(io::Error::other)?
            }
        }
    }

    /// Write all the bytes.
    pub async fn write_all(&self, mut bytes: &[u8]) -> io::Result<()> {
        match self {
            SessionFd::Polled(afd) => {
                while !bytes.is_empty() {
                    let mut guard = afd.writable().await?;
                    match guard.try_io(|inner| rustix::io::write(inner.get_ref(), bytes).map_err(io::Error::from)) {
                        Ok(Ok(0)) => return Err(io::Error::from(io::ErrorKind::WriteZero)),
                        Ok(Ok(n)) => bytes = &bytes[n..],
                        Ok(Err(e)) if e.kind() == io::ErrorKind::Interrupted => {}
                        Ok(Err(e)) => return Err(e),
                        Err(_would_block) => {}
                    }
                }
                Ok(())
            }
            SessionFd::Blocking(fd) => {
                let fd = fd.clone();
                let data = bytes.to_vec();
                tokio::task::spawn_blocking(move || {
                    let mut rest = data.as_slice();
                    while !rest.is_empty() {
                        match rustix::io::write(fd.as_fd(), rest) {
                            Ok(0) => return Err(io::Error::from(io::ErrorKind::WriteZero)),
                            Ok(n) => rest = &rest[n..],
                            Err(rustix::io::Errno::INTR) => {}
                            Err(e) => return Err(io::Error::from(e)),
                        }
                    }
                    Ok(())
                })
                .await
                .map_err(io::Error::other)?
            }
        }
    }
}
