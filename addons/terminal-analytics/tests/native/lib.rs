// RND-001. Tests run only in the throw-away crate assembled by run.py.
// The ZIP, file system, manifest, permissions and lifecycle code are Wealthfolio's.
// The network and Store must never be reached. Their constructors fail the test.
#![allow(dead_code)]

extern crate self as wealthfolio_http;
pub fn client() -> reqwest::Client {
    panic!("Unexpected Store request in a local installation");
}
mod errors;
#[cfg(feature = "sqlite")]
include!("sqlite.rs");
mod addons {
    pub mod addon_traits;
    pub mod models;
    pub mod service;
    pub mod storage_repository;
    pub use models::*;
    #[cfg(feature = "sqlite")]
    pub use storage_repository::AddonStorageRepositoryTrait;
    pub mod network {
        use serde::{Deserialize, Serialize};
        use std::collections::BTreeMap;
        include!("addons/network_types.rs");
        pub async fn perform_addon_network_request(
            _: &str,
            _: &[String],
            _: AddonNetworkRequest,
        ) -> Result<AddonNetworkResponse, String> {
            panic!("Unexpected network request")
        }
    }
    #[cfg(test)]
    mod tests;
}

#[cfg(test)]
mod rnd {
    use crate::addons::{
        addon_traits::AddonServiceTrait,
        service::{verify_addon_package_sha256, AddonService},
        ExtractedAddon,
    };
    use std::{env, fs, path::PathBuf, sync::Arc};

    fn test_dir() -> PathBuf {
        PathBuf::from(env::var_os("QA_PROFILE_DIR").expect("Use run.py"))
    }
    fn bytes(zip: &str) -> Vec<u8> {
        fs::read(test_dir().join(zip)).unwrap()
    }
    fn service(folder: &str) -> AddonService {
        let dir = test_dir().join(folder);
        #[cfg(not(feature = "sqlite"))]
        let store = crate::addons::storage_repository::InMemoryAddonStorageRepository::default();
        #[cfg(feature = "sqlite")]
        let store = {
            let (pool, writer) = crate::db::setup(&dir);
            crate::persistent::AddonStorageRepository::new(pool, writer)
        };
        AddonService::new(dir, "qa", Arc::new(store))
    }
    fn check_runtime(loaded: &ExtractedAddon) {
        let manifest = &loaded.metadata;
        assert_eq!(manifest.id, env::var("QA_ID").unwrap());
        assert_eq!(manifest.version, env::var("QA_VERSION").unwrap());
        assert!(manifest.is_enabled());
        let main: Vec<_> = loaded.files.iter().filter(|f| f.is_main).collect();
        assert_eq!(main.len(), 1);
        assert_eq!(main[0].name, manifest.get_main().unwrap());
        assert!(main[0].content.as_bytes() == bytes("expected.js"));
        assert!(manifest.network.is_none());
        let contributions = manifest.contributes.as_ref().unwrap();
        assert!(contributions.routes.len() >= 13);
        assert_eq!(contributions.links["sidebar"].len(), 1);
        let mut allowed = Vec::new();
        for p in manifest.permissions.iter().flatten() {
            if !["ui", "storage", "logger", "toast", "query"].contains(&p.category.as_str()) {
                for f in &p.functions {
                    assert!(
                        f.is_declared,
                        "unexpected undeclared {}.{}",
                        p.category, f.name
                    );
                    allowed.push(format!("{}.{}", p.category, f.name));
                }
            }
        }
        allowed.sort();
        assert_eq!(allowed, ["quotes.getCandles", "quotes.getHistory"]);
    }

    #[tokio::test]
    async fn clean_install_startup_and_runtime() -> Result<(), String> {
        let host = service("fresh");
        let zip = bytes("current.zip");
        verify_addon_package_sha256(&zip, &env::var("QA_SHA256").unwrap())?;
        check_runtime(&host.extract_addon_zip(zip.clone())?);
        let manifest = host.install_addon_zip(zip, true, vec![]).await?;
        assert_eq!(manifest.source.as_deref(), Some("local"));
        drop(host);
        let host = service("fresh");
        let installed = host.list_installed_addons()?;
        assert_eq!(installed.len(), 1);
        assert!(installed[0].is_zip_addon);
        let enabled = host.get_enabled_addons_on_startup()?;
        assert_eq!(enabled.len(), 1);
        check_runtime(&enabled[0]);
        let loaded = host.load_addon_for_runtime(&manifest.id)?;
        check_runtime(&loaded);
        fs::write(
            test_dir().join("runtime.json"),
            serde_json::to_vec(&loaded).unwrap(),
        )
        .unwrap();
        Ok(())
    }

