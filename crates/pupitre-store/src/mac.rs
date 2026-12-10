// SPDX-License-Identifier: MIT OR Apache-2.0
//! The secret key of the store and the MAC of the run records (2.22, 2.27).
//!
//! The key `storage.secret_key` gives three derived keys with HKDF-SHA256 (RFC 5869): the run key, the
//! cursor key and the relay key. The run key signs the run records and the key check. The two profiles
//! use the same functions, so they give the same result for the same facts. The module reads no
//! environment variable and no file: the caller gives the key.

use pupitre_core::etag::{parse_hex32, to_hex};
use pupitre_core::run::RunRecord;
use ring::{hkdf, hmac};
use zeroize::{Zeroize, ZeroizeOnDrop};

/// The salt of the key derivation (2.27).
const HKDF_SALT: &[u8] = b"pupitre";
/// The `info` of the run key (2.27).
const RUN_INFO: &[u8] = b"pupitre run mac v1";
/// The `info` of the cursor key (2.27).
const CURSOR_INFO: &[u8] = b"pupitre cursor v1";
/// The `info` of the relay key (2.27).
const RELAY_INFO: &[u8] = b"pupitre relay mac v1";
/// The bytes that the key check signs (2.27).
const KEY_CHECK_INPUT: &[u8] = b"pupitre key check v1";

/// The 32 bytes of `storage.secret_key` (2.27). `Debug` never shows them.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretKey([u8; 32]);

impl std::fmt::Debug for SecretKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretKey(<hidden>)")
    }
}

impl Zeroize for SecretKey {
    fn zeroize(&mut self) {
        self.0.zeroize();
    }
}

impl Drop for SecretKey {
    /// Overwrite the key when it is freed (7.13 item 17).
    fn drop(&mut self) {
        self.zeroize();
    }
}

impl ZeroizeOnDrop for SecretKey {}

impl SecretKey {
    /// Make a key from 32 bytes.
    pub fn from_bytes(bytes: [u8; 32]) -> SecretKey {
        SecretKey(bytes)
    }

    /// Read the form of the configuration: exactly 64 lower-case hexadecimal characters (6.10).
    pub fn parse_hex(text: &str) -> Option<SecretKey> {
        parse_hex32(text).map(SecretKey)
    }
}

/// A key that HKDF derived from the secret key. `Debug` never shows it.
#[derive(Clone)]
pub struct DerivedKey([u8; 32]);

impl std::fmt::Debug for DerivedKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DerivedKey(<hidden>)")
    }
}

impl Zeroize for DerivedKey {
    fn zeroize(&mut self) {
        self.0.zeroize();
    }
}

impl Drop for DerivedKey {
    /// Overwrite the key when it is freed (7.13 item 17).
    fn drop(&mut self) {
        self.zeroize();
    }
}

impl ZeroizeOnDrop for DerivedKey {}

struct Len32;

impl hkdf::KeyType for Len32 {
    fn len(&self) -> usize {
        32
    }
}

impl DerivedKey {
    fn derive(secret: &SecretKey, info: &[u8]) -> DerivedKey {
        let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, HKDF_SALT).extract(&secret.0);
        let mut out = [0u8; 32];
        // HKDF-SHA256 gives up to 8160 bytes. Here the length is 32, so the two calls cannot fail.
        if let Ok(okm) = prk.expand(&[info], Len32) {
            let _ = okm.fill(&mut out);
        }
        let key = DerivedKey(out);
        // The array is `Copy`: the local copy is overwritten too.
        out.zeroize();
        key
    }

    /// The 32 bytes of the key.
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    fn hmac_key(&self) -> hmac::Key {
        hmac::Key::new(hmac::HMAC_SHA256, &self.0)
    }

    /// The HMAC-SHA256 of the input.
    pub fn sign(&self, input: &[u8]) -> [u8; 32] {
        let tag = hmac::sign(&self.hmac_key(), input);
        let mut out = [0u8; 32];
        out.copy_from_slice(tag.as_ref());
        out
    }

    /// True when `tag` is the HMAC-SHA256 of the input. The check takes a constant time.
    pub fn verify(&self, input: &[u8], tag: &[u8]) -> bool {
        hmac::verify(&self.hmac_key(), input, tag).is_ok()
    }
}

