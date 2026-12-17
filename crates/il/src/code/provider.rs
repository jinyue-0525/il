use super::{
    config::{Config, GRADLE, POM, Server, TS, VUE, VUE_LANG},
    files::Project,
};
use crate::{
    daemon::Progress,
    messages as msg,
    workspace::{portable, uri},
};
use anyhow::{Context, Result, ensure};
use il_installer::{self as install, IDEA, InstalledPackage, JAVA, KOTLIN};
use il_lsp::{Launch, Session};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

const JAVA_HOME: &str = "JAVA_HOME";
const PROJECT_JDK: &str = "IL_JAVA_HOME";
const JAVA_BIN: &str = if cfg!(windows) {
    "bin/java.exe"
} else {
    "bin/java"
};
const JDT_CONFIG: &str = if cfg!(windows) {
    "config_win"
} else {
    "config_mac"
};
const PLUGIN: &str = "@vue/typescript-plugin";
const CACHE: &str = "${cache}";
const JDT_VM: &[&str] = &[
    "-Declipse.application=org.eclipse.jdt.ls.core.id1",
    "-Declipse.product=org.eclipse.jdt.ls.core.product",
    "-Dosgi.bundles.defaultStartLevel=4",
    "-Dosgi.checkConfiguration=true",
    "-Dosgi.sharedConfiguration.area.readOnly=true",
    "-Dosgi.configuration.cascaded=true",
    "-Djdk.xml.maxGeneralEntitySizeLimit=0",
    "-Djdk.xml.totalEntitySizeLimit=0",
    "-Djava.import.generatesMetadataFilesAtProjectRoot=false",
    "-Xms128m",
    "-Xmx2g",
    "--add-modules=ALL-SYSTEM",
    "--add-opens=java.base/java.util=ALL-UNNAMED",
    "--add-opens=java.base/java.lang=ALL-UNNAMED",
];

