// SPDX-License-Identifier: MIT OR Apache-2.0
//! The method of each host (4.22 "The method of each host"). The runner node keeps one method for
//! each host in the member `kex` of the record (4.35). It keeps the first method of a host. A later
//! classical method replaces a post-quantum method, so the record never shows a host as
//! post-quantum when one of its key exchanges was not.

use std::collections::BTreeMap;

use pupitre_core::run::KexMethod;

/// Apply the rule of 4.22 for one key exchange. The answer is true when the map changed.
pub fn merge(map: &mut BTreeMap<String, KexMethod>, host: &str, method: KexMethod) -> bool {
    match map.get(host) {
        None => {
            map.insert(host.to_string(), method);
            true
        }
        Some(current) if current.is_post_quantum() && !method.is_post_quantum() => {
            map.insert(host.to_string(), method);
            true
        }
        Some(_) => false,
    }
}

/// Apply the rule for each entry of `more`. The answer is true when the map changed.
pub fn merge_all(map: &mut BTreeMap<String, KexMethod>, more: &BTreeMap<String, KexMethod>) -> bool {
    let mut changed = false;
    for (host, method) in more {
        changed |= merge(map, host, *method);
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p4_22_the_first_method_stays_and_a_classical_method_replaces_a_post_quantum_one() {
        let mut map = BTreeMap::new();
        assert!(merge(&mut map, "a", KexMethod::Mlkem768X25519Sha256));
        // The same method again, and a method after a classical one, change nothing.
        assert!(!merge(&mut map, "a", KexMethod::Mlkem768X25519Sha256));
        assert!(merge(&mut map, "a", KexMethod::Curve25519Sha256));
        assert!(!merge(&mut map, "a", KexMethod::Mlkem768X25519Sha256));
        assert!(!merge(&mut map, "a", KexMethod::EcdhSha2Nistp256));
        assert_eq!(map["a"], KexMethod::Curve25519Sha256);
        // A host with a classical first method keeps it.
        assert!(merge(&mut map, "b", KexMethod::EcdhSha2Nistp384));
        assert!(!merge(&mut map, "b", KexMethod::Curve25519Sha256));
        assert_eq!(map["b"], KexMethod::EcdhSha2Nistp384);
    }

    #[test]
    fn p4_22_a_map_merges_into_another_with_the_same_rule() {
        let mut map = BTreeMap::from([("a".to_string(), KexMethod::Mlkem768X25519Sha256)]);
        let more = BTreeMap::from([
            ("a".to_string(), KexMethod::Curve25519Sha256),
            ("b".to_string(), KexMethod::Mlkem768X25519Sha256),
        ]);
        assert!(merge_all(&mut map, &more));
        assert_eq!(map["a"], KexMethod::Curve25519Sha256);
        assert_eq!(map["b"], KexMethod::Mlkem768X25519Sha256);
        assert!(!merge_all(&mut map, &more));
    }
}
