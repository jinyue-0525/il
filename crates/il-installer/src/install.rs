use crate::{
    InstalledPackage,
    catalog::{Asset, Origin, Spec, VERSION},
    messages,
    runtime::npm,
    storage::{
        download, executable, extract, gunzip, make_executable, packages, read_json, run, text,
        write_json,
    },
};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{
    collections::HashMap,
    env, fs,
    path::{Path, PathBuf},
};
use tokio::process::Command;

const RUNTIME_FILE: &str = "runtime.json";
const VUE_PLUGIN: &str = "@vue/typescript-plugin";
const MODULES: &str = "node_modules";
const NODE_MANIFEST: &str = "package.json";
const NPM_OPTIONS: &[&str] = &[
    "install",
    "--global=false",
    "--ignore-scripts",
    "--no-audit",
    "--no-fund",
    "--no-bin-links",
    "--save-exact",
    "--prefix",
];
const DOTNET_OPTIONS: &[&str] = &[
    "tool",
    "install",
    "--source",
    "https://api.nuget.org/v3/index.json",
    "--tool-path",
];
const GO_OPTIONS: &[&str] = &["install", "-modcacherw"];
const SHA256: &str = "sha256:";
const EXEC: &str = "exec:";
const GITHUB: &str = "github.com/";

fn environment(spec: &Spec, runtime: Option<&Path>) -> Result<HashMap<String, String>> {
    let mut vars = HashMap::new();
    if let Some(bin) = runtime.and_then(Path::parent) {
        let path = env::var_os("PATH").unwrap_or_default();
        let entries = std::iter::once(bin.to_owned()).chain(env::split_paths(&path));
        vars.insert(
            "PATH".into(),
            env::join_paths(entries)?.to_string_lossy().into_owned(),
        );
        if spec.origin == Origin::Nuget {
            vars.insert("DOTNET_ROOT".into(), bin.display().to_string());
            vars.insert("DOTNET_CLI_TELEMETRY_OPTOUT".into(), "1".into());
            vars.insert("DOTNET_NOLOGO".into(), "1".into());
        }
    }
    Ok(vars)
}

fn binary(spec: &Spec, dir: &Path, version: &str) -> Result<PathBuf> {
    match spec.origin {
        Origin::Npm => {
            let root = dir.join(MODULES).join(&spec.name);
            let package: Value = read_json(&root.join(NODE_MANIFEST))?;
            let bin = &package["bin"];
            let file = bin
                .as_str()
                .or_else(|| bin[&spec.bin].as_str())
                .context(messages::MISSING)?;
            Ok(root.join(file))
        }
        Origin::Golang | Origin::Nuget => Ok(dir.join(executable(&spec.bin))),
        Origin::Github => {
            let bin = &spec.asset().context(messages::MISSING)?.bin;
            Ok(dir.join(bin.trim_start_matches(EXEC).replace(VERSION, version)))
        }
    }
}

pub fn installed(spec: &Spec, version: String) -> Result<Option<InstalledPackage>> {
    let path = spec.folder().join(&version);
    if !path.is_dir() {
        return Ok(None);
    }
    let receipt = path.join(RUNTIME_FILE);
    let runtime = if let Some(kind) = spec.runtime() {
        let stored = if receipt.is_file() {
            Some(read_json::<PathBuf>(&receipt)?)
        } else {
            None
        };
        let Some(runtime) = stored.filter(|p| p.is_file()).or_else(|| kind.find()) else {
            return Ok(None);
        };
        Some(runtime)
    } else {
        None
    };
    let bin = binary(spec, &path, &version)?;
    ensure!(bin.is_file(), "{} {}", messages::MISSING, bin.display());
    let env = environment(spec, runtime.as_deref())?;
    let mut command = Vec::new();
    if spec.origin == Origin::Npm {
        command.push(runtime.context(messages::MISSING)?.display().to_string());
    }
    command.push(bin.display().to_string());
    Ok(Some(InstalledPackage {
        id: spec.id.clone(),
        version,
        path,
        command,
        env,
    }))
}

async fn github(spec: &Spec, asset: &Asset, version: &str, dir: &Path) -> Result<()> {
    let repository = spec.name.trim_start_matches(GITHUB);
    let file = asset.file.replace(VERSION, version.trim_start_matches('v'));
    let (name, subdir) = file.split_once(':').unwrap_or((&file, ""));
    let archive = dir.join(name);
    let hash = if spec.version == version {
        asset.sha256.clone()
    } else {
        let url = format!("https://api.github.com/repos/{repository}/releases/tags/{version}");
        let release: Value = serde_json::from_str(&text(&url).await?)?;
        release["assets"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|a| a["name"] == name)
            .and_then(|a| a["digest"].as_str())
            .and_then(|s| s.strip_prefix(SHA256))
            .with_context(|| format!("{} {name}", messages::MISSING_HASH))?
            .to_owned()
    };
    let url = format!("https://github.com/{repository}/releases/download/{version}/{name}");
    download(&url, &archive, &hash).await?;
    let bin = binary(spec, dir, version)?;
    if name.ends_with(".gz") && !name.ends_with(".tar.gz") {
        gunzip(archive, bin.clone()).await?;
    } else {
        let dest = dir.join(subdir);
        fs::create_dir_all(&dest)?;
        extract(&archive, &dest, 0).await?;
    }
    make_executable(&bin)
}

pub async fn install(spec: &Spec, version: &str, dir: &Path, runtime: Option<&Path>) -> Result<()> {
    if let Some(path) = runtime
        && spec.origin != Origin::Npm
    {
        write_json(&dir.join(RUNTIME_FILE), path)?;
    }
    if let Some(asset) = spec.asset() {
        return github(spec, asset, version, dir).await;
    }
    let tool = runtime.context(messages::MISSING)?;
    let mut command = Command::new(tool);
    command.current_dir(dir).envs(environment(spec, runtime)?);
    let package = format!("{}@{version}", spec.name);
    match spec.origin {
        Origin::Npm => {
            command
                .arg(npm(tool).await?)
                .args(NPM_OPTIONS)
                .arg(dir)
                .arg(package);
            for extra in &spec.extras {
                if extra == VUE_PLUGIN {
                    command.arg(format!("{extra}@{version}"));
                } else {
                    command.arg(extra);
                }
            }
        }
        Origin::Golang => {
            command
                .args(GO_OPTIONS)
                .arg(package)
                .env("GOBIN", dir)
                .env("GOPATH", packages().join("go"))
                .env("GOWORK", "off")
                .env("GOSUMDB", "sum.golang.org");
        }
        Origin::Nuget => {
            command
                .args(DOTNET_OPTIONS)
                .arg(dir)
                .arg("--version")
                .arg(version)
                .arg(&spec.name);
        }
        Origin::Github => anyhow::bail!("{} {}", messages::MISSING, spec.id),
    }
    run(&mut command).await?;
    ensure!(
        binary(spec, dir, version)?.is_file(),
        "{} {}",
        messages::MISSING,
        spec.bin
    );
    Ok(())
}
