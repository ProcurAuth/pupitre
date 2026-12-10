// SPDX-License-Identifier: MIT OR Apache-2.0
//! The store of Pupitre (2.11 to 2.31): the two contracts `FileStore` and `RunStore`, the enums
//! that dispatch to the implementation of the profile, the rows and the error. This crate also
//! keeps the file layer of the profile `volume` (`O_NOFOLLOW`, atomic writes, `flock`).
#![forbid(unsafe_code)]

#[allow(dead_code)]
pub(crate) mod faults;
pub(crate) mod fsio;
pub mod mac;
pub mod postgres;
pub mod sqlite;
pub mod store;
pub mod types;
pub mod volume;

/// The contract suites of 2.31.
#[cfg(feature = "conformance")]
pub mod conformance;

pub use postgres::PgRunStore;
pub use postgres::files::PgFileStore;
pub use sqlite::SqliteRunStore;
pub use store::{AnyFileStore, AnyRunStore, FileStore, RunStore};
pub use types::StoreError;
pub use volume::{VolumeFileStore, VolumeSettings};
