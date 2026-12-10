// SPDX-License-Identifier: MIT OR Apache-2.0
//! The vault password of a run in the memory of the runner node (4.9, 7.13 item 17).

use zeroize::{Zeroize, ZeroizeOnDrop};

/// The vault password of one run. `Debug` never shows it. The bytes are overwritten when the value is freed.
#[derive(Clone, PartialEq, Eq)]
pub struct VaultPassword(Vec<u8>);

impl VaultPassword {
    /// The bytes of the password.
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl From<Vec<u8>> for VaultPassword {
    fn from(bytes: Vec<u8>) -> VaultPassword {
        VaultPassword(bytes)
    }
}

impl std::fmt::Debug for VaultPassword {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "VaultPassword(<{} bytes hidden>)", self.0.len())
    }
}

impl Zeroize for VaultPassword {
    fn zeroize(&mut self) {
        self.0.zeroize();
    }
}

impl Drop for VaultPassword {
    fn drop(&mut self) {
        self.zeroize();
    }
}

impl ZeroizeOnDrop for VaultPassword {}

#[cfg(test)]
mod tests {
    use super::*;

    /// 7.13 item 17: the password is overwritten when it is freed, and `Debug` hides it. The crate forbids unsafe code, so
    /// the test checks the marker of the trait and the overwrite that the drop calls.
    #[test]
    fn p7_13_the_vault_password_is_overwritten_when_freed_and_debug_hides_it() {
        fn overwritten_on_drop<T: ZeroizeOnDrop>() {}
        overwritten_on_drop::<VaultPassword>();
        let mut password = VaultPassword::from(b"correct horse".to_vec());
        assert_eq!(format!("{password:?}"), "VaultPassword(<13 bytes hidden>)");
        password.zeroize();
        assert_eq!(password.as_bytes(), b"");
    }
}
