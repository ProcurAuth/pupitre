// SPDX-License-Identifier: MIT OR Apache-2.0
//! The core of Pupitre: the formats and the rules that the store, the runner and the server
//! share. The crate has no I/O.
//!
//! | Module | Paragraphs |
//! | --- | --- |
//! | [`action`] | 3.7, 3.9, 3.11 |
//! | [`analysis`] | part 9 |
//! | [`cmdline`] | 4.14, 4.16 |
//! | [`edit`] | 2.13, 2.14 |
//! | [`etag`] | 2.8 |
//! | [`folder`] | 2.1 to 2.7, 2.30 |
//! | [`ids`] | 2.1 |
//! | [`json`] | 2.9, 2.10 |
//! | [`log_event`] | 6.30 |
//! | [`manifest`] | 4.17 |
//! | [`options`] | 4.12, 10.17 |
//! | [`plan`] | part 10 |
//! | [`problem`] | 9.12 |
//! | [`run`] | 2.9, 2.22, 4.3, 4.28, 4.35, 4.36 |
//! | [`text`] | 2.1, 2.4 |
//! | [`time`] | 5.3 |
//! | [`yaml`] | 2.4, 2.5 |
#![forbid(unsafe_code)]

pub mod action;
pub mod analysis;
pub mod cmdline;
pub mod edit;
pub mod error;
pub mod etag;
pub mod folder;
pub mod ids;
pub mod json;
pub mod log_event;
pub mod manifest;
pub mod options;
pub mod plan;
pub mod problem;
pub mod run;
pub mod text;
pub mod time;
pub mod yaml;

pub use error::FieldError;
pub use etag::Etag;
pub use json::Json;
