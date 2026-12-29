// Test-only adapter. One JSON request per process. No network or broker commands.
use addons::{addon_traits::AddonServiceTrait, service::AddonService};
use serde::Deserialize;
use std::{env, fs, io, path::PathBuf, sync::Arc};

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Command {
    ExtractAddonZip,
    InstallAddonZip,
    ListInstalledAddons,
    LoadAddonForRuntime,
    GetAddonStorageItem,
    SetAddonStorageItem,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Params {
    bytes: Option<Vec<u8>>,
    enable_after_install: Option<bool>,
    approved_network_hosts: Option<Vec<String>>,
    addon_id: Option<String>,
    key: Option<String>,
    value: Option<String>,
}

#[derive(Deserialize)]
struct Request {
    cmd: Command,
    p: Option<Params>,
}

fn profile() -> Result<PathBuf, Box<dyn std::error::Error>> {
    let dir = PathBuf::from(env::var_os("QA_PROFILE_DIR").ok_or("Missing QA_PROFILE_DIR")?);
    if !dir.is_dir() || dir.is_symlink() {
        return Err("Supply a dedicated temporary test directory".into());
    }
    let marker = dir.join(".terminal-analytics-qa");
    if !marker.is_file() {
        if fs::read_dir(&dir)?.next().is_some() {
            return Err("A new test profile must be empty".into());
        }
        fs::File::create_new(marker)?;
    }
    Ok(dir)
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let req: Request = serde_json::from_reader(io::stdin().lock())?;
    let p = req.p.unwrap_or_default();
    if p.approved_network_hosts
        .is_some_and(|hosts| !hosts.is_empty())
    {
        return Err("No network approvals in an offline test".into());
    }
    let dir = profile()?;
    let (pool, writer) = db::setup(&dir);
    let store = persistent::AddonStorageRepository::new(pool, writer);
    let service = AddonService::new(dir, "qa", Arc::new(store));
    let id = || p.addon_id.as_deref().ok_or("Missing addonId");
    let key = || p.key.as_deref().ok_or("Missing key");
    let result = match req.cmd {
        Command::ExtractAddonZip => {
            serde_json::to_value(service.extract_addon_zip(p.bytes.ok_or("Missing bytes")?)?)?
        }
        Command::InstallAddonZip => serde_json::to_value(
            service
                .install_addon_zip(
                    p.bytes.ok_or("Missing bytes")?,
                    p.enable_after_install.unwrap_or(true),
                    vec![],
                )
                .await?,
        )?,
        Command::ListInstalledAddons => serde_json::to_value(service.list_installed_addons()?)?,
        Command::LoadAddonForRuntime => {
            serde_json::to_value(service.load_addon_for_runtime(id()?)?)?
        }
        Command::GetAddonStorageItem => {
            serde_json::to_value(service.get_addon_storage_item(id()?, key()?).await?)?
        }
        Command::SetAddonStorageItem => {
            service
                .set_addon_storage_item(id()?, key()?, p.value.as_deref().ok_or("Missing value")?)
                .await?;
            serde_json::Value::Null
        }
    };
    serde_json::to_writer(io::stdout().lock(), &result)?;
    Ok(())
}
