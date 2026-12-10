// SPDX-License-Identifier: MIT OR Apache-2.0
//! The open of the store of the profile `postgres`: the base schema, the schema number and the key check
//! (2.27, 2.28).
//!
//! An empty store gets the base schema in one transaction, under an advisory lock, so two instances that start
//! together make it one time. A store of another schema number, or with another key check, stops the open. A
//! database with an object of its own and no schema `pupitre` is not an empty store: it stops the open.

use tokio_postgres::GenericClient;

use crate::mac::DerivedKeys;
use crate::types::StoreError;

/// The number of the base schema (2.28).
pub const STORE_SCHEMA: u32 = 3;

/// The DDL of 2.19 and 2.20, in one file.
const BASE_SCHEMA: &str = include_str!("../../schema/postgres-base-3.sql");

/// The advisory lock of the first make of the schema. It is not one of the keys of the spec.
const SCHEMA_LOCK: i64 = 0x5075_7069_7472_6334;

/// The schema of the store (2.19). Each table, the sequence, the function and the trigger are in it.
const STORE_NAMESPACE: &str = "pupitre";

/// The row of `pupitre_meta`: the schema number and the key check. `None` when the database has no schema
/// `pupitre` (the caller then checks that the database has no table, 2.28). A schema `pupitre` with no table `pupitre_meta` is `Corrupt`.
async fn read_meta(client: &impl GenericClient) -> Result<Option<(i32, String)>, StoreError> {
    // The queries read the catalog with the snapshot of the statement. `to_regclass` can give a stale answer: a
    // connection that looked for the missing table keeps that answer until it takes a lock on a table.
    let schema = client
        .query_one("SELECT count(*) FROM pg_catalog.pg_namespace WHERE nspname = $1", &[&STORE_NAMESPACE])
        .await?;
    if schema.try_get::<_, i64>(0)? == 0 {
        return Ok(None);
    }
    let exists = client
        .query_one(
            "SELECT count(*) FROM pg_catalog.pg_tables WHERE schemaname = $1 AND tablename = 'pupitre_meta'",
            &[&STORE_NAMESPACE],
        )
        .await?;
    if exists.try_get::<_, i64>(0)? == 0 {
        return Err(StoreError::Corrupt(
            "the database has the schema pupitre and no table pupitre_meta: make a new store".to_string(),
        ));
    }
    let row = client.query_opt("SELECT store_schema, key_check FROM pupitre.pupitre_meta", &[]).await?;
    match row {
        None => Err(StoreError::Corrupt("pupitre_meta has no row".to_string())),
        Some(row) => Ok(Some((row.try_get(0)?, row.try_get(1)?))),
    }
}

/// 2.28: a database with no schema `pupitre` is an empty store only when it holds no object of its own. Such an
/// object is a relation of any kind (table, view, sequence, index, foreign table, composite type), a function or a
/// type in a schema other than `pg_catalog`, `information_schema` and `pg_toast`. The types that PostgreSQL makes for
/// a relation (the row type) or for another type (the array type) are not objects of their own. A table of another
/// program, for example the table `pupitre_meta` that a store of 0.1.0 keeps in `public`, stops the start. Only
/// Pupitre uses the database (7.2). The error names the kind, the schema and the object.
async fn check_no_foreign_object(client: &impl GenericClient) -> Result<(), StoreError> {
    let rows = client
        .query(
            "SELECT kind, nsp, name FROM ( \
                SELECT CASE c.relkind WHEN 'r' THEN 'table' WHEN 'p' THEN 'table' WHEN 'v' THEN 'view' \
                           WHEN 'm' THEN 'materialized view' WHEN 'S' THEN 'sequence' WHEN 'f' THEN 'foreign table' \
                           WHEN 'i' THEN 'index' WHEN 'I' THEN 'index' WHEN 'c' THEN 'type' ELSE 'relation' END AS kind, \
                       n.nspname::text AS nsp, c.relname::text AS name \
                  FROM pg_catalog.pg_class c, pg_catalog.pg_namespace n \
                 WHERE c.relnamespace = n.oid \
                UNION ALL \
                SELECT 'function', n.nspname::text, p.proname::text \
                  FROM pg_catalog.pg_proc p, pg_catalog.pg_namespace n \
                 WHERE p.pronamespace = n.oid \
                UNION ALL \
                SELECT 'type', n.nspname::text, t.typname::text \
                  FROM pg_catalog.pg_type t, pg_catalog.pg_namespace n \
                 WHERE t.typnamespace = n.oid AND t.typrelid = 0 AND t.typcategory <> 'A' \
             ) found \
             WHERE nsp NOT IN ('pg_catalog', 'information_schema', 'pg_toast') \
             ORDER BY nsp, name, kind LIMIT 1",
            &[],
        )
        .await?;
    if let Some(row) = rows.first() {
        let (kind, schema, name): (String, String, String) = (row.try_get(0)?, row.try_get(1)?, row.try_get(2)?);
        return Err(StoreError::Unavailable(format!(
            "storage.postgres: the database holds the {kind} {schema}.{name} and no schema pupitre: \
             use a database that only Pupitre uses (2.28)"
        )));
    }
    Ok(())
}

