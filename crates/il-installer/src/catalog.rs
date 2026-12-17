use crate::{
    messages,
    runtime::Runtime,
    storage::{download, extract, lock, packages, platform, read_json, text, write_json},
};
use anyhow::{Context, Result, ensure};
use semver::Version;
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::PathBuf,
    sync::LazyLock,
};
use tempfile::tempdir_in;

const REGISTRY: &str = "https://github.com/mason-org/mason-registry/releases/latest/download/";
const MASON: &str = "mason";
const ARCHIVE: &str = "registry.json.zip";
const FILE: &str = "registry.json";
const TARGET: &str = platform("darwin_arm64", "darwin_x64", "win_x64");
const ASSET_BIN: &str = "{{source.asset.bin}}";
const VSCODE: &str = "vscode-langservers-extracted";
const RUST_ANALYZER: &str = "rust-analyzer";
const DATE_PARTS: [usize; 3] = [4, 2, 2];
pub const VERSION: &str = "{{version}}";

#[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    Npm,
    Golang,
    Nuget,
    Github,
}

#[derive(Deserialize)]
pub struct Asset {
    target: Vec<String>,
    pub file: String,
    pub bin: String,
    pub sha256: String,
}

#[derive(Deserialize)]
pub struct Spec {
    #[serde(skip)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub bin: String,
    pub origin: Origin,
    pub version: String,
    #[serde(default)]
    pub extras: Vec<String>,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

type Catalog = BTreeMap<String, Spec>;

// Filtered Mason release 2026-12-17-bitter-jackal. Only these source identities and assets are executable.
static CATALOG: LazyLock<serde_json::Result<Catalog>> = LazyLock::new(|| {
    let mut specs: Catalog = serde_json::from_str(include_str!("catalog.json"))?;
    for (id, spec) in &mut specs {
        spec.id.clone_from(id);
        if spec.bin.is_empty() {
            spec.bin.clone_from(id);
        }
        if spec.name.is_empty() {
            spec.name.clone_from(id);
        }
    }
    Ok(specs)
});

pub fn get(id: &str) -> Result<&'static Spec> {
    CATALOG
        .as_ref()?
        .get(id)
        .with_context(|| format!("{} {id}", messages::UNKNOWN))
}

impl Spec {
    pub fn namespace(&self) -> &str {
        if self.name == VSCODE {
            VSCODE
        } else {
            &self.id
        }
    }
    pub fn folder(&self) -> PathBuf {
        packages().join(self.namespace())
    }
    pub fn receipt(&self) -> PathBuf {
        self.folder().join(format!("{}.json", self.id))
    }
    pub fn asset(&self) -> Option<&Asset> {
        self.assets
            .iter()
            .find(|a| a.target.iter().any(|t| t == TARGET))
    }
    pub fn runtime(&self) -> Option<Runtime> {
        match self.origin {
            Origin::Npm => Some(Runtime::Node),
            Origin::Nuget => Some(Runtime::Dotnet),
            Origin::Golang if self.asset().is_none() => Some(Runtime::Go),
            Origin::Github if self.id == RUST_ANALYZER => Some(Runtime::Rust),
            _ => None,
        }
    }
    pub fn select(&self, requested: Option<&str>) -> Result<String> {
        let cache = packages().join(MASON).join(FILE);
        let version = match requested {
            Some(v) => v.to_owned(),
            None if !self.pinned && cache.is_file() => {
                read_json::<HashMap<String, String>>(&cache)?
                    .remove(&self.id)
                    .unwrap_or_else(|| self.version.clone())
            }
            None => self.version.clone(),
        };
        let bare = version.strip_prefix('v').unwrap_or(&version);
        let dated = self.id == RUST_ANALYZER
            && version.split('-').map(str::len).eq(DATE_PARTS)
            && version.bytes().all(|c| c.is_ascii_digit() || c == b'-');
        ensure!(
            dated || Version::parse(bare).is_ok(),
            "{} {version}",
            messages::VERSION
        );
        Ok(if self.origin == Origin::Golang {
            format!("v{bare}")
        } else {
            version
        })
    }
    fn convert(&self, item: &Value) -> Result<String> {
        let origin = match self.origin {
            Origin::Npm => "npm",
            Origin::Golang => "golang",
            Origin::Nuget => "nuget",
            Origin::Github => "github",
        };
        let prefix = format!("pkg:{origin}/{}@", self.name.replace('@', "%40"));
        let source = &item["source"];
        let version = source["id"]
            .as_str()
            .and_then(|v| v.strip_prefix(&prefix))
            .with_context(|| format!("{} {}", messages::REGISTRY, self.id))?;
        let bin = &item["bin"][&self.bin];
        let valid = if self.origin == Origin::Github {
            let expected = self.asset().context(messages::REGISTRY)?;
            bin == ASSET_BIN
                && source["asset"].as_array().is_some_and(|assets| {
                    assets.iter().any(|asset| {
                        let target = &asset["target"];
                        let matches = target == TARGET
                            || target
                                .as_array()
                                .is_some_and(|v| v.iter().any(|t| t == TARGET));
                        matches && asset["file"] == expected.file && asset["bin"] == expected.bin
                    })
                })
        } else {
            let extras = source["extra_packages"].as_array().into_iter().flatten();
            bin == &format!("{origin}:{}", self.bin) && extras.eq(self.extras.iter())
        };
        ensure!(valid, "{} {}", messages::REGISTRY, self.id);
        if self.pinned {
            Ok(self.version.clone())
        } else {
            self.select(Some(version))
        }
    }
}

pub async fn update_registry() -> Result<Vec<String>> {
    let _guard = lock(MASON).await?;
    let dir = packages().join(MASON);
    fs::create_dir_all(&dir)?;
    let temp = tempdir_in(&dir)?;
    let checksums = text(&format!("{REGISTRY}checksums.txt")).await?;
    let hash = checksums
        .lines()
        .filter_map(|line| line.split_once("  "))
        .find_map(|(hash, file)| (file == ARCHIVE).then_some(hash))
        .context(messages::MISSING_HASH)?;
    let archive = temp.path().join(ARCHIVE);
    download(&format!("{REGISTRY}{ARCHIVE}"), &archive, hash).await?;
    extract(&archive, temp.path(), 0).await?;
    let entries: Vec<Value> = read_json(&temp.path().join(FILE))?;
    let mut versions = BTreeMap::new();
    for (id, spec) in CATALOG.as_ref()? {
        let item = entries
            .iter()
            .find(|e| e["name"] == *id)
            .with_context(|| format!("{} {id}", messages::REGISTRY))?;
        versions.insert(id, spec.convert(item)?);
    }
    write_json(&dir.join(FILE), &versions)?;
    Ok(versions
        .into_iter()
        .map(|(id, version)| format!("{id}@{version}"))
        .collect())
}
