// SPDX-License-Identifier: MIT OR Apache-2.0
//! The open of the store on PostgreSQL (2.27, 2.28): the base schema, the schema number and the key check. Each
//! test has its own database.
#![cfg(feature = "conformance")]

use pupitre_store::mac::{DerivedKeys, SecretKey};
use pupitre_store::postgres::testing::PgTestEnv;
use pupitre_store::postgres::{PgPassword, PgRunStore, STORE_SCHEMA};
use pupitre_store::types::StoreError;

const KEY: [u8; 32] = [0x42; 32];

/// The tables of 2.19 and 2.20.
const TABLES: [&str; 15] = [
    "pupitre_meta",
    "volumes",
    "files",
    "file_versions",
    "runs",
    "run_hosts",
    "run_manifests",
    "run_output",
    "run_events",
    "outlines",
    "run_plans",
    "stored_keys",
    "leases",
    "run_inputs",
    "sign_requests",
];

/// 2.28: an empty store gets the base schema number 3, all tables of 2.19 and 2.20, the guard of 4.36, and the
/// key check of 2.27.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_28_an_empty_store_gets_the_base_schema_and_the_key_check() {
    let db = PgTestEnv::require().new_database().await;
    PgRunStore::open(&db.settings(&KEY)).await.expect("an empty store opens");
    let admin = db.admin_session().await;
    for table in TABLES {
        let found: bool = admin
            .query_one("SELECT to_regclass($1) IS NOT NULL", &[&format!("pupitre.{table}")])
            .await
            .expect("the check")
            .get(0);
        assert!(found, "the table {table} is missing");
    }
    let meta = admin.query_one("SELECT store_schema, key_check FROM pupitre_meta", &[]).await.expect("the meta row");
    assert_eq!(meta.get::<_, i32>(0), 3);
    assert_eq!(STORE_SCHEMA, 3);
    let keys = DerivedKeys::derive(&SecretKey::from_bytes(KEY));
    assert_eq!(meta.get::<_, String>(1), keys.key_check());
    let sequence: bool =
        admin.query_one("SELECT to_regclass('pupitre.pupitre_change_seq') IS NOT NULL", &[]).await.unwrap().get(0);
    assert!(sequence, "the sequence of 2.19");
    let trigger: i64 = admin
        .query_one("SELECT count(*) FROM pg_trigger WHERE tgname = 'runs_status_guard' AND NOT tgisinternal", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(trigger, 1, "the guard of the column status (4.36)");
    // The second open of the same store changes nothing.
    PgRunStore::open(&db.settings(&KEY)).await.expect("the store opens a second time");
    let count: i64 = admin.query_one("SELECT count(*) FROM pupitre_meta", &[]).await.unwrap().get(0);
    assert_eq!(count, 1);
}

/// 2.28: two instances that start together on an empty store make the schema one time, and both open.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_28_two_instances_that_start_together_make_the_schema_one_time() {
    for _ in 0..5 {
        let db = PgTestEnv::require().new_database().await;
        let settings = db.settings(&KEY);
        let (a, b, c) =
            tokio::join!(PgRunStore::open(&settings), PgRunStore::open(&settings), PgRunStore::open(&settings));
        a.expect("the first instance opens");
        b.expect("the second instance opens");
        c.expect("the third instance opens");
        let count: i64 =
            db.admin_session().await.query_one("SELECT count(*) FROM pupitre_meta", &[]).await.unwrap().get(0);
        assert_eq!(count, 1);
    }
}

/// 2.27: a wrong key stops the open with the message of the spec. The tables stay as they are.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_27_a_wrong_secret_key_stops_the_open() {
    let db = PgTestEnv::require().new_database().await;
    PgRunStore::open(&db.settings(&KEY)).await.expect("the store opens");
    let error = PgRunStore::open(&db.settings(&[0x43; 32])).await.expect_err("a wrong key");
    assert_eq!(error, StoreError::KeyMismatch);
    assert_eq!(error.to_string(), "storage.secret_key does not match the key of the store");
    PgRunStore::open(&db.settings(&KEY)).await.expect("the right key still opens");
}

