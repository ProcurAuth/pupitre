// SPDX-License-Identifier: MIT OR Apache-2.0
//! The suite `FileStore` of 2.31 on the profile `postgres`: each property of the specification on a store in
//! PostgreSQL. `tests/ci/store-pg.sh` starts the server and runs these tests on PostgreSQL 15 and 18.
#![cfg(feature = "conformance")]

use pupitre_store::conformance::file_store;
use pupitre_store::conformance::{FileHarness, Profile};

macro_rules! property {
    ($test:ident, $section:literal, $property:ident) => {
        #[doc = $section]
        #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
        #[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
        async fn $test() {
            let harness = FileHarness::open(Profile::Postgres).await;
            file_store::$property(&harness).await;
        }
    };
}

property!(p2_31_create_then_read_gives_version_1, "2.31, 2.12, 2.15", create_then_read_gives_version_1);
property!(p2_31_write_with_current_etag_makes_next_version, "2.31, 2.12", write_with_current_etag_makes_next_version);
property!(
    p2_31_write_with_stale_etag_conflicts_and_changes_nothing,
    "2.31, 2.12",
    write_with_stale_etag_conflicts_and_changes_nothing
);
property!(p2_31_two_writes_with_one_etag_one_succeeds, "2.31, 2.12, 2.19", two_writes_with_one_etag_one_succeeds);
property!(p2_31_create_on_existing_path_is_already_exists, "2.31, 2.14", create_on_existing_path_is_already_exists);
property!(
    p2_31_value_edit_unchanged_conflict_and_no_change_outside_span,
    "2.31, 2.13",
    value_edit_unchanged_conflict_and_no_change_outside_span
);
property!(p2_31_outside_change_makes_external_version, "2.31, 2.15, 2.19", outside_change_makes_external_version);
property!(p2_31_the_poll_reports_changed_new_removed, "2.31, 2.17, 2.19", rescan_and_poll_report_changed_new_removed);
property!(p2_31_each_rule_of_2_7_refuses_a_file, "2.31, 2.7", each_rule_of_2_7_refuses_a_file);
property!(p2_31_history_keep_removes_oldest_keeps_numbers, "2.31, 2.15", history_keep_removes_oldest_keeps_numbers);
property!(
    p2_31_a_head_version_that_is_not_the_file_is_external,
    "2.31, 2.15",
    crash_between_version_and_file_is_external
);
property!(p2_31_import_and_export_give_the_same_etags, "2.31, 2.29", import_and_export_give_the_same_etags);
property!(p2_31_an_excluded_folder_is_never_read_or_written, "2.31, 2.2", excluded_folder_is_never_read_or_written);
property!(
    p2_13_a_yaml_key_path_on_an_ini_hosts_file_is_unsupported,
    "2.13, 2.2",
    a_yaml_key_path_on_an_ini_hosts_file_is_unsupported
);

property!(
    p2_31_seed_file_creates_a_new_path_and_writes_nothing_for_a_held_one,
    "2.31, 2.29",
    seed_file_creates_a_new_path_and_writes_nothing_for_a_held_one
);
property!(
    p2_31_seed_file_gives_deleted_for_a_delete_head_and_writes_no_version,
    "2.31, 2.29",
    seed_file_gives_deleted_for_a_delete_head_and_writes_no_version
);
property!(
    p2_31_two_seed_file_calls_for_one_path_give_one_created,
    "2.31, 2.29, 2.19",
    two_seed_file_calls_for_one_path_give_one_created
);

/// 2.31, 2.32: with `read_only = true`, each method that writes gives `ReadOnly` and the files do not change.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_32_a_read_only_postgres_store_refuses_each_write_and_reads_as_usual() {
    let harness = FileHarness::open_read_only(Profile::Postgres, file_store::READ_ONLY_FILES).await;
    file_store::a_read_only_store_refuses_each_write_and_reads_as_usual(&harness).await;
}

/// 2.31: the whole suite in one call, each property on a store of its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_31_the_whole_suite_runs_on_postgresql() {
    let harness = FileHarness::open(Profile::Postgres).await;
    file_store::run_all(&harness).await;
}