    #[tokio::test]
    async fn same_id_replacement_preserves_settings() -> Result<(), String> {
        let host = service("replacement");
        let old = host
            .install_addon_zip(bytes("fixture.zip"), true, vec![])
            .await?;
        assert_eq!(old.version, "0.2.0");
        host.set_addon_storage_item(&old.id, "qa", "keep").await?;
        assert!(host
            .load_addon_for_runtime(&old.id)?
            .files
            .iter()
            .any(|f| f.is_main));
        let new = host
            .install_addon_zip(bytes("current.zip"), true, vec![])
            .await?;
        assert_eq!(old.id, new.id);
        assert_ne!(old.version, new.version);
        assert_eq!(host.list_installed_addons()?.len(), 1);
        check_runtime(&host.load_addon_for_runtime(&new.id)?);
        assert_eq!(
            host.get_addon_storage_item(&new.id, "qa").await?.as_deref(),
            Some("keep")
        );
        Ok(())
    }

    #[tokio::test]
    async fn incompatible_and_truncated_updates_leave_previous_build_loadable() -> Result<(), String>
    {
        let host = service("rollback");
        let id = host
            .install_addon_zip(bytes("current.zip"), true, vec![])
            .await?
            .id;
        assert!(
            matches!(host.install_addon_zip(bytes("incompatible.zip"),true,vec![]).await, Err(e) if e.contains("ADDON_NEEDS_NEWER_VERSION"))
        );
        check_runtime(&host.load_addon_for_runtime(&id)?);
        assert!(host
            .install_addon_zip(bytes("current.zip")[..16].to_vec(), true, vec![])
            .await
            .is_err());
        check_runtime(&host.load_addon_for_runtime(&id)?);
        Ok(())
    }

    #[tokio::test]
    async fn disable_reenable_uninstall() -> Result<(), String> {
        let host = service("lifecycle");
        let id = host
            .install_addon_zip(bytes("current.zip"), true, vec![])
            .await?
            .id;
        host.set_addon_storage_item(&id, "qa", "keep").await?;
        host.toggle_addon(&id, false)?;
        assert!(host.get_enabled_addons_on_startup()?.is_empty());
        assert!(host.load_addon_for_runtime(&id).is_err());
        host.toggle_addon(&id, true)?;
        check_runtime(&host.load_addon_for_runtime(&id)?);
        host.uninstall_addon(&id).await?;
        assert!(host.list_installed_addons()?.is_empty());
        assert_eq!(host.get_addon_storage_item(&id, "qa").await?, None);
        Ok(())
    }

    // Same physical directory carried between two different test executables.
    // The --sqlite run also checks a preference persisted by the first
    // process. This tests the storage layer, not an Android package upgrade.
    #[tokio::test]
    async fn reload_files_across_revisions() -> Result<(), String> {
        let host = service("shared");
        if env::var("QA_INSTALL_SHARED").unwrap() == "1" {
            assert!(host.list_installed_addons()?.is_empty());
            let installed = host
                .install_addon_zip(bytes("current.zip"), true, vec![])
                .await?;
            host.set_addon_storage_item(
                &installed.id,
                "display.v1",
                r#"{"sector":"bank","sma":"on"}"#,
            )
            .await?;
        }
        #[cfg(feature = "sqlite")]
        assert_eq!(
            host.get_addon_storage_item(&env::var("QA_ID").unwrap(), "display.v1")
                .await?
                .as_deref(),
            Some(r#"{"sector":"bank","sma":"on"}"#)
        );
        let enabled = host.get_enabled_addons_on_startup()?;
        assert_eq!(enabled.len(), 1);
        check_runtime(&enabled[0]);
        Ok(())
    }
}
