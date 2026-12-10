// SPDX-License-Identifier: MIT OR Apache-2.0
//! The suite `RunStore` of 2.31 on the profile `postgres`: each property of the specification on a store in
//! PostgreSQL. `tests/ci/store-pg.sh` starts the server and runs these tests on PostgreSQL 15 and 18.
#![cfg(feature = "conformance")]

use pupitre_store::conformance::run_store;
use pupitre_store::conformance::{Profile, RunHarness};

macro_rules! property {
    ($test:ident, $section:literal, $property:ident) => {
        #[doc = $section]
        #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
        #[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
        async fn $test() {
            let harness = RunHarness::open(Profile::Postgres).await;
            run_store::$property(&harness).await;
        }
    };
}

property!(
    p2_31_update_run_wrong_status_conflicts_and_forbidden_transition_is_refused,
    "2.31, 2.22, 4.36",
    update_run_wrong_status_conflicts_and_forbidden_transition_refused
);
property!(p4_5_host_hold_check_and_insert_are_one_step, "2.31, 4.5", host_hold_check_and_insert_are_one_step);
property!(p4_5_a_plain_check_holds_nothing, "2.31, 4.5", plain_check_holds_nothing);
property!(p4_6_max_parallel_refuses_with_runner_busy, "2.31, 4.6", max_parallel_refuses_with_runner_busy);
property!(
    p2_23_wrong_offset_or_number_conflicts_and_adds_nothing,
    "2.31, 2.23",
    wrong_offset_or_number_conflicts_and_adds_nothing
);
property!(p2_22_prune_runs_removes_oldest_final_never_live, "2.31, 2.22", prune_runs_removes_oldest_final_never_live);
property!(
    p2_22_request_stop_marks_a_live_run_once_and_conflicts_for_a_final_run,
    "2.31, 2.22, 4.29",
    request_stop_marks_a_live_run_once_and_conflicts_for_a_final_run
);
property!(p2_21_lease_cycle_and_generation_grows, "2.31, 2.21", lease_cycle_and_generation_grows);
property!(p2_21_fenced_write_with_old_generation_is_lost, "2.31, 2.21", fenced_write_with_old_generation_is_lost);
property!(
    p2_25_create_run_writes_run_and_inputs_in_one_step,
    "2.31, 2.25",
    create_run_writes_run_and_inputs_in_one_step
);
property!(p2_25_inputs_are_taken_once_and_expire, "2.31, 2.25", inputs_are_taken_once_and_expire);
property!(p2_25_sign_request_expires_and_reply_goes_once, "2.31, 2.25", sign_request_expires_and_reply_goes_once);
property!(p2_25_wrong_mac_row_is_never_given, "2.31, 2.21, 2.25", wrong_mac_row_is_never_given);
property!(p2_24_stored_key_is_created_never_replaced, "2.31, 2.24", stored_key_is_created_never_replaced);
property!(
    p2_28_wrong_secret_key_or_older_schema_stops_open,
    "2.31, 2.27, 2.28",
    wrong_secret_key_or_older_schema_stops_open
);
property!(
    p2_22_record_changed_outside_the_store_is_not_authentic,
    "2.31, 2.22",
    record_changed_outside_the_store_is_not_authentic
);
property!(p4_5_list_runs_filters_by_holds, "4.5", list_runs_filters_by_holds);
property!(p2_26_put_outline_replaces_a_stale_entry, "2.26", put_outline_replaces_a_stale_entry);

#[test]
fn p2_31_the_properties_of_the_suite_are_the_properties_that_this_file_runs() {
    let run = [
        "update_run_wrong_status_conflicts_and_forbidden_transition_refused",
        "host_hold_check_and_insert_are_one_step",
        "plain_check_holds_nothing",
        "max_parallel_refuses_with_runner_busy",
        "wrong_offset_or_number_conflicts_and_adds_nothing",
        "prune_runs_removes_oldest_final_never_live",
        "request_stop_marks_a_live_run_once_and_conflicts_for_a_final_run",
        "lease_cycle_and_generation_grows",
        "fenced_write_with_old_generation_is_lost",
        "create_run_writes_run_and_inputs_in_one_step",
        "inputs_are_taken_once_and_expire",
        "sign_request_expires_and_reply_goes_once",
        "wrong_mac_row_is_never_given",
        "stored_key_is_created_never_replaced",
        "wrong_secret_key_or_older_schema_stops_open",
        "record_changed_outside_the_store_is_not_authentic",
    ];
    assert_eq!(run_store::PROPERTIES, run.as_slice(), "a property of 2.31 has no test on PostgreSQL");
}