#[derive(Default, Deserialize)]
struct Maven {
    #[serde(default)]
    properties: Properties,
}
#[derive(Deserialize, Default)]
struct Properties {
    #[serde(rename = "java.version")]
    java: Option<String>,
    #[serde(rename = "maven.compiler.release")]
    release: Option<String>,
    #[serde(rename = "maven.compiler.target")]
    target: Option<String>,
}
fn jdk(root: &Path) -> Result<PathBuf> {
    if let Some(home) = env::var_os(PROJECT_JDK) {
        return Ok(home.into());
    }
    let pom = root.join(POM);
    let mut requested = None;
    if pom.exists() {
        let model: Maven = quick_xml::de::from_str(&fs::read_to_string(pom)?)?;
        let p = model.properties;
        requested = p
            .java
            .or(p.release)
            .or(p.target)
            .filter(|v| !v.contains('$'));
    }
    if let Some(version) = &requested {
        if cfg!(windows) {
            if let Some(dir) = env::var_os(format!("JAVA_HOME_{version}_X64")) {
                return Ok(dir.into());
            }
        } else {
            let result = Command::new("/usr/libexec/java_home")
                .args(["-v", version])
                .output()?;
            if result.status.success() {
                return Ok(String::from_utf8(result.stdout)?.trim().into());
            }
        }
    }
    Ok(env::var_os(JAVA_HOME)
        .map(PathBuf::from)
        .unwrap_or_else(install::runtime_jdk))
}
fn merge(mut defaults: Value, custom: &Value) -> Value {
    if let (Some(map), Some(values)) = (defaults.as_object_mut(), custom.as_object()) {
        map.extend(values.clone())
    }
    defaults
}
fn java(launch: &mut Launch, package: Option<&InstalledPackage>, cache: &Path) -> Result<()> {
    let sdk = jdk(&launch.root)?;
    let release = fs::read_to_string(sdk.join("release"))?;
    let version = release
        .lines()
        .find_map(|s| s.strip_prefix("JAVA_VERSION=\""))
        .and_then(|v| v.split(['.', '"']).next())
        .context(msg::NO_JDK)?;
    let runtime = install::runtime_jdk();
    if let Some(pkg) = package {
        let launcher = fs::read_dir(pkg.path.join("plugins"))?
            .filter_map(Result::ok)
            .find(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("org.eclipse.equinox.launcher_")
            })
            .context(msg::MISSING_COMMAND)?;
        launch.command = vec![runtime.join(JAVA_BIN).display().to_string()];
        launch.command.extend(JDT_VM.iter().map(|s| s.to_string()));
        launch.command.extend([
            format!("-javaagent:{}", install::lombok().display()),
            format!(
                "-Dosgi.sharedConfiguration.area={}",
                uri(&pkg.path.join(JDT_CONFIG))?
            ),
            "-jar".into(),
            launcher.path().display().to_string(),
        ]);
    }
    launch.command.extend([
        "-configuration".into(),
        cache.join("config").display().to_string(),
        "-data".into(),
        cache.join("workspace").display().to_string(),
    ]);
    launch
        .env
        .insert(JAVA_HOME.into(), runtime.display().to_string());
    let offline = env::var("IL_MAVEN_OFFLINE").is_ok_and(|s| s == "1");
    let java = merge(
        json!({
           "autobuild":{"enabled":false},"symbols":{"includeSourceMethodDeclarations":true},
           "configuration":{"runtimes":[{"name":format!("JavaSE-{version}"),"path":sdk,"default":true}],"updateBuildConfiguration":"automatic"},
           "import":{"gradle":{"java":{"home":sdk}},"maven":{"offline":{"enabled":offline}}},
           "project":{"importOnFirstTimeStartup":"automatic"},"references":{"includeDecompiledSources":false},
           "contentProvider":{"preferred":["fernflower"]},"maven":{"downloadSources":false}
        }),
        &launch.settings["java"],
    );
    launch.settings = json!({"java":java});
    launch.initialization_options = merge(
        json!({"workspaceFolders":[uri(&launch.root)?],"extendedClientCapabilities":{"classFileContentsSupport":true},"settings":launch.settings}),
        &launch.initialization_options,
    );
    Ok(())
}
fn idea(launch: &mut Launch, cache: &Path) -> Result<()> {
    let sdk = jdk(&launch.root)?;
    let router = install::idea_bundle().join(if cfg!(windows) {
        "bin/lsp-router.exe"
    } else {
        "bin/lsp-router"
    });
    let root_uri = uri(&launch.root)?;
    let gradle = GRADLE.iter().any(|f| launch.root.join(f).exists());
    if router.exists() {
        launch.command.splice(
            0..0,
            [router.display().to_string(), "--server-launcher".into()],
        );
        launch.command.extend([
            "--workspace-id".into(),
            launch.root.display().to_string(),
            "--idle-timeout=15s".into(),
        ]);
    } else {
        launch.command.push("--stdio".into())
    }
    launch.command.extend([
        "--system-path".into(),
        cache.join("system").display().to_string(),
        "--data-sharing=none".into(),
        "--eula".into(),
        fs::read_to_string(install::idea_receipt())?.trim().into(),
    ]);
    launch
        .env
        .insert("INTELLIJ_LSP_PORT_DIR".into(), cache.display().to_string());
    launch
        .env
        .insert(JAVA_HOME.into(), sdk.display().to_string());
    launch.capabilities = json!({"experimental":{"licensingUi":true}});
    launch.settings = json!({"intellij":{"trace":{"server":"off"},"dataSharing":"none","jdkForSymbolResolution":sdk,"projects":[]}});
    launch.initialization_options = json!({"defaultSdk":sdk,"defaultJdk":sdk,"projects":[],"indexDir":cache.join("index"),
 "disableRocksDBWriteAheadLog":false,"buildTools":{(root_uri):if gradle{"gradle"}else{"maven"}}});
    Ok(())
}
async fn package(server: &Server, progress: &Progress) -> Result<Option<InstalledPackage>> {
    let Some(id) = server.package.as_deref() else {
        return Ok(None);
    };
    let version = server.version.as_deref();
    if let Some(found) = install::get_package(id, version)? {
        return Ok(Some(found));
    }
    if id == IDEA {
        anyhow::bail!(msg::NO_CONSENT)
    }
    if server.automatic() {
        let _ = progress.send(format!("{} {id}", msg::INSTALLING));
    }
    Ok(Some(
        install::ensure_package(id, version, server.automatic()).await?,
    ))
}
pub async fn launch(
    p: &Project,
    cfg: &Config,
    dir: &Path,
    progress: &Progress,
    peer: Option<Session>,
) -> Result<(Launch, String)> {
    let s = &p.server;
    let pkg = package(s, progress).await?;
    let mut launch = Launch {
        id: s.id.clone(),
        root: p.root.clone(),
        command: s.command.clone(),
        languages: s.languages.clone(),
        filenames: s.filenames.clone(),
        settings: s.settings.clone(),
        initialization_options: s.initialization_options.clone(),
        ready_progress: s.ready_progress.clone(),
        ready_document: s.ready_document.clone(),
        diagnostics: s.diagnostics.clone(),
        exclude_methods: s.exclude_methods.clone(),
        files: p.files.iter().cloned().collect(),
        peer,
        ..Default::default()
    };
    if let Some(pkg) = &pkg {
        launch.command.splice(..1, pkg.command.iter().cloned());
        launch.env.clone_from(&pkg.env);
        if s.id == VUE || s.id == TS && p.languages.contains_key(VUE_LANG) {
            il_lsp::check_plugins(&p.root)?;
        }
    }
    ensure!(!launch.command.is_empty(), "{}", msg::MISSING_COMMAND);
    match s.id.as_str() {
        JAVA => java(&mut launch, pkg.as_ref(), dir)?,
        KOTLIN => {
            launch
                .env
                .insert(JAVA_HOME.into(), jdk(&p.root)?.display().to_string());
            launch.initialization_options =
                merge(json!({"agentSockets":false}), &s.initialization_options);
            #[cfg(windows)]
            if !p.root.as_os_str().is_ascii() {
                let alias = dir.join("project");
                if !alias.exists() {
                    junction::create(&p.root, &alias)?
                }
                launch.workspace_root = Some(alias);
            }
        }
        IDEA => idea(&mut launch, dir)?,
        TS => {
            let mut ts = merge(
                json!({"useSyntaxServer":"never"}),
                &s.initialization_options["tsserver"],
            );
            if let Some(pkg) = &pkg {
                ts["path"] = json!(pkg.path.join("node_modules/typescript/lib"))
            }
            let mut options = merge(
                json!({"disableAutomaticTypingAcquisition":true}),
                &s.initialization_options,
            );
            options["tsserver"] = ts;
            if p.languages.contains_key(VUE_LANG)
                && let Some(vue) = cfg.server(VUE)
                && let Some(pkg) = package(vue, progress).await?
            {
                let mut plugins = options["plugins"]
                    .take()
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                if !plugins.iter().any(|p| p["name"] == PLUGIN) {
                    plugins.push(json!({"name":PLUGIN,"location":pkg.path,"languages":[VUE_LANG]}))
                }
                options["plugins"] = Value::Array(plugins);
            }
            launch.initialization_options = options;
        }
        _ => {}
    }
    launch.env.extend(
        s.env
            .iter()
            .map(|(k, v)| (k.clone(), v.replace(CACHE, &portable(dir)))),
    );
    Ok((
        launch,
        pkg.map_or_else(
            || s.version.clone().unwrap_or_else(|| msg::LOCAL.into()),
            |p| p.version,
        ),
    ))
}
