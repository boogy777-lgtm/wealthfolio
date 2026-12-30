//! Same-installation restore of a synthetic profile using the production backup path.
use super::{control, installed, recover, Profile, Trigger};
use rusqlite::Connection;
use std::path::Path;
use wealthfolio_storage_sqlite::db::{
    maintenance::{self, MaintenanceRequest},
    portable, DatabaseOwner, DbAccess,
};

fn outbox(path: &Path) -> Vec<String> {
    let conn = Connection::open(path).unwrap();
    let mut query = conn
        .prepare(
            "SELECT json_array(event_id, entity, entity_id, op, client_timestamp, payload, \
         payload_key_version, sent, status, retry_count, next_retry_at, last_error, \
         last_error_code, device_id, created_at) FROM sync_outbox ORDER BY event_id",
        )
        .unwrap();
    let rows = query.query_map([], |row| row.get(0)).unwrap();
    rows.map(|row| row.unwrap()).collect()
}

fn seed_local_data(path: &Path) {
    let conn = Connection::open(path).unwrap();
    conn.execute(
        "INSERT INTO accounts (id, name, currency) VALUES ('fixture-account', 'Synthetic portfolio', 'USD')",
        [],
    ).unwrap();
    conn.execute(
        "INSERT INTO sync_outbox (event_id, entity, entity_id, op, client_timestamp, payload, payload_key_version, created_at) \
         VALUES ('fixture-event', 'account', 'fixture-account', 'upsert', '2026-01-01T00:00:00Z', '{}', 1, '2026-01-01T00:00:00Z')",
        [],
    ).unwrap();
}

fn account(path: &Path) -> (String, String) {
    Connection::open(path)
        .unwrap()
        .query_row(
            "SELECT name, currency FROM accounts WHERE id='fixture-account'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap()
}

#[tokio::test]
async fn same_installation_restore_requires_new_consent() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("test.db");
    let p = installed(&dir).await;
    seed_local_data(&db_path);
    let before_outbox = outbox(&db_path);
    assert!(before_outbox
        .iter()
        .any(|row| row.contains("fixture-event")));
    let (h, mut src) = control();
    let original_snapshot = recover(&p, &mut src, h, Trigger::ColdStart).await.unwrap();
    assert_eq!(
        outbox(&db_path),
        before_outbox,
        "publishing the snapshot must not enqueue sync events"
    );
    let original_view = p.view(h.start, h.end(), h.now).await;
    assert_eq!(original_view.rows.len(), 5);
    let instance_id = p.scope.db.clone();
    let connection = p.scope.connection.clone();
    assert!(p.cached().is_some());

    let access = DbAccess::plaintext(db_path.to_str().unwrap());
    let exported = portable::export(&access, dir.path(), None).unwrap();
    let prepared = portable::prepare_import(&exported.path, dir.path(), None, None).unwrap();
    p.writer.shutdown().await;
    drop(p);
    let owner = DatabaseOwner::acquire(access.path()).unwrap();
    let outcome = maintenance::run(
        dir.path().to_str().unwrap(),
        &access,
        MaintenanceRequest::Restore {
            backup_path: prepared.access.path().into(),
            device_key: prepared.access.key().cloned(),
        },
        &owner,
    )
    .unwrap();
    assert_eq!(outcome.access.path(), access.path());
    drop(owner);
    drop(prepared);
    drop(exported);

    assert_eq!(
        account(&db_path),
        ("Synthetic portfolio".into(), "USD".into())
    );
    // Portable restore deliberately starts a new device-sync baseline.
    let restored_outbox = outbox(&db_path);
    assert!(restored_outbox.is_empty());
    let p = Profile::open(dir.path()).await;
    assert_eq!(p.scope.db, instance_id);
    assert_eq!(p.scope.connection, connection);
    assert_eq!(
        p.setting("restore_reconnect_required").as_deref(),
        Some("true")
    );
    assert_eq!(p.view(h.start, h.end(), h.now).await, original_view);
    assert!(p
        .setting("local.swarm005.consent")
        .is_none_or(|value| value.is_empty()));
    assert!(p.cached().is_none());
    p.activate(true, true);
    let calls = src.calls.len();
    assert_eq!(
        recover(&p, &mut src, h, Trigger::ColdStart).await,
        Err("not admitted")
    );
    assert_eq!(src.calls.len(), calls);

    // Even if the shared reconnect marker is later cleared, the restored opt-in
    // and derived snapshot must not silently return on the next profile opening.
    p.put("restore_reconnect_required", "false".into())
        .await
        .unwrap();
    p.writer.shutdown().await;
    drop(p);
    let p = Profile::open(dir.path()).await;
    assert_eq!(p.scope.db, instance_id);
    assert_eq!(p.scope.connection, connection);
    assert!(p
        .setting("local.swarm005.consent")
        .is_none_or(|value| value.is_empty()));
    assert!(p.cached().is_none());
    p.activate(true, true);
    assert_eq!(
        recover(&p, &mut src, h, Trigger::ColdStart).await,
        Err("not admitted")
    );
    assert_eq!(src.calls.len(), calls);
    assert_eq!(p.view(h.start, h.end(), h.now).await, original_view);

    p.consent(true).await.unwrap();
    p.activate(true, true);
    let rebuilt = recover(&p, &mut src, h, Trigger::ColdStart).await.unwrap();
    assert_eq!(rebuilt, original_snapshot);
    assert!(src.calls.len() > calls);
    assert_eq!(p.view(h.start, h.end(), h.now).await, original_view);
    assert_eq!(
        outbox(&db_path),
        restored_outbox,
        "renewed recovery and snapshot must not enqueue sync events"
    );
    assert_eq!(
        account(&db_path),
        ("Synthetic portfolio".into(), "USD".into())
    );
    p.writer.shutdown().await;
}
