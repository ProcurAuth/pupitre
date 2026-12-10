// SPDX-License-Identifier: MIT OR Apache-2.0
//! The contract suites of 2.31 as a public module of the crate, behind the feature `conformance`.
//! The same suites run on the profile `volume` and on the profile `postgres`.

pub mod file_store;
pub mod harness;
pub mod run_store;
pub mod run_store_keys;
pub mod run_store_relay;

pub use harness::{FileHarness, Profile, RunHarness};

#[cfg(test)]
mod tests {
    #[test]
    fn p2_31_the_suites_have_the_properties_of_the_specification() {
        assert_eq!(super::file_store::PROPERTIES.len(), 12);
        assert_eq!(super::run_store::PROPERTIES.len(), 16);
    }
}