/// 2.28: no account other than the owner of the schema `pupitre` has the right `CREATE` on it, and no such
/// account is a member of the owner. No object of the schema has another owner. No such account has a right on a
/// table of the schema. The schema has no trigger, no policy and no rule that the base schema does not make. A
/// superuser of PostgreSQL and an account with `CREATEROLE` are not such accounts: each one can become the owner
/// (7.13 item 44). The error names the role or the object, or `PUBLIC` when the right is granted to all.
async fn check_schema_rights(client: &impl GenericClient) -> Result<(), StoreError> {
    // The right of `PUBLIC` reaches each account, so it comes first: the message names `PUBLIC`.
    let public = client
        .query_one(
            "SELECT count(*) FROM pg_catalog.pg_namespace n, pg_catalog.aclexplode(n.nspacl) a \
             WHERE n.nspname = $1 AND a.grantee = 0 AND a.privilege_type = 'CREATE'",
            &[&STORE_NAMESPACE],
        )
        .await?;
    if public.try_get::<_, i64>(0)? > 0 {
        return Err(StoreError::Unavailable(
            "storage.postgres: the account PUBLIC has the right CREATE on the schema pupitre: revoke it".to_string(),
        ));
    }
    let rows = client
        .query(
            "SELECT r.rolname FROM pg_catalog.pg_roles r, pg_catalog.pg_namespace n \
             WHERE n.nspname = $1 AND NOT r.rolsuper AND NOT r.rolcreaterole AND r.oid <> n.nspowner \
               AND pg_catalog.has_schema_privilege(r.oid, n.oid, 'CREATE') \
             ORDER BY r.rolname LIMIT 1",
            &[&STORE_NAMESPACE],
        )
        .await?;
    if let Some(row) = rows.first() {
        let role: String = row.try_get(0)?;
        return Err(StoreError::Unavailable(format!(
            "storage.postgres: the account {role} has the right CREATE on the schema pupitre: revoke it"
        )));
    }
    // A member of the owner can become the owner with `SET ROLE`, also when it does not inherit the rights.
    let rows = client
        .query(
            "SELECT r.rolname FROM pg_catalog.pg_roles r, pg_catalog.pg_namespace n \
             WHERE n.nspname = $1 AND NOT r.rolsuper AND NOT r.rolcreaterole AND r.oid <> n.nspowner \
               AND pg_catalog.pg_has_role(r.oid, n.nspowner, 'MEMBER') \
             ORDER BY r.rolname LIMIT 1",
            &[&STORE_NAMESPACE],
        )
        .await?;
    if let Some(row) = rows.first() {
        let role: String = row.try_get(0)?;
        return Err(StoreError::Unavailable(format!(
            "storage.postgres: the account {role} is a member of the owner of the schema pupitre: revoke the membership"
        )));
    }
    // An object that another account made in the schema can take the place of an object of the store.
    let rows = client
        .query(
            "SELECT kind, name, owner FROM ( \
                SELECT 'relation' AS kind, c.relname::text AS name, o.rolname::text AS owner \
                  FROM pg_catalog.pg_class c, pg_catalog.pg_namespace n, pg_catalog.pg_roles o \
                 WHERE n.nspname = $1 AND c.relnamespace = n.oid AND c.relowner <> n.nspowner AND o.oid = c.relowner \
                UNION ALL \
                SELECT 'function', p.proname::text, o.rolname::text \
                  FROM pg_catalog.pg_proc p, pg_catalog.pg_namespace n, pg_catalog.pg_roles o \
                 WHERE n.nspname = $1 AND p.pronamespace = n.oid AND p.proowner <> n.nspowner AND o.oid = p.proowner \
                UNION ALL \
                SELECT 'type', t.typname::text, o.rolname::text \
                  FROM pg_catalog.pg_type t, pg_catalog.pg_namespace n, pg_catalog.pg_roles o \
                 WHERE n.nspname = $1 AND t.typnamespace = n.oid AND t.typowner <> n.nspowner AND o.oid = t.typowner \
                UNION ALL \
                SELECT 'operator', x.oprname::text, o.rolname::text \
                  FROM pg_catalog.pg_operator x, pg_catalog.pg_namespace n, pg_catalog.pg_roles o \
                 WHERE n.nspname = $1 AND x.oprnamespace = n.oid AND x.oprowner <> n.nspowner AND o.oid = x.oprowner \
             ) found ORDER BY kind, name LIMIT 1",
            &[&STORE_NAMESPACE],
        )
        .await?;
    if let Some(row) = rows.first() {
        let (kind, name, owner): (String, String, String) = (row.try_get(0)?, row.try_get(1)?, row.try_get(2)?);
        return Err(StoreError::Unavailable(format!(
            "storage.postgres: the {kind} pupitre.{name} has the owner {owner}, not the owner of the schema pupitre: remove it"
        )));
    }
    check_table_rights(client).await?;
    check_no_foreign_trigger_policy_rule(client).await
}

