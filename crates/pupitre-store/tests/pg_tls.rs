// SPDX-License-Identifier: MIT OR Apache-2.0
//! The link to PostgreSQL (2.19, 6.19): `verify-full` with the CA of the configuration, and `disable`. The root
//! store holds the CA file only.
#![cfg(feature = "conformance")]

use pupitre_store::postgres::testing::PgTestEnv;
use pupitre_store::postgres::{PgRunStore, PgTls};
use pupitre_store::types::StoreError;

const KEY: [u8; 32] = [0x42; 32];

/// 6.19: `verify-full` opens the store when the CA signed the certificate and the name matches.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p6_19_verify_full_opens_with_the_right_ca_and_name_and_sslmode_disable_opens_too() {
    let db = PgTestEnv::require().new_database().await;
    let settings = db.settings(&KEY);
    assert!(matches!(settings.tls, PgTls::VerifyFull { .. }));
    PgRunStore::open(&settings).await.expect("verify-full with the right CA");
    let mut plain = db.settings(&KEY);
    plain.tls = PgTls::Disable;
    PgRunStore::open(&plain).await.expect("sslmode disable");
}

/// 6.19: a CA that signed nothing, and a name that the certificate does not hold, stop the open with
/// `Unavailable`. The error never names the password.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p6_19_a_wrong_ca_or_a_wrong_server_name_stops_the_open() {
    let env = PgTestEnv::require();
    let db = env.new_database().await;
    let mut wrong_ca = db.settings(&KEY);
    wrong_ca.tls = PgTls::VerifyFull { ca_pem: env.wrong_ca_pem.clone(), server_name: env.server_name.clone() };
    let error = PgRunStore::open(&wrong_ca).await.expect_err("a CA that signed nothing");
    assert!(matches!(error, StoreError::Unavailable(_)), "{error:?}");
    let mut wrong_name = db.settings(&KEY);
    wrong_name.tls = PgTls::VerifyFull { ca_pem: env.ca_pem.clone(), server_name: "other.example.test".to_string() };
    let error = PgRunStore::open(&wrong_name).await.expect_err("a wrong name");
    assert!(matches!(error, StoreError::Unavailable(_)), "{error:?}");
    let mut empty = db.settings(&KEY);
    empty.tls = PgTls::VerifyFull { ca_pem: b"not a certificate".to_vec(), server_name: env.server_name.clone() };
    let error = PgRunStore::open(&empty).await.expect_err("a CA file with no certificate");
    assert!(error.to_string().contains("storage.postgres.tls.ca_file"), "{error}");
    let mut bad_password = db.settings(&KEY);
    bad_password.password = pupitre_store::postgres::PgPassword::new("not-the-password".to_string());
    let error = PgRunStore::open(&bad_password).await.expect_err("a wrong password");
    assert!(!error.to_string().contains("not-the-password"), "{error}");
}

/// 2.19: a call that waits longer than `connect_timeout` for a connection gives `Unavailable`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_19_a_server_that_does_not_answer_gives_unavailable_within_the_connect_timeout() {
    let db = PgTestEnv::require().new_database().await;
    let mut settings = db.settings(&KEY);
    // A port that nobody listens on, on the loopback.
    settings.port = 1;
    settings.host = "127.0.0.1".to_string();
    settings.connect_timeout = std::time::Duration::from_secs(2);
    let started = std::time::Instant::now();
    let error = PgRunStore::open(&settings).await.expect_err("no server");
    assert!(matches!(error, StoreError::Unavailable(_)), "{error:?}");
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
}
