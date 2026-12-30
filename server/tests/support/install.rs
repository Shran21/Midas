use midas_server::{
    database::{Database, MIGRATIONS, MigrationStatus, driver as sqlx, migrate, migration_status},
    install::postgres::{GRANTS, roles, verifier},
};
use sqlx::{ConnectOptions, Connection, PgConnection, postgres::PgConnectOptions};
use uuid::Uuid;

/// The installer's accounts on a second, empty database of the same cluster.
pub async fn installer_accounts_and_atomic_updates(
    options: &PgConnectOptions,
    admin: &mut PgConnection,
) {
    let (migrate_password, server_password) = (
        Uuid::new_v4().simple().to_string(),
        Uuid::new_v4().simple().to_string(),
    );
    for _ in 0..2 {
        // Twice, because the installer can be run again.
        let salt = *Uuid::new_v4().as_bytes();
        sqlx::raw_sql(sqlx_core::sql_str::AssertSqlSafe(roles(
            &verifier(&migrate_password, &salt),
            &verifier(&server_password, &salt),
        )))
        .execute(&mut *admin)
        .await
        .unwrap();
    }
    sqlx::raw_sql("CREATE DATABASE midas_test_upgrade TEMPLATE template0 ENCODING 'UTF8' LOCALE_PROVIDER builtin BUILTIN_LOCALE 'C.UTF-8' LC_COLLATE 'C' LC_CTYPE 'C'")
        .execute(&mut *admin)
        .await
        .unwrap();
    let there = options.clone().database("midas_test_upgrade");
    let mut fresh = PgConnection::connect_with(&there).await.unwrap();
    sqlx::raw_sql("REVOKE CREATE ON SCHEMA public FROM PUBLIC; CREATE SCHEMA midas AUTHORIZATION midas_owner; REVOKE ALL ON SCHEMA midas FROM PUBLIC;")
        .execute(&mut fresh)
        .await
        .unwrap();
    sqlx::raw_sql(GRANTS).execute(&mut fresh).await.unwrap();
    let url = |account: &str, password: &str| {
        there
            .clone()
            .username(account)
            .password(password)
            .to_url_lossy()
            .to_string()
    };
    let owner = url("midas_migrate", &migrate_password);
    let server = url("midas_server", &server_password);
    let all = MIGRATIONS.iter().count();
    let status = |applied, pending, newer| MigrationStatus {
        applied,
        pending,
        newer,
    };
    assert_eq!(
        migration_status(&owner, true).await.unwrap(),
        status(0, all, false)
    );

    // A late migration cannot be applied, so none of them may stay.
    sqlx::raw_sql("CREATE TABLE midas.domain_joins ()")
        .execute(&mut fresh)
        .await
        .unwrap();
    assert!(migrate(&owner, true).await.is_err());
    let tables: i64 =
        sqlx::query_scalar("SELECT count(*) FROM pg_tables WHERE schemaname = 'midas'")
            .fetch_one(&mut fresh)
            .await
            .unwrap();
    assert_eq!(tables, 1, "only the obstacle is left");
    sqlx::raw_sql("DROP TABLE midas.domain_joins")
        .execute(&mut fresh)
        .await
        .unwrap();
    migrate(&owner, true).await.unwrap();
    assert_eq!(
        migration_status(&owner, true).await.unwrap(),
        status(all, 0, false)
    );
    let database = Database::connect(&server, true, 1).await.unwrap();
    assert!(database.ready().await);
    database.close().await;
    assert!(migrate(&server, true).await.is_err());
    assert!(Database::connect(&owner, true, 1).await.is_err());

    // An older program must notice that it does not belong to this database.
    sqlx::raw_sql("INSERT INTO midas._sqlx_migrations SELECT 999999999999, 'later', installed_on, success, checksum, execution_time FROM midas._sqlx_migrations LIMIT 1")
        .execute(&mut fresh)
        .await
        .unwrap();
    assert_eq!(
        migration_status(&owner, true).await.unwrap(),
        status(all + 1, 0, true)
    );
    fresh.close().await.unwrap();
}