/// The three keys of 2.27.
#[derive(Debug, Clone)]
pub struct DerivedKeys {
    /// The run key: the MAC of the run records and the key check.
    pub run: DerivedKey,
    /// The cursor key: the tag of the cursors of the lists (5.6) and of the options route (3.16).
    pub cursor: DerivedKey,
    /// The relay key: the MAC of the seal key in the lease row (2.21) and of each sign request row (2.25).
    pub relay: DerivedKey,
}

impl DerivedKeys {
    /// Derive the three keys from the secret key.
    pub fn derive(secret: &SecretKey) -> DerivedKeys {
        DerivedKeys {
            run: DerivedKey::derive(secret, RUN_INFO),
            cursor: DerivedKey::derive(secret, CURSOR_INFO),
            relay: DerivedKey::derive(secret, RELAY_INFO),
        }
    }

    /// The key check: the HMAC-SHA256 with the run key over `pupitre key check v1`, as 64 lower-case
    /// hexadecimal characters (2.27).
    pub fn key_check(&self) -> String {
        to_hex(&self.run.sign(KEY_CHECK_INPUT))
    }

    /// True when `text` is the key check of these keys. The comparison takes a constant time.
    pub fn key_check_matches(&self, text: &str) -> bool {
        parse_hex32(text).is_some_and(|tag| self.run.verify(KEY_CHECK_INPUT, &tag))
    }

    /// Sign a new record: the member `mac` is the immutable MAC and the state MAC (2.22). A `mac` that the
    /// caller gives is replaced.
    pub fn sign_record(&self, record: &RunRecord) -> RunRecord {
        let immutable = to_hex(&self.run.sign(&record.immutable_mac_input()));
        let state = to_hex(&self.run.sign(&record.state_mac_input(&immutable)));
        let mut signed = record.clone();
        signed.mac = Some(format!("{immutable}{state}"));
        signed
    }

    /// True when the record has a `mac` of 128 characters, and both halves match (2.22). A record with no
    /// `mac`, a `mac` of another length or a `mac` that does not match is not authentic.
    pub fn is_authentic(&self, record: &RunRecord) -> bool {
        let Some((immutable, state)) = record.mac_parts() else {
            return false;
        };
        let (Some(immutable_tag), Some(state_tag)) = (parse_hex32(immutable), parse_hex32(state)) else {
            return false;
        };
        let immutable_ok = self.run.verify(&record.immutable_mac_input(), &immutable_tag);
        let state_ok = self.run.verify(&record.state_mac_input(immutable), &state_tag);
        // Both checks always run, so the time does not tell which half failed.
        immutable_ok & state_ok
    }