/// 2.28: a store of an earlier schema and a store of a later schema stop the open. The schema is checked before
/// the key, so the error of an earlier schema is the same with any key.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_28_an_earlier_or_a_later_schema_stops_the_open() {
    let db = PgTestEnv::require().new_database().await;
    PgRunStore::open(&db.settings(&KEY)).await.expect("the store opens");
    let admin = db.admin_session().await;
    admin.batch_execute("UPDATE pupitre_meta SET store_schema = 2").await.unwrap();
    for key in [KEY, [0x43; 32]] {
        assert_eq!(
            PgRunStore::open(&db.settings(&key)).await.expect_err("an earlier schema"),
            StoreError::SchemaOlder { found: 2, expected: 3 }
        );
    }
    let text = StoreError::SchemaOlder { found: 2, expected: 3 }.to_string();
    assert!(text.contains("make a new store"), "{text}");
    admin.batch_execute("UPDATE pupitre_meta SET store_schema = 4").await.unwrap();
    let newer = PgRunStore::open(&db.settings(&KEY)).await.expect_err("a later schema");
    assert_eq!(newer, StoreError::SchemaNewer { found: 4, expected: 3 });
    assert!(newer.to_string().starts_with("the store is newer than this binary"), "{newer}");
    admin.batch_execute("UPDATE pupitre_meta SET store_schema = 3").await.unwrap();
    PgRunStore::open(&db.settings(&KEY)).await.expect("the store opens again");
}

/// 2.28: a schema `pupitre` with no table `pupitre_meta` is not an empty store. The open stops and changes
/// nothing. A database with no schema `pupitre` and no table is an empty store.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_28_a_schema_pupitre_with_no_meta_table_stops_the_open() {
    let db = PgTestEnv::require().new_database().await;
    let admin = db.admin_session().await;
    PgRunStore::open(&db.settings(&KEY)).await.expect("an empty store opens");
    admin.batch_execute("DROP TABLE pupitre.pupitre_meta").await.unwrap();
    let error = PgRunStore::open(&db.settings(&KEY)).await.expect_err("a schema and no meta table");
    assert!(matches!(error, StoreError::Corrupt(_)), "{error:?}");
    assert!(error.to_string().contains("make a new store"), "{error}");
    admin.batch_execute("DROP SCHEMA pupitre CASCADE").await.unwrap();
    PgRunStore::open(&db.settings(&KEY)).await.expect("the schema is gone and no table is left: the store is empty");
}

/// 2.28, 1.7 item 13: a database with a table and no schema `pupitre` stops the start, and the message names the
/// schema and the table. A store of 0.1.0 keeps its table `pupitre_meta` in `public`. A table of another program
/// stops the start too. The open makes nothing in this database.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_28_a_database_with_a_table_and_no_schema_pupitre_stops_the_start() {
    let db = PgTestEnv::require().new_database().await;
    let admin = db.admin_session().await;
    admin.batch_execute("CREATE TABLE public.pupitre_meta (store_schema integer, key_check text)").await.unwrap();
    let error = PgRunStore::open(&db.settings(&KEY)).await.expect_err("a store of 0.1.0 is not an empty store");
    let text = error.to_string();
    assert!(text.contains("storage.postgres") && text.contains("public") && text.contains("pupitre_meta"), "{text}");
    assert!(text.contains("pupitre"), "{text}");
    let schemas: i64 =
        admin.query_one("SELECT count(*) FROM pg_namespace WHERE nspname = 'pupitre'", &[]).await.unwrap().get(0);
    assert_eq!(schemas, 0, "the open made no schema");
    admin.batch_execute("DROP TABLE public.pupitre_meta; CREATE TABLE other_program (x integer)").await.unwrap();
    let error = PgRunStore::open(&db.settings(&KEY)).await.expect_err("a table of another program");
    assert!(error.to_string().contains("public.other_program"), "{error}");
    admin.batch_execute("DROP TABLE other_program").await.unwrap();
    PgRunStore::open(&db.settings(&KEY)).await.expect("no table is left: the store is empty");
}

