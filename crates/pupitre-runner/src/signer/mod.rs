// SPDX-License-Identifier: MIT OR Apache-2.0
//! The signer of a run (4.22, 4.23). The signer holds no private key: it holds the public key of
//! the run, checks each request of the broker, and asks the page for the signature through the
//! relay (4.24). It checks the signature of the page with the public key of the run before it gives
//! it to the broker.
//!
//! | File | Content |
//! | --- | --- |
//! | `wire.rs` | The data types of SSH, for the broker and the signer |
//! | `keys.rs` | The public keys and their signatures |
//! | `protocol.rs` | The input and the messages of the socket pairs |
//! | `engine.rs` | The checks of 4.23, the counter `n` and the bounds, with no input or output |
//! | `service.rs` | The process: the sandbox, the start frame and the loop on the two sockets |

pub mod engine;
pub mod keys;
pub mod protocol;
pub mod service;
pub mod wire;

pub use service::run_command;
