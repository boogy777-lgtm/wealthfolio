// Test-only shell for the production AddonStorageRepository. The database, CRUD
// methods and Diesel schema are real. No writer task, pool or sync service runs.
// A separate file is used for each profile. Nothing touches an existing DB.
extern crate self as wealthfolio_core;
#[allow(unused_imports)] // Stock module also reexports the row struct.
mod persistent;
mod schema;
mod utils;

mod sync {
    pub enum SyncEntity {
        AddonStorage,
    }
    pub enum SyncOperation {
        Update,
        Delete,
    }
    pub struct OutboxWriteRequest;
    impl OutboxWriteRequest {
        pub fn new(_: SyncEntity, _: String, _: SyncOperation, _: serde_json::Value) -> Self {
            Self
        }
    }
}

mod db {
    use crate::{errors::Result, sync::OutboxWriteRequest};
    use diesel::{connection::SimpleConnection, Connection, SqliteConnection};
    use std::{path::Path, sync::Arc};

    pub struct DbPool(String);
    pub struct WriteHandle(Arc<DbPool>);
    pub struct Tx<'a>(&'a mut SqliteConnection);

    pub fn setup(root: &Path) -> (Arc<DbPool>, WriteHandle) {
        std::fs::create_dir_all(root).unwrap();
        let db_path = root.join("qa.sqlite");
        let pool = Arc::new(DbPool(db_path.to_str().unwrap().to_string()));
        if !db_path.exists() {
            get_connection(&pool)
                .unwrap()
                .batch_execute(include_str!("migration.sql"))
                .unwrap();
        }
        let writer = WriteHandle(Arc::clone(&pool));
        (pool, writer)
    }
    pub fn get_connection(pool: &DbPool) -> Result<SqliteConnection> {
        Ok(SqliteConnection::establish(&pool.0).unwrap())
    }
    impl Tx<'_> {
        pub fn conn(&mut self) -> &mut SqliteConnection {
            self.0
        }
        pub fn queue_outbox(&mut self, _: OutboxWriteRequest) {}
    }
    impl WriteHandle {
        pub async fn exec_tx<T>(&self, f: impl FnOnce(&mut Tx<'_>) -> Result<T>) -> Result<T> {
            get_connection(&self.0)?.transaction(|c| f(&mut Tx(c)))
        }
        pub async fn exec<T>(
            &self,
            f: impl FnOnce(&mut SqliteConnection) -> Result<T>,
        ) -> Result<T> {
            get_connection(&self.0)?.transaction(f)
        }
    }
}