/// 2.19: the tables, the sequence, the function and the trigger of the store are in the schema `pupitre`, and no
/// table is in `public`. The function sets the search path `pg_catalog, pupitre`, and each connection of the store
/// sets the same path. So an object of another schema never replaces an object of the store.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_19_the_objects_of_the_store_are_in_the_schema_pupitre_with_a_fixed_search_path() {
    let db = PgTestEnv::require().new_database().await;
    let store = PgRunStore::open(&db.settings(&KEY)).await.expect("an empty store opens");
    let admin = db.admin_session().await;
    let count = |sql: &'static str| {
        let admin = &admin;
        async move { admin.query_one(sql, &[]).await.unwrap().get::<_, i64>(0) }
    };
    assert_eq!(count("SELECT count(*) FROM pg_tables WHERE schemaname = 'public'").await, 0, "no table in public");
    assert_eq!(count("SELECT count(*) FROM pg_tables WHERE schemaname = 'pupitre'").await, 15);
    assert_eq!(
        count("SELECT count(*) FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace WHERE c.relkind = 'S' AND n.nspname = 'public'").await,
        0,
        "no sequence in public"
    );
    assert_eq!(
        count("SELECT count(*) FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace WHERE c.relkind = 'S' AND n.nspname = 'pupitre' AND c.relname = 'pupitre_change_seq'").await,
        1
    );
    let function = admin
        .query_one(
            "SELECT n.nspname, p.proconfig::text FROM pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace WHERE p.proname = 'pupitre_runs_status_guard'",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(function.get::<_, String>(0), "pupitre");
    assert_eq!(function.get::<_, String>(1), "{\"search_path=pg_catalog, pupitre\"}");
    // A connection of the store has the path of 2.19.
    let conn = store.shared().conn().await.unwrap();
    let path: String = conn.query_one("SHOW search_path", &[]).await.unwrap().get(0);
    assert_eq!(path, "pg_catalog, pupitre");
    // A table of `public` with the name of a table of the store changes nothing for the store.
    admin.batch_execute("CREATE TABLE public.leases (x integer); CREATE TABLE public.runs (x integer)").await.unwrap();
    let again = PgRunStore::open(&db.settings(&KEY)).await.expect("the store opens again");
    let one: i64 =
        again.shared().conn().await.unwrap().query_one("SELECT count(*) FROM leases", &[]).await.unwrap().get(0);
    assert_eq!(one, 0);
    assert_eq!(count("SELECT count(*) FROM public.leases").await, 0);
}

/// 2.28: an account other than the owner of the schema `pupitre` that has the right `CREATE` on it stops the start.
/// The message names the key `storage.postgres` and the account. A superuser is not such an account. The right
/// `CREATE` of `PUBLIC` stops the start too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_28_an_account_with_create_on_the_schema_stops_the_open() {
    let db = PgTestEnv::require().new_database().await;
    PgRunStore::open(&db.settings(&KEY)).await.expect("an empty store opens");
    let admin = db.admin_session().await;
    let role = format!("pt_other_{}", db.name.trim_start_matches("pt_"));
    admin.batch_execute(&format!("CREATE ROLE {role}")).await.unwrap();
    // A role with no right on the schema, and the superuser of the test, do not stop the open.
    PgRunStore::open(&db.settings(&KEY)).await.expect("no account has the right");
    admin.batch_execute(&format!("GRANT CREATE ON SCHEMA pupitre TO {role}")).await.unwrap();
    let error = PgRunStore::open(&db.settings(&KEY)).await.expect_err("an account with the right CREATE");
    let text = error.to_string();
    assert!(text.contains("storage.postgres") && text.contains(&role) && text.contains("pupitre"), "{text}");
    admin.batch_execute(&format!("REVOKE CREATE ON SCHEMA pupitre FROM {role}")).await.unwrap();
    PgRunStore::open(&db.settings(&KEY)).await.expect("the right is revoked");
    // The right of `PUBLIC` reaches each account.
    admin.batch_execute("GRANT CREATE ON SCHEMA pupitre TO PUBLIC").await.unwrap();
    let error = PgRunStore::open(&db.settings(&KEY)).await.expect_err("PUBLIC has the right CREATE");
    assert!(error.to_string().contains("storage.postgres") && error.to_string().contains("PUBLIC"), "{error}");
    admin.batch_execute("REVOKE CREATE ON SCHEMA pupitre FROM PUBLIC").await.unwrap();
    PgRunStore::open(&db.settings(&KEY)).await.expect("the right is revoked");
    admin.batch_execute(&format!("DROP ROLE {role}")).await.unwrap();
}

