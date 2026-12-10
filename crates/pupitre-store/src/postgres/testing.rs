// SPDX-License-Identifier: MIT OR Apache-2.0
//! Helpers for the tests of the profile `postgres`. This module exists behind the feature `conformance`. The
//! production code never uses it.
//!
//! The tests need a server that `tests/ci/store-pg.sh` starts. The variables `PUPITRE_TEST_PG_*` name it. A test
//! reads them here, because a test is not the program: the rule of 6.25 is for the program.

use std::time::Duration;

use tokio_postgres::NoTls;

use super::{PgPassword, PgTls, PostgresSettings};
use crate::mac::SecretKey;

/// The size of the pool of the stores that the tests open: the default of 6.19.
const MAX_CONNECTIONS: u32 = 8;

/// The server of the tests.
#[derive(Debug, Clone)]
pub struct PgTestEnv {
    /// The host of the server.
    pub host: String,
    /// The port of the server.
    pub port: u16,
    admin: (String, String),
    owner: (String, String),
    /// The CA that signed the certificate of the server.
    pub ca_pem: Vec<u8>,
    /// A CA that signed nothing.
    pub wrong_ca_pem: Vec<u8>,
    /// The name in the certificate of the server.
    pub server_name: String,
    /// The major version of the server.
    pub version: String,
}

fn var(name: &str) -> String {
    std::env::var(format!("PUPITRE_TEST_PG_{name}")).unwrap_or_else(|_| {
        panic!("the variable PUPITRE_TEST_PG_{name} is not set: run these tests with tests/ci/store-pg.sh")
    })
}

fn file(name: &str) -> Vec<u8> {
    let path = var(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("cannot read the file of PUPITRE_TEST_PG_{name}: {e}"))
}

impl PgTestEnv {
    /// Read the variables `PUPITRE_TEST_PG_*`. It panics with the name of a missing variable.
    pub fn require() -> PgTestEnv {
        PgTestEnv {
            host: var("HOST"),
            port: var("PORT").parse().expect("PUPITRE_TEST_PG_PORT is a port"),
            admin: (var("ADMIN_USER"), var("ADMIN_PASSWORD")),
            owner: (var("OWNER_USER"), var("OWNER_PASSWORD")),
            ca_pem: file("CA_FILE"),
            wrong_ca_pem: file("WRONG_CA_FILE"),
            server_name: var("SERVER_NAME"),
            version: var("VERSION"),
        }
    }

    /// A session as the administrator of the server, in one database.
    async fn session(&self, database: &str) -> tokio_postgres::Client {
        let mut config = tokio_postgres::Config::new();
        config
            .host(&self.host)
            .port(self.port)
            .dbname(database)
            .user(&self.admin.0)
            .password(&self.admin.1)
            .connect_timeout(Duration::from_secs(10));
        let (client, connection) = config.connect(NoTls).await.expect("a session on the test server");
        tokio::spawn(async move { drop(connection.await) });
        // The tables of the store are in the schema `pupitre` (2.19): the tests that play a person who writes the
        // tables outside Pupitre read them by their short names.
        client.batch_execute("SET search_path = pupitre, public").await.expect("the search path of the session");
        client
    }

    /// Make a new database that the owner account owns and that holds no table. Each test has its own database,
    /// so the advisory locks of two tests never meet.
    pub async fn new_database(&self) -> TestDb {
        let mut random = [0u8; 6];
        getrandom::fill(&mut random).expect("random bytes");
        let name = format!("pt_{}", pupitre_core::etag::to_hex(&random));
        let admin = self.session("postgres").await;
        admin
            .batch_execute(&format!("CREATE DATABASE {name} OWNER {}", self.owner.0))
            .await
            .expect("create the database");
        TestDb { env: self.clone(), name }
    }
}

/// One database of a test.
#[derive(Debug, Clone)]
pub struct TestDb {
    /// The server.
    pub env: PgTestEnv,
    /// The name of the database.
    pub name: String,
}

impl TestDb {
    /// The settings of the account that owns the database, with `verify-full` and the CA of the test. The
    /// store account is a normal account with no superuser right.
    pub fn settings(&self, secret: &[u8; 32]) -> PostgresSettings {
        PostgresSettings {
            host: self.env.host.clone(),
            port: self.env.port,
            database: self.name.clone(),
            user: self.env.owner.0.clone(),
            password: PgPassword::new(self.env.owner.1.clone()),
            tls: PgTls::VerifyFull { ca_pem: self.env.ca_pem.clone(), server_name: self.env.server_name.clone() },
            max_connections: MAX_CONNECTIONS,
            connect_timeout: Duration::from_secs(5),
            statement_timeout: Duration::from_secs(10),
            poll_interval: Duration::from_secs(5),
            input_ttl: Duration::from_secs(120),
            secret_key: SecretKey::from_bytes(*secret),
        }
    }

    /// A session in this database as the administrator. A test uses it to play a person who writes the tables
    /// outside Pupitre (2.22) and to move the stored times. The search path is `pupitre, public`.
    pub async fn admin_session(&self) -> tokio_postgres::Client {
        self.env.session(&self.name).await
    }
}