/// 2.28: no account other than the owner has a right on a table of the schema `pupitre`. A right `TRIGGER` lets an
/// account make a trigger that runs as the account of the store at each write. `PUBLIC` is named as such. A
/// superuser and an account with `CREATEROLE` do not count.
async fn check_table_rights(client: &impl GenericClient) -> Result<(), StoreError> {
    let rows = client
        .query(
            "SELECT c.relname::text, CASE WHEN a.grantee = 0 THEN 'PUBLIC' ELSE r.rolname::text END, a.privilege_type \
               FROM pg_catalog.pg_class c \
               JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace, \
                    pg_catalog.aclexplode(c.relacl) a \
               LEFT JOIN pg_catalog.pg_roles r ON r.oid = a.grantee \
              WHERE n.nspname = $1 AND c.relkind IN ('r', 'p') \
                AND a.grantee <> c.relowner AND a.grantee <> n.nspowner \
                AND (a.grantee = 0 OR NOT (r.rolsuper OR r.rolcreaterole)) \
              ORDER BY c.relname, 2, a.privilege_type LIMIT 1",
            &[&STORE_NAMESPACE],
        )
        .await?;
    if let Some(row) = rows.first() {
        let (table, account, right): (String, String, String) = (row.try_get(0)?, row.try_get(1)?, row.try_get(2)?);
        return Err(StoreError::Unavailable(format!(
            "storage.postgres: the account {account} has the right {right} on the table pupitre.{table}: revoke it"
        )));
    }
    Ok(())
}

/// 2.28: the schema `pupitre` has no trigger, no policy and no rule that the base schema does not make. The base
/// schema makes one trigger, `runs_status_guard` on `runs` (4.36), and no policy and no rule. A rule of a view is
/// the rule `_RETURN` and is not a rule in the sense of 2.28. Such an object runs with the rights of the account of
/// the store at each write of the table.
async fn check_no_foreign_trigger_policy_rule(client: &impl GenericClient) -> Result<(), StoreError> {
    let rows = client
        .query(
            "SELECT kind, name, tbl FROM ( \
                SELECT 'trigger' AS kind, t.tgname::text AS name, c.relname::text AS tbl \
                  FROM pg_catalog.pg_trigger t, pg_catalog.pg_class c, pg_catalog.pg_namespace n, pg_catalog.pg_proc p \
                 WHERE n.nspname = $1 AND c.relnamespace = n.oid AND t.tgrelid = c.oid AND p.oid = t.tgfoid \
                   AND NOT t.tgisinternal \
                   AND NOT (c.relname = 'runs' AND t.tgname = 'runs_status_guard' \
                            AND p.proname = 'pupitre_runs_status_guard' AND p.pronamespace = n.oid) \
                UNION ALL \
                SELECT 'policy', l.polname::text, c.relname::text \
                  FROM pg_catalog.pg_policy l, pg_catalog.pg_class c, pg_catalog.pg_namespace n \
                 WHERE n.nspname = $1 AND c.relnamespace = n.oid AND l.polrelid = c.oid \
                UNION ALL \
                SELECT 'rule', w.rulename::text, c.relname::text \
                  FROM pg_catalog.pg_rewrite w, pg_catalog.pg_class c, pg_catalog.pg_namespace n \
                 WHERE n.nspname = $1 AND c.relnamespace = n.oid AND w.ev_class = c.oid \
                   AND NOT (c.relkind IN ('v', 'm') AND w.rulename = '_RETURN') \
             ) found ORDER BY kind, tbl, name LIMIT 1",
            &[&STORE_NAMESPACE],
        )
        .await?;
    if let Some(row) = rows.first() {
        let (kind, name, table): (String, String, String) = (row.try_get(0)?, row.try_get(1)?, row.try_get(2)?);
        return Err(StoreError::Unavailable(format!(
            "storage.postgres: the {kind} {name} on the table pupitre.{table} is not made by the base schema: remove it"
        )));
    }
    Ok(())
}