/// 2.28: an account that is a member of the owner of the schema `pupitre` stops the start, also when the account
/// does not inherit the rights of the owner (it can still use `SET ROLE`). The message names the account. A
/// superuser is not such an account. The test uses an owner account of its own: roles belong to the whole server,
/// so a member of the shared owner account would stop the open of the other tests.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_28_a_member_of_the_owner_of_the_schema_stops_the_start() {
    let db = PgTestEnv::require().new_database().await;
    let admin = db.admin_session().await;
    let suffix = db.name.trim_start_matches("pt_").to_string();
    let (owner, password) = (format!("pt_owner_{suffix}"), format!("pw{suffix}"));
    admin.batch_execute(&format!("CREATE ROLE {owner} LOGIN PASSWORD '{password}'")).await.unwrap();
    admin.batch_execute(&format!("ALTER DATABASE {} OWNER TO {owner}", db.name)).await.unwrap();
    let mut settings = db.settings(&KEY);
    settings.user = owner.clone();
    settings.password = PgPassword::new(password);
    PgRunStore::open(&settings).await.expect("an empty store opens");
    let role = format!("pt_member_{suffix}");
    admin.batch_execute(&format!("CREATE ROLE {role} NOINHERIT; GRANT {owner} TO {role}")).await.unwrap();
    let error = PgRunStore::open(&settings).await.expect_err("a member of the owner");
    let text = error.to_string();
    assert!(text.contains("storage.postgres") && text.contains(&role) && text.contains("member"), "{text}");
    admin.batch_execute(&format!("REVOKE {owner} FROM {role}")).await.unwrap();
    PgRunStore::open(&settings).await.expect("the membership is revoked");
    admin.batch_execute(&format!("DROP ROLE {role}")).await.unwrap();
}

/// 2.28: an object in the schema `pupitre` with another owner stops the start, also when the account that made it
/// has no right `CREATE` any more. The message names the object and the owner.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_28_an_object_of_another_owner_in_the_schema_stops_the_start() {
    let db = PgTestEnv::require().new_database().await;
    PgRunStore::open(&db.settings(&KEY)).await.expect("an empty store opens");
    let admin = db.admin_session().await;
    let role = format!("pt_plant_{}", db.name.trim_start_matches("pt_"));
    // The account has the right `CREATE` for a while, makes a function and a table, and loses the right.
    admin
        .batch_execute(&format!(
            "CREATE ROLE {role}; GRANT CREATE ON SCHEMA pupitre TO {role}; SET ROLE {role}; \
             CREATE FUNCTION pupitre.nextval(text) RETURNS bigint LANGUAGE sql AS 'SELECT 1::bigint'; \
             RESET ROLE; REVOKE CREATE ON SCHEMA pupitre FROM {role}"
        ))
        .await
        .unwrap();
    let error = PgRunStore::open(&db.settings(&KEY)).await.expect_err("a planted function");
    let text = error.to_string();
    assert!(text.contains("storage.postgres") && text.contains("pupitre.nextval") && text.contains(&role), "{text}");
    admin.batch_execute("DROP FUNCTION pupitre.nextval(text)").await.unwrap();
    PgRunStore::open(&db.settings(&KEY)).await.expect("the object is removed");
    admin
        .batch_execute(&format!(
            "GRANT CREATE ON SCHEMA pupitre TO {role}; SET ROLE {role}; CREATE TABLE pupitre.planted (x integer); \
             RESET ROLE; REVOKE CREATE ON SCHEMA pupitre FROM {role}"
        ))
        .await
        .unwrap();
    let error = PgRunStore::open(&db.settings(&KEY)).await.expect_err("a planted table");
    assert!(error.to_string().contains("pupitre.planted"), "{error}");
    admin.batch_execute(&format!("DROP TABLE pupitre.planted; DROP ROLE {role}")).await.unwrap();
    PgRunStore::open(&db.settings(&KEY)).await.expect("the object is removed");
}

