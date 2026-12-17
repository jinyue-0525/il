mod catalog;
mod install;
mod jvm;
mod messages;
mod runtime;
mod storage;

use anyhow::{Context, Result, ensure};
pub use catalog::update_registry;
pub use jvm::{
    IDEA, IDEA_VERSION, JAVA, JAVA_VERSION, KOTLIN, KOTLIN_VERSION, LOMBOK_VERSION, idea_bundle,
    idea_receipt, install_idea, lombok, managed_jdk, runtime_jdk,
};
use serde::Serialize;
use std::{collections::HashMap, fs, path::PathBuf};
pub use storage::{data_directory, packages};
use storage::{lock, read_json, stage, write_json};
use tokio::task::spawn_blocking;

#[derive(Debug, Clone, Serialize)]
pub struct InstalledPackage {
    pub id: String,
    pub version: String,
    pub path: PathBuf,
    pub command: Vec<String>,
    pub env: HashMap<String, String>,
}

pub fn get_package(id: &str, version: Option<&str>) -> Result<Option<InstalledPackage>> {
    if matches!(id, JAVA | KOTLIN | IDEA) {
        let pkg = jvm::package(id, version)?;
        return Ok(jvm::installed(&pkg)?.then_some(pkg));
    }
    let spec = catalog::get(id)?;
    let file = spec.receipt();
    if !file.is_file() {
        return Ok(None);
    }
    let selected = match version {
        Some(v) => spec.select(Some(v))?,
        None => spec.select(Some(&read_json::<String>(&file)?))?,
    };
    install::installed(spec, selected)
}

async fn activate(id: &str, version: Option<&str>, update: bool) -> Result<InstalledPackage> {
    if matches!(id, JAVA | KOTLIN | IDEA) {
        let pkg = jvm::package(id, version)?;
        jvm::ensure(&pkg).await?;
        return Ok(pkg);
    }
    let spec = catalog::get(id)?;
    if update && version.is_none() && !spec.pinned {
        update_registry().await?;
    }
    let selected = spec.select(version)?;
    let _guard = lock(spec.namespace()).await?;
    let runtime = match spec.runtime() {
        Some(kind) => Some(kind.ensure().await?),
        None => None,
    };
    stage(&spec.folder().join(&selected), async |dir| {
        install::install(spec, &selected, dir, runtime.as_deref()).await
    })
    .await?;
    let package = install::installed(spec, selected)?.context(messages::INSTALL_FAILED)?;
    write_json(&spec.receipt(), &package.version)?;
    Ok(package)
}

pub async fn ensure_package(
    id: &str,
    version: Option<&str>,
    auto_install: bool,
) -> Result<InstalledPackage> {
    if let Some(pkg) = get_package(id, version)? {
        return Ok(pkg);
    }
    ensure!(auto_install, "{} {id}", messages::DISABLED);
    activate(id, version, false).await
}

pub async fn update_package(id: &str, version: Option<&str>) -> Result<InstalledPackage> {
    activate(id, version, true).await
}

pub async fn remove_package(id: &str) -> Result<()> {
    ensure!(id != IDEA, messages::IDEA_MANUAL);
    let (dir, namespace, receipt) = if matches!(id, JAVA | KOTLIN) {
        (jvm::package(id, None)?.path, id, None)
    } else {
        let spec = catalog::get(id)?;
        (spec.folder(), spec.namespace(), Some(spec.receipt()))
    };
    let _guard = lock(namespace).await?;
    if !dir.exists() {
        return Ok(());
    }
    if let Some(receipt) = receipt {
        if receipt.is_file() {
            fs::remove_file(receipt)?;
        }
        for entry in fs::read_dir(&dir)? {
            if entry?.path().extension().is_some_and(|ext| ext == "json") {
                return Ok(());
            }
        }
    }
    spawn_blocking(move || fs::remove_dir_all(dir)).await??;
    Ok(())
}
