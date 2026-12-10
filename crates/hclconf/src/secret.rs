// SPDX-License-Identifier: MIT OR Apache-2.0
//! A secret text that never shows in `Debug` or `Display`.

use std::fmt;

use zeroize::{Zeroize, ZeroizeOnDrop};

/// The text that stands for a hidden value in messages and logs.
pub const HIDDEN: &str = "(value hidden)";

/// A secret value. `Debug` and `Display` print `(value hidden)`. The value is overwritten when the secret is freed (7.13 item 17).
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Zeroize for Secret {
    fn zeroize(&mut self) {
        self.0.zeroize();
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.zeroize();
    }
}

impl ZeroizeOnDrop for Secret {}

impl Secret {
    /// Wrap a secret text.
    pub fn new(value: String) -> Self {
        Self(value)
    }

    /// Give the secret text. Use it only to build a credential.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(HIDDEN)
    }
}

impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(HIDDEN)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 7.13 item 17: the secret is overwritten when it is freed. The workspace forbids unsafe code, so the test cannot read
    /// the freed buffer: it checks the marker of the trait and the overwrite that the drop calls.
    #[test]
    fn the_secret_is_overwritten_when_it_is_freed() {
        fn overwritten_on_drop<T: ZeroizeOnDrop>() {}
        overwritten_on_drop::<Secret>();
        let mut s = Secret::new("hunter2".to_string());
        s.zeroize();
        assert_eq!(s.expose(), "");
    }

    #[test]
    fn debug_and_display_hide_the_value() {
        let s = Secret::new("hunter2".to_string());
        assert_eq!(format!("{s:?}"), "(value hidden)");
        assert_eq!(format!("{s}"), "(value hidden)");
        assert_eq!(s.expose(), "hunter2");
    }
}