/// 2.28: a database with no schema `pupitre` and an object of its own that is no table stops the start, and the
/// message names the object: a view, a materialized view, a sequence, a type, a function, a partitioned table and an
/// unlogged table. An object of another schema counts too. The array type and the row type that PostgreSQL makes for
/// a table are no objects of their own, so an empty database stays an empty store.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_28_a_database_with_a_view_a_sequence_a_type_or_a_function_and_no_schema_pupitre_stops_the_start() {
    let db = PgTestEnv::require().new_database().await;
    let admin = db.admin_session().await;
    let cases = [
        ("CREATE VIEW public.other_view AS SELECT 1 AS x", "DROP VIEW public.other_view", "view public.other_view"),
        (
            "CREATE MATERIALIZED VIEW public.other_mview AS SELECT 1 AS x",
            "DROP MATERIALIZED VIEW public.other_mview",
            "materialized view public.other_mview",
        ),
        ("CREATE SEQUENCE public.other_seq", "DROP SEQUENCE public.other_seq", "sequence public.other_seq"),
        ("CREATE TYPE public.other_type AS ENUM ('a')", "DROP TYPE public.other_type", "type public.other_type"),
        (
            "CREATE FUNCTION public.other_fn() RETURNS integer LANGUAGE sql AS 'SELECT 1'",
            "DROP FUNCTION public.other_fn()",
            "function public.other_fn",
        ),
        (
            "CREATE TABLE public.other_part (x integer) PARTITION BY RANGE (x)",
            "DROP TABLE public.other_part",
            "table public.other_part",
        ),
        (
            "CREATE UNLOGGED TABLE public.other_unlogged (x integer)",
            "DROP TABLE public.other_unlogged",
            "public.other_unlogged",
        ),
        (
            "CREATE SCHEMA other_schema; CREATE SEQUENCE other_schema.s",
            "DROP SCHEMA other_schema CASCADE",
            "sequence other_schema.s",
        ),
    ];
    for (make, remove, shown) in cases {
        admin.batch_execute(make).await.unwrap();
        let error = PgRunStore::open(&db.settings(&KEY)).await.expect_err(make);
        let text = error.to_string();
        assert!(
            text.contains("storage.postgres") && text.contains(shown) && text.contains("no schema pupitre"),
            "{make}: {text}"
        );
        let schemas: i64 =
            admin.query_one("SELECT count(*) FROM pg_namespace WHERE nspname = 'pupitre'", &[]).await.unwrap().get(0);
        assert_eq!(schemas, 0, "{make}: the open made no schema");
        admin.batch_execute(remove).await.unwrap();
    }
    // A table makes a row type and an array type. They do not count: the database is empty again.
    admin.batch_execute("CREATE TABLE public.t (x integer); DROP TABLE public.t").await.unwrap();
    PgRunStore::open(&db.settings(&KEY)).await.expect("no object is left: the store is empty");
}