/// The database encoding MUST be `UTF8`: the text columns hold ids and names.
async fn check_encoding(client: &impl GenericClient) -> Result<(), StoreError> {
    let row = client.query_one("SELECT current_setting('server_encoding')", &[]).await?;
    let encoding: String = row.try_get(0)?;
    if encoding.eq_ignore_ascii_case("UTF8") {
        Ok(())
    } else {
        Err(StoreError::Unavailable(format!("the database encoding is {encoding}: Pupitre needs UTF8")))
    }
}

/// Compare the version and the key check of a store with the binary and the key (2.27, 2.28).
fn judge(version: i32, check: &str, keys: &DerivedKeys) -> Result<(), StoreError> {
    let found = u32::try_from(version).map_err(|_| StoreError::Corrupt("pupitre_meta.store_schema".to_string()))?;
    if found < STORE_SCHEMA {
        return Err(StoreError::SchemaOlder { found, expected: STORE_SCHEMA });
    }
    if found > STORE_SCHEMA {
        return Err(StoreError::SchemaNewer { found, expected: STORE_SCHEMA });
    }
    if !keys.key_check_matches(check) {
        return Err(StoreError::KeyMismatch);
    }
    Ok(())
}

/// Open the store (2.28): make the base schema in an empty store, or check the schema number and the key
/// check of a store that exists. Then check the rights on the schema `pupitre`.
pub(crate) async fn open_schema(client: &mut tokio_postgres::Client, keys: &DerivedKeys) -> Result<(), StoreError> {
    check_encoding(client).await?;
    // The common case: the store exists. A read with no lock gives the answer.
    if let Some((version, check)) = read_meta(client).await? {
        judge(version, &check, keys)?;
        return check_schema_rights(client).await;
    }
    let tx = client.transaction().await?;
    tx.execute("SELECT pg_advisory_xact_lock($1)", &[&SCHEMA_LOCK]).await?;
    // Another instance can have made the schema while this call waited for the lock.
    if let Some((version, check)) = read_meta(&tx).await? {
        judge(version, &check, keys)?;
        drop(tx);
        return check_schema_rights(client).await;
    }
    check_no_foreign_object(&tx).await?;
    tx.batch_execute(BASE_SCHEMA).await?;
    let version = i32::try_from(STORE_SCHEMA).unwrap_or(i32::MAX);
    tx.execute("INSERT INTO pupitre_meta (store_schema, key_check) VALUES ($1, $2)", &[&version, &keys.key_check()])
        .await?;
    check_schema_rights(&tx).await?;
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mac::SecretKey;

    /// The tables of the base schema (2.19, 2.20), `pupitre_meta` excluded.
    const BASE_TABLES: &[&str] = &[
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

    fn keys(byte: u8) -> DerivedKeys {
        DerivedKeys::derive(&SecretKey::from_bytes([byte; 32]))
    }

    /// 2.28: the base schema has the number 3.
    #[test]
    fn p2_28_the_base_schema_has_the_number_3() {
        assert_eq!(STORE_SCHEMA, 3);
    }

    /// 2.28: the file of the base schema makes `pupitre_meta` and each table that the check of an empty store
    /// names, and no other table.
    #[test]
    fn p2_28_the_base_schema_file_makes_the_tables_of_2_19_and_2_20() {
        let mut made: Vec<&str> = BASE_SCHEMA
            .lines()
            .filter_map(|line| line.strip_prefix("CREATE TABLE "))
            .filter_map(|rest| rest.split_whitespace().next())
            .collect();
        made.sort_unstable();
        let mut expected: Vec<&str> = BASE_TABLES.to_vec();
        expected.push("pupitre_meta");
        expected.sort_unstable();
        assert_eq!(made, expected);
    }

    /// 2.27, 2.28: a schema number that is lower, or higher, and a key check that differs, stop the open. The
    /// schema number comes before the key check.
    #[test]
    fn p2_28_the_judge_checks_the_schema_number_before_the_key_check() {
        let own = keys(1);
        let check = own.key_check();
        assert_eq!(judge(3, &check, &own), Ok(()));
        assert_eq!(judge(2, &check, &own), Err(StoreError::SchemaOlder { found: 2, expected: 3 }));
        assert_eq!(judge(2, "not a check", &own), Err(StoreError::SchemaOlder { found: 2, expected: 3 }));
        assert_eq!(judge(4, &check, &own), Err(StoreError::SchemaNewer { found: 4, expected: 3 }));
        assert_eq!(judge(3, &check, &keys(2)), Err(StoreError::KeyMismatch));
        assert_eq!(judge(3, "short", &own), Err(StoreError::KeyMismatch));
        assert!(matches!(judge(-1, &check, &own), Err(StoreError::Corrupt(_))));
    }
}
