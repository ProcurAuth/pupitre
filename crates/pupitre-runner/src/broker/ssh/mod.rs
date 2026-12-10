// SPDX-License-Identifier: MIT OR Apache-2.0
//! The client side of SSH in the broker (4.22, 8.9): code of the project.
//!
//! No crate at an exact version gives the three things that 8.9 needs: the exchange hash, the
//! signature of the host over it, and a signature from outside the process. The crate `russh`
//! 0.54.5 takes a signature from outside, but it checks the signature of the host in its own key
//! exchange and gives the broker the host key only. So this module is code of the project, with
//! the cryptography of `ring`.
//!
//! | File | Content |
//! | --- | --- |
//! | `cipher.rs` | The binary packets and the AEAD ciphers |
//! | `transport.rs` | The version lines and the two directions of a TCP connection |
//! | `kex.rs` | The key exchange with the strict mode of OpenSSH, and the keys |
//! | `conn.rs` | One connection: the authentication with the signer, and the session channels |
//! | `testserver.rs` | A host for the tests (test code only) |

pub mod cipher;
pub mod conn;
pub mod kex;
pub mod transport;

#[cfg(test)]
mod connect_tests;
#[cfg(test)]
pub(crate) mod testserver;
