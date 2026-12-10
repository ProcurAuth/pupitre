// SPDX-License-Identifier: MIT OR Apache-2.0
//! The catalog of the Ansible options (10.17): each supported version gives its catalog.

use pupitre_core::options::{self, Catalog, forced_pairs, permitted_rows};

const LINES: [&str; 3] = ["2.19", "2.20", "2.21"];

fn catalog_of(line: &str) -> &'static Catalog {
    options::catalog(line).unwrap_or_else(|| panic!("no catalog for {line}"))
}

#[test]
fn p10_17_each_supported_version_gives_its_catalog() {
    for line in LINES {
        let catalog = catalog_of(line);
        assert!(catalog.ansible.starts_with(&format!("{line}.")), "{line}: {}", catalog.ansible);
        assert!(catalog.options.len() > 150, "{line}: {} options", catalog.options.len());
    }
    // The three lines have three data files, so the catalogs are three values.
    assert_ne!(catalog_of("2.19"), catalog_of("2.20"));
    assert_ne!(catalog_of("2.20"), catalog_of("2.21"));
}

#[test]
fn p10_17_a_patch_version_gives_the_catalog_of_its_line() {
    for (version, line) in
        [("2.19.4", "2.19"), ("2.19.0", "2.19"), ("2.20.11", "2.20"), ("2.21.6", "2.21"), ("2.21.0rc1", "2.21")]
    {
        assert!(std::ptr::eq(catalog_of(version), catalog_of(line)), "{version}");
    }
}

#[test]
fn p10_17_a_version_that_the_catalog_does_not_cover_gives_none() {
    for version in
        ["", "2", "2.18.1", "2.22.0", "2.9.27", "3.19.1", "2.19.x", "x", "2.19rc1", "2.-19.1", "ansible 2.19"]
    {
        assert!(options::catalog(version).is_none(), "{version:?}");
    }
}

#[test]
fn p10_17_the_options_are_in_the_byte_order_with_no_repeat() {
    for line in LINES {
        let options = &catalog_of(line).options;
        for pair in options.windows(2) {
            let (a, b) = (
                (pair[0].section.as_bytes(), pair[0].key.as_bytes()),
                (pair[1].section.as_bytes(), pair[1].key.as_bytes()),
            );
            assert!(a < b, "{line}: {}.{} before {}.{}", pair[0].section, pair[0].key, pair[1].section, pair[1].key);
        }
    }
}

#[test]
fn p10_17_each_option_has_a_section_a_key_a_type_and_a_meaning() {
    for line in LINES {
        for def in &catalog_of(line).options {
            let place = format!("{line}: {}.{}", def.section, def.key);
            assert!(!def.section.is_empty() && !def.key.is_empty(), "{place}");
            assert!(!def.type_name.is_empty(), "{place}: no type");
            assert!(!def.meaning.is_empty(), "{place}: no meaning");
            assert!(!def.meaning.contains('\n'), "{place}: the meaning has more than one line");
            assert!(!def.section.contains(char::is_whitespace) && !def.key.contains(char::is_whitespace), "{place}");
            if let Some(choices) = &def.choices {
                assert!(!choices.is_empty(), "{place}: an empty list of choices");
            }
        }
    }
}

#[test]
fn p10_17_a_known_option_has_the_data_of_ansible_core() {
    for line in LINES {
        let catalog = catalog_of(line);
        let find = |section: &str, key: &str| {
            catalog
                .options
                .iter()
                .find(|d| d.section == section && d.key == key)
                .unwrap_or_else(|| panic!("{line}: no {section}.{key}"))
        };
        let forks = find("defaults", "forks");
        assert_eq!(
            (forks.type_name.as_str(), forks.default.as_str(), forks.choices.is_none()),
            ("integer", "5", true),
            "{line}"
        );
        let hash = find("defaults", "hash_behaviour");
        assert_eq!(hash.choices.as_deref(), Some(&["merge".to_string(), "replace".to_string()][..]), "{line}");
        assert_eq!(find("defaults", "host_key_checking").default, "True", "{line}");
        assert_eq!(find("defaults", "retry_files_enabled").default, "False", "{line}");
        assert_eq!(find("ssh_connection", "ssh_executable").default, "ssh", "{line}");
    }
}

#[test]
fn p4_12_each_forced_option_is_in_the_catalog_of_each_version() {
    let pairs: Vec<_> = forced_pairs().collect();
    assert_eq!(pairs.len(), 54, "the table of 4.12 has 54 names, with no `forks`");
    for line in LINES {
        let catalog = catalog_of(line);
        for (section, key) in &pairs {
            assert!(
                catalog.options.iter().any(|d| d.section == *section && d.key == *key),
                "{line}: {section}.{key} is not in the catalog"
            );
        }
        // `forks` is not forced, but the page needs its row (10.17).
        assert!(catalog.options.iter().any(|d| d.section == "defaults" && d.key == "forks"), "{line}: forks");
    }
}

#[test]
fn p4_12_each_permitted_option_is_in_the_catalog_of_each_version() {
    for line in LINES {
        let catalog = catalog_of(line);
        for row in permitted_rows() {
            assert!(
                catalog.options.iter().any(|d| d.section == row.section && d.key == row.key),
                "{line}: [{}] {} is not in the catalog",
                row.section,
                row.key
            );
        }
        // Each option of the section `[colors]` is permitted: the table names each one (4.12).
        for def in catalog.options.iter().filter(|d| d.section == "colors") {
            assert!(options::is_permitted("colors", &def.key), "{line}: [colors] {}", def.key);
        }
    }
}