/// The suffix of the roles of a test: the roles belong to the whole server, so each test names its own.
fn suffix(db: &pupitre_store::postgres::testing::TestDb) -> String {
    db.name.trim_start_matches("pt_").to_string()
}

/// 2.28: an account other than the owner that has a right on a table of the schema `pupitre` stops the start. A
/// right of `PUBLIC` stops it too. The message names the account, the right and the table. A superuser does not.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_28_an_account_with_a_right_on_a_table_of_the_schema_stops_the_start() {
    let db = PgTestEnv::require().new_database().await;
    PgRunStore::open(&db.settings(&KEY)).await.expect("an empty store opens");
    let admin = db.admin_session().await;
    let role = format!("pt_report_{}", suffix(&db));
    admin.batch_execute(&format!("CREATE ROLE {role}")).await.unwrap();
    PgRunStore::open(&db.settings(&KEY)).await.expect("a role with no right does not stop the open");
    for right in ["SELECT", "TRIGGER", "INSERT"] {
        admin.batch_execute(&format!("GRANT {right} ON pupitre.volumes TO {role}")).await.unwrap();
        let error = PgRunStore::open(&db.settings(&KEY)).await.expect_err(right);
        let text = error.to_string();
        assert!(
            text.contains("storage.postgres")
                && text.contains(&role)
                && text.contains(right)
                && text.contains("pupitre.volumes"),
            "{right}: {text}"
        );
        admin.batch_execute(&format!("REVOKE {right} ON pupitre.volumes FROM {role}")).await.unwrap();
        PgRunStore::open(&db.settings(&KEY)).await.expect("the right is revoked");
    }
    // A right on all the tables, as `GRANT ALL ON ALL TABLES IN SCHEMA` gives it.
    admin.batch_execute(&format!("GRANT ALL ON ALL TABLES IN SCHEMA pupitre TO {role}")).await.unwrap();
    let error = PgRunStore::open(&db.settings(&KEY)).await.expect_err("a right on all tables");
    assert!(error.to_string().contains(&role), "{error}");
    admin.batch_execute(&format!("REVOKE ALL ON ALL TABLES IN SCHEMA pupitre FROM {role}")).await.unwrap();
    admin.batch_execute("GRANT SELECT ON pupitre.leases TO PUBLIC").await.unwrap();
    let error = PgRunStore::open(&db.settings(&KEY)).await.expect_err("a right of PUBLIC");
    assert!(error.to_string().contains("PUBLIC") && error.to_string().contains("pupitre.leases"), "{error}");
    admin.batch_execute("REVOKE SELECT ON pupitre.leases FROM PUBLIC").await.unwrap();
    PgRunStore::open(&db.settings(&KEY)).await.expect("each right is revoked");
    admin.batch_execute(&format!("DROP ROLE {role}")).await.unwrap();
}