    /// The record that `update_run` stores (2.22). The immutable MAC never changes. The state MAC is computed
    /// again only when the stored record is authentic. Else the stored `mac` stays as it is, so a write of the
    /// store never signs a state that a person wrote outside the store.
    pub fn update_record(&self, stored: &RunRecord, new: &RunRecord) -> RunRecord {
        let mut out = new.clone();
        match stored.mac_parts() {
            Some((immutable, _)) if self.is_authentic(stored) => {
                let state = to_hex(&self.run.sign(&new.state_mac_input(immutable)));
                out.mac = Some(format!("{immutable}{state}"));
            }
            _ => out.mac = stored.mac.clone(),
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use pupitre_core::folder::model::{HostName, InventoryName, RelPath, VolumeId};
    use pupitre_core::ids::RunId;
    use pupitre_core::json::Json;
    use pupitre_core::run::{OptionSource, RunMode, RunOption, RunStatus, RunVarValue, Versions};
    use pupitre_core::time::UtcMillis;

    use super::*;

    fn keys(byte: u8) -> DerivedKeys {
        DerivedKeys::derive(&SecretKey::from_bytes([byte; 32]))
    }

    fn record() -> RunRecord {
        RunRecord {
            id: RunId::parse("0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1a42").unwrap(),
            mode: RunMode::Apply,
            volume: VolumeId::parse("ops").unwrap(),
            inventory: InventoryName::parse("production").unwrap(),
            playbook: RelPath::parse("playbooks/site.yml", 12).unwrap(),
            inventory_path: RelPath::parse("inventories/production/hosts.yml", 12).unwrap(),
            hosts: vec![HostName::parse("web-01").unwrap()],
            users: BTreeMap::new(),
            vars: vec![RunVarValue { name: "app_port".into(), value: Json::Int(8080) }],
            command: "ansible-playbook".into(),
            options: vec![RunOption {
                section: "defaults".into(),
                key: "forks".into(),
                value: "5".into(),
                source: OptionSource::Pupitre,
            }],
            key: None,
            channel_hash: None,
            vault: false,
            created_at: UtcMillis::parse("2026-12-01T10:00:00.000Z").unwrap(),
            versions: Versions {
                ansible: "2.19.4".into(),
                pupitre: "0.1.1".into(),
                callback: "b".repeat(64),
                sandbox: "landlock".into(),
            },
            status: RunStatus::Starting,
            reason: None,
            run_hash: None,
            exit_code: None,
            stats: None,
            kex: None,
            started_at: None,
            finished_at: None,
            node: None,
            output_truncated: None,
            events_truncated: None,
            mac: None,
        }
    }

    #[test]
    fn p2_27_the_three_derived_keys_differ_and_depend_on_the_secret() {
        let a = keys(1);
        assert_ne!(a.run.as_bytes(), a.cursor.as_bytes());
        assert_ne!(a.run.as_bytes(), a.relay.as_bytes());
        assert_ne!(a.cursor.as_bytes(), a.relay.as_bytes());
        assert_ne!(a.run.as_bytes(), keys(2).run.as_bytes());
        assert_eq!(a.run.as_bytes(), keys(1).run.as_bytes());
    }

    #[test]
    fn p2_27_hkdf_matches_the_rfc_5869_construction() {
        // Extract with the salt `pupitre`, then expand with `info` and one block: T(1) = HMAC(PRK, info || 0x01).
        let secret = [9u8; 32];
        let prk = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, HKDF_SALT), &secret);
        let mut block = RUN_INFO.to_vec();
        block.push(1);
        let expected = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, prk.as_ref()), &block);
        let derived = DerivedKeys::derive(&SecretKey::from_bytes(secret));
        assert_eq!(derived.run.as_bytes().as_slice(), expected.as_ref());
    }

    #[test]
    fn p2_27_the_key_check_has_64_hex_characters_and_follows_the_key() {
        let check = keys(1).key_check();
        assert_eq!(check.len(), 64);
        assert!(check.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
        assert!(keys(1).key_check_matches(&check));
        assert!(!keys(2).key_check_matches(&check));
        assert!(!keys(1).key_check_matches("short"));
    }

    /// 7.13 item 17: the two key types are overwritten when they are freed. The crate forbids unsafe code, so the test cannot
    /// read the freed memory: it checks the marker of the trait and the overwrite that the drop calls.
    #[test]
    fn p7_13_the_secret_key_and_the_derived_key_are_overwritten_when_freed() {
        fn overwritten_on_drop<T: ZeroizeOnDrop>() {}
        overwritten_on_drop::<SecretKey>();
        overwritten_on_drop::<DerivedKey>();
        let mut secret = SecretKey::from_bytes([7; 32]);
        secret.zeroize();
        assert_eq!(secret.0, [0; 32]);
        let mut derived = keys(1).run;
        assert_ne!(derived.as_bytes(), &[0; 32]);
        derived.zeroize();
        assert_eq!(derived.as_bytes(), &[0; 32]);
    }

    #[test]
    fn p2_27_the_secret_key_reads_64_lower_case_hex_characters_only() {
        assert!(SecretKey::parse_hex(&"ab".repeat(32)).is_some());
        assert!(SecretKey::parse_hex(&"AB".repeat(32)).is_none());
        assert!(SecretKey::parse_hex(&"ab".repeat(31)).is_none());
        assert_eq!(format!("{:?}", SecretKey::from_bytes([1; 32])), "SecretKey(<hidden>)");
        assert_eq!(format!("{:?}", keys(1).run), "DerivedKey(<hidden>)");
    }

    #[test]
    fn p2_22_a_signed_record_is_authentic_and_the_caller_mac_is_replaced() {
        let k = keys(1);
        let mut r = record();
        r.mac = Some("f".repeat(128));
        let signed = k.sign_record(&r);
        assert_eq!(signed.mac.as_deref().map(str::len), Some(128));
        assert!(k.is_authentic(&signed));
        assert!(!keys(2).is_authentic(&signed));
        assert!(!k.is_authentic(&record()), "a record with no mac is not authentic");
    }

    #[test]
    fn p2_22_a_changed_member_or_a_bad_mac_is_not_authentic() {
        let k = keys(1);
        let signed = k.sign_record(&record());
        let mut changed = signed.clone();
        changed.command.push('x');
        assert!(!k.is_authentic(&changed), "the immutable part changed");
        let mut changed = signed.clone();
        changed.status = RunStatus::Passed;
        assert!(!k.is_authentic(&changed), "the state part changed");
        let mut short = signed.clone();
        short.mac = signed.mac.as_deref().map(|m| m[..127].to_string());
        assert!(!k.is_authentic(&short));
        let mut upper = signed.clone();
        upper.mac = signed.mac.as_deref().map(str::to_uppercase);
        assert!(!k.is_authentic(&upper));
        // The state MAC of one record never fits another record: it holds the immutable MAC.
        let mut other = record();
        other.id = RunId::parse("0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1a43").unwrap();
        let other = k.sign_record(&other);
        let (imm, _) = signed.mac_parts().unwrap();
        let (_, other_state) = other.mac_parts().unwrap();
        let mut spliced = signed.clone();
        spliced.mac = Some(format!("{imm}{other_state}"));
        assert!(!k.is_authentic(&spliced));
    }

    #[test]
    fn p2_22_an_update_keeps_the_immutable_mac_and_signs_the_new_state() {
        let k = keys(1);
        let stored = k.sign_record(&record());
        let mut next = stored.clone();
        next.status = RunStatus::Running;
        next.started_at = Some(UtcMillis::parse("2026-12-01T10:00:01.000Z").unwrap());
        let updated = k.update_record(&stored, &next);
        assert!(k.is_authentic(&updated));
        assert_eq!(updated.mac_parts().unwrap().0, stored.mac_parts().unwrap().0);
        assert_ne!(updated.mac_parts().unwrap().1, stored.mac_parts().unwrap().1);
    }

    #[test]
    fn p2_22_an_update_never_signs_a_state_that_a_person_wrote() {
        let k = keys(1);
        let mut tampered = k.sign_record(&record());
        tampered.status = RunStatus::Passed; // a person wrote this state outside the store
        let mut next = tampered.clone();
        next.finished_at = Some(UtcMillis::parse("2026-12-01T10:00:09.000Z").unwrap());
        let updated = k.update_record(&tampered, &next);
        assert_eq!(updated.mac, tampered.mac, "the stored mac stays");
        assert!(!k.is_authentic(&updated));
        let unsigned = k.update_record(&record(), &record());
        assert_eq!(unsigned.mac, None);
    }
}
