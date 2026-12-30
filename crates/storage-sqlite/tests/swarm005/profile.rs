//! Test-only temporary profile and installed ZIP fixture.
use diesel::prelude::*;
use sha2::{Digest, Sha256};
use std::{
    ops::{Deref, DerefMut},
    path::Path,
    sync::{Arc, Mutex},
};
use wealthfolio_core::{
    addons::{AddonService, AddonServiceTrait},
    finam::{FinamService, DEMO_KEY},
    secrets::SecretStore,
};
use wealthfolio_storage_sqlite::{
    addons::AddonStorageRepository,
    candle_archive::{
        recovery::{
            lifecycle::{Lifecycle, Scope},
            profile::{self, Profile as Inner},
        },
        CandleArchive,
    },
    db::{write_actor::spawn_writer, DbAccess},
    StorageError,
};

#[derive(Default)]
struct DemoStore(Mutex<Option<String>>);
impl SecretStore for DemoStore {
    fn set_secret(&self, _: &str, value: &str) -> wealthfolio_core::Result<()> {
        assert_eq!(value, DEMO_KEY);
        *self.0.lock().unwrap() = Some(value.to_owned());
        Ok(())
    }
    fn get_secret(&self, _: &str) -> wealthfolio_core::Result<Option<String>> {
        Ok(self.0.lock().unwrap().clone())
    }
    fn delete_secret(&self, _: &str) -> wealthfolio_core::Result<()> {
        *self.0.lock().unwrap() = None;
        Ok(())
    }
}

pub struct Profile(Inner);
impl Deref for Profile {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        &self.0
    }
}
impl DerefMut for Profile {
    fn deref_mut(&mut self) -> &mut Inner {
        &mut self.0
    }
}
impl Profile {
    pub async fn open(dir: &Path) -> Self {
        let path = dir.join("test.db");
        let db = DbAccess::plaintext(path.to_str().unwrap());
        db.prepare().unwrap();
        db.run_migrations().unwrap();
        let pool = db.create_pool().unwrap();
        let writer = spawn_writer(pool.as_ref().clone()).unwrap();
        let archive = CandleArchive::new(pool.clone(), writer.clone());
        let storage = Arc::new(AddonStorageRepository::new(pool, writer.clone()));
        let addons = Arc::new(AddonService::new(dir.join("addons"), "qa", storage));
        let id = "offline-test".to_string();
        let service = Arc::new(FinamService::new(
            Arc::new(DemoStore::default()),
            id.clone(),
        ));
        let mut p = Self(
            Inner::new(
                archive,
                addons,
                service,
                Lifecycle::new(),
                Scope {
                    profile: id,
                    db: String::new(),
                    connection: "demo-1".into(),
                    symbol: super::SYMBOL.into(),
                },
                Arc::new(|| true),
            )
            .unwrap(),
        );
        if p.setting("instance_id").is_none() {
            writer.exec(|conn| { diesel::sql_query("INSERT INTO app_settings(setting_key,setting_value) VALUES('instance_id',hex(randomblob(16)))").execute(conn).map_err(StorageError::from)?; Ok(()) }).await.unwrap();
        }
        p.scope.db = p.setting("instance_id").unwrap();
        p
    }
    pub async fn set_config(&self, raw: &str) {
        self.addons
            .set_addon_storage_item(profile::ADDON, profile::CONFIG, raw)
            .await
            .unwrap();
    }
    pub async fn consent(&self, allow: bool) -> wealthfolio_core::Result<()> {
        self.gate.invalidate();
        self.service.disconnect().unwrap();
        let scope = serde_json::json!([
            self.scope.profile,
            self.scope.db,
            self.scope.connection,
            self.scope.symbol
        ]);
        self.put(
            profile::OPT_IN,
            if allow {
                scope.to_string()
            } else {
                String::new()
            },
        )
        .await
    }
    pub fn activate(&self, online: bool, store_available: bool) {
        let scope = serde_json::json!([
            self.scope.profile,
            self.scope.db,
            self.scope.connection,
            self.scope.symbol
        ]);
        let consent = store_available
            && self.setting(profile::OPT_IN) == Some(scope.to_string())
            && self.setting("instance_id").as_deref() == Some(&self.scope.db);
        self.gate.select(self.scope.clone(), consent);
        self.gate.set_foreground(true);
        self.gate.set_online(online);
    }
    pub fn connect_demo(&self) -> Result<(), &'static str> {
        if self.service.is_read_only_build() {
            return Err("demo unavailable");
        }
        if !self.service.quotes_enabled() {
            self.service
                .connect(Some(DEMO_KEY.into()))
                .map_err(|_| "denied")?;
            self.service
                .set_permissions(true, false, false)
                .map_err(|_| "denied")?;
        }
        Ok(())
    }
    pub async fn view(
        &self,
        start: i64,
        end: i64,
        now: i64,
    ) -> wealthfolio_storage_sqlite::candle_archive::ArchiveView {
        self.0.view(start, end, now).await.unwrap()
    }
    pub async fn install(&self) {
        let zip = std::fs::read(std::env::var("WF005_ZIP").unwrap()).unwrap();
        assert_eq!(
            hex::encode(Sha256::digest(&zip)),
            "c2ac064aa99fa071f09d86dc4a522719e9f9ade7ae4f6cf1efa94d7b38c7740d"
        );
        let installed = self
            .addons
            .install_addon_zip(zip, true, vec![])
            .await
            .unwrap();
        assert_eq!(installed.id, profile::ADDON);
        assert!(self.enabled());
    }
}