/// 2.28: a trigger, a policy and a rule that the base schema does not make stop the start, and the message names
/// the object and its table. The trigger `runs_status_guard` of the base schema and the rule of a view do not.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_28_a_trigger_a_policy_or_a_rule_that_the_base_schema_does_not_make_stops_the_start() {
    let db = PgTestEnv::require().new_database().await;
    PgRunStore::open(&db.settings(&KEY)).await.expect("an empty store opens");
    let admin = db.admin_session().await;
    // The store has its own trigger and no other.
    let own: i64 = admin
        .query_one(
            "SELECT count(*) FROM pg_trigger t JOIN pg_class c ON c.oid = t.tgrelid JOIN pg_namespace n ON n.oid = c.relnamespace \
             WHERE n.nspname = 'pupitre' AND NOT t.tgisinternal",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(own, 1, "the base schema makes one trigger");
    PgRunStore::open(&db.settings(&KEY)).await.expect("the trigger of the base schema is no refusal");
    let cases = [
        (
            "CREATE FUNCTION public.noop() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RETURN NEW; END $$; \
             CREATE TRIGGER planted BEFORE INSERT ON pupitre.volumes FOR EACH ROW EXECUTE FUNCTION public.noop()",
            "DROP TRIGGER planted ON pupitre.volumes; DROP FUNCTION public.noop()",
            "trigger planted on the table pupitre.volumes",
        ),
        (
            "CREATE TRIGGER second BEFORE UPDATE OF status ON pupitre.runs FOR EACH ROW \
             EXECUTE FUNCTION pupitre.pupitre_runs_status_guard()",
            "DROP TRIGGER second ON pupitre.runs",
            "trigger second on the table pupitre.runs",
        ),
        (
            "CREATE POLICY planted ON pupitre.volumes USING (true)",
            "DROP POLICY planted ON pupitre.volumes",
            "policy planted on the table pupitre.volumes",
        ),
        (
            "CREATE RULE planted AS ON INSERT TO pupitre.volumes DO ALSO NOTHING",
            "DROP RULE planted ON pupitre.volumes",
            "rule planted on the table pupitre.volumes",
        ),
    ];
    for (make, remove, shown) in cases {
        admin.batch_execute(make).await.unwrap();
        let error = PgRunStore::open(&db.settings(&KEY)).await.expect_err(make);
        let text = error.to_string();
        assert!(text.contains("storage.postgres") && text.contains(shown), "{make}: {text}");
        admin.batch_execute(remove).await.unwrap();
        PgRunStore::open(&db.settings(&KEY)).await.expect("the object is removed");
    }
}

/// 2.28, 7.13 item 44: an account with `CREATEROLE` can become the owner, so it is not an account that stops the
/// start, as a superuser is not. It can be a member of the owner, hold the right `CREATE` on the schema and hold a
/// right on a table. The test uses an owner account of its own, as the test of the members does.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_28_an_account_with_createrole_is_an_administrator_and_does_not_stop_the_start() {
    let db = PgTestEnv::require().new_database().await;
    let admin = db.admin_session().await;
    let suffix = suffix(&db);
    let (owner, password) = (format!("pt_owner_{suffix}"), format!("pw{suffix}"));
    admin.batch_execute(&format!("CREATE ROLE {owner} LOGIN PASSWORD '{password}'")).await.unwrap();
    admin.batch_execute(&format!("ALTER DATABASE {} OWNER TO {owner}", db.name)).await.unwrap();
    let mut settings = db.settings(&KEY);
    settings.user = owner.clone();
    settings.password = PgPassword::new(password);
    PgRunStore::open(&settings).await.expect("an empty store opens");
    let dba = format!("pt_dba_{suffix}");
    admin.batch_execute(&format!("CREATE ROLE {dba} NOINHERIT CREATEROLE; GRANT {owner} TO {dba}")).await.unwrap();
    admin
        .batch_execute(&format!("GRANT CREATE ON SCHEMA pupitre TO {dba}; GRANT SELECT ON pupitre.volumes TO {dba}"))
        .await
        .unwrap();
    PgRunStore::open(&settings).await.expect("an account with CREATEROLE is no account of 2.28");
    // The same account with no CREATEROLE stops the start, so the test sees the member check.
    admin.batch_execute(&format!("ALTER ROLE {dba} NOCREATEROLE")).await.unwrap();
    let error = PgRunStore::open(&settings).await.expect_err("an account with no CREATEROLE");
    assert!(error.to_string().contains(&dba), "{error}");
    admin.batch_execute(&format!("REVOKE ALL ON pupitre.volumes FROM {dba}; REVOKE CREATE ON SCHEMA pupitre FROM {dba}; REVOKE {owner} FROM {dba}")).await.unwrap();
    PgRunStore::open(&settings).await.expect("the rights are revoked");
    admin.batch_execute(&format!("DROP ROLE {dba}")).await.unwrap();
}

/// 2.19: each connection sets the isolation level `read committed`, whatever the default of the database. The
/// locks of 2.20 need it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_19_each_connection_reads_committed_whatever_the_default_of_the_database() {
    let db = PgTestEnv::require().new_database().await;
    let admin = db.admin_session().await;
    admin
        .batch_execute(&format!("ALTER DATABASE {} SET default_transaction_isolation = 'repeatable read'", db.name))
        .await
        .unwrap();
    let store = PgRunStore::open(&db.settings(&KEY)).await.expect("an empty store opens");
    let mut conn = store.shared().conn().await.unwrap();
    let level: String = conn.query_one("SHOW default_transaction_isolation", &[]).await.unwrap().get(0);
    assert_eq!(level, "read committed");
    let tx = conn.transaction().await.unwrap();
    let level: String = tx.query_one("SHOW transaction_isolation", &[]).await.unwrap().get(0);
    assert_eq!(level, "read committed", "a transaction of the store reads committed");
}

/// 2.28: the table `pupitre_meta` with no row is a defect of the store.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_28_a_meta_table_with_no_row_is_corrupt() {
    let db = PgTestEnv::require().new_database().await;
    PgRunStore::open(&db.settings(&KEY)).await.expect("the store opens");
    db.admin_session().await.batch_execute("DELETE FROM pupitre_meta").await.unwrap();
    let error = PgRunStore::open(&db.settings(&KEY)).await.expect_err("no meta row");
    assert!(matches!(error, StoreError::Corrupt(_)), "{error:?}");
}

/// 2.20: the checks of the DDL refuse what the spec forbids, also for a person who writes the tables.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_20_the_checks_of_the_tables_refuse_bad_rows() {
    let db = PgTestEnv::require().new_database().await;
    PgRunStore::open(&db.settings(&KEY)).await.expect("the store opens");
    let admin = db.admin_session().await;
    let refused = [
        "INSERT INTO runs (id, scope, playbook, mode, status, holds, record) VALUES ('short', 'a/b', 'p', 'check', 'starting', false, '\\x00')",
        "INSERT INTO leases (name, holder, expires_at, generation, seal_key_id, seal_public_key, seal_key_mac) VALUES ('other', 'h', now(), 1, 'k', decode(repeat('00', 32), 'hex'), decode(repeat('00', 32), 'hex'))",
        "INSERT INTO leases (name, holder, expires_at, generation, seal_key_id, seal_public_key, seal_key_mac) VALUES ('runner', 'h', now(), 0, 'k', decode(repeat('00', 32), 'hex'), decode(repeat('00', 32), 'hex'))",
        "INSERT INTO leases (name, holder, expires_at, generation, seal_key_id, seal_public_key, seal_key_mac) VALUES ('runner', 'h', now(), 1, 'k', decode('00', 'hex'), decode(repeat('00', 32), 'hex'))",
        "INSERT INTO stored_keys (name, type, fingerprint, public_key, blob, created_at) VALUES ('.bad', 'ed25519', 'f', 'p', '\\x00', now())",
        "INSERT INTO stored_keys (name, type, fingerprint, public_key, blob, created_at) VALUES ('good', 'dsa', 'f', 'p', '\\x00', now())",
        "INSERT INTO pupitre_meta (singleton, store_schema, key_check) VALUES (false, 3, repeat('a', 64))",
    ];
    for statement in refused {
        assert!(admin.batch_execute(statement).await.is_err(), "{statement}");
    }
    // One lease row at most: a second name is refused, and the one name `runner` is the key.
    admin
        .batch_execute("INSERT INTO leases (name, holder, expires_at, generation, seal_key_id, seal_public_key, seal_key_mac) VALUES ('runner', 'h', now(), 1, 'k', decode(repeat('00', 32), 'hex'), decode(repeat('00', 32), 'hex'))")
        .await
        .expect("the lease row");
    assert!(admin.batch_execute("INSERT INTO leases (name, holder, expires_at, generation, seal_key_id, seal_public_key, seal_key_mac) VALUES ('runner', 'h2', now(), 1, 'k', decode(repeat('00', 32), 'hex'), decode(repeat('00', 32), 'hex'))").await.is_err());
}
