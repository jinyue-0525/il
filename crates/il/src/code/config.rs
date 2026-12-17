use crate::{
    messages as msg,
    workspace::{GIT, config_path},
};
use anyhow::{Context, Result};
use globset::{Glob, GlobSet, GlobSetBuilder};
use il_installer::{IDEA, JAVA, KOTLIN};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::Path,
    sync::Arc,
    time::Duration,
};

pub const TS: &str = "typescript-language-server";
pub const VUE: &str = "vue-language-server";
pub const JAVA_LANG: &str = "java";
pub const KOTLIN_LANG: &str = "kotlin";
pub const VUE_LANG: &str = "vue";
pub const CARGO: &str = "Cargo.toml";
pub const POM: &str = "pom.xml";
pub const PACKAGE: &str = "package.json";
pub const GRADLE: [&str; 2] = ["settings.gradle", "settings.gradle.kts"];
pub const BUILDS: [&str; 4] = [
    "build.gradle",
    "build.gradle.kts",
    "gradle.properties",
    "libs.versions.toml",
];
const IDLE: u64 = 900;

#[derive(Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Server {
    pub id: String,
    pub package: Option<String>,
    pub version: Option<String>,
    pub languages: HashMap<String, String>,
    #[serde(default)]
    pub filenames: HashMap<String, String>,
    pub markers: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub workspace_markers: Vec<String>,
    pub command: Vec<String>,
    #[serde(default)]
    pub initialization_options: Value,
    #[serde(default)]
    pub settings: Value,
    #[serde(default)]
    pub env: HashMap<String, String>,
    pub auto_install: Option<bool>,
    pub ready_progress: Option<String>,
    pub ready_document: Option<String>,
    pub diagnostics: Option<String>,
    #[serde(default)]
    pub document_fallback: bool,
    #[serde(default)]
    pub auxiliary: bool,
    #[serde(default)]
    pub exclude_methods: Vec<String>,
    #[serde(skip)]
    pub roots: GlobSet,
}
impl Server {
    pub fn lang(&self, path: &Path) -> Option<&str> {
        self.filenames
            .get(path.file_name()?.to_str()?)
            .or_else(|| self.languages.get(path.extension()?.to_str()?))
            .map(String::as_str)
    }
    pub fn jvm(&self) -> bool {
        self.languages
            .values()
            .all(|s| matches!(s.as_str(), JAVA_LANG | KOTLIN_LANG))
    }
    /// il parses these sources itself and finds their declarations without the server.
    pub fn parsed(&self) -> bool {
        self.jvm() || matches!(self.id.as_str(), TS | VUE)
    }
    pub fn automatic(&self) -> bool {
        self.auto_install.unwrap_or(true)
    }
    pub fn primary(&self) -> bool {
        !self.auxiliary && self.id != VUE
    }
    pub fn build(&self, path: &Path) -> bool {
        !self.auxiliary
            && path
                .file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|n| self.roots.is_match(n) || self.jvm() && BUILDS.contains(&n))
    }
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Settings {
    servers: Vec<Value>,
    disabled: HashSet<String>,
    auto_install: Option<bool>,
    idle_seconds: Option<u64>,
    jetbrains: bool,
}
pub struct Config {
    pub servers: Vec<Arc<Server>>,
    pub idle: Duration,
}
impl Config {
    pub fn read() -> Result<Self> {
        let path = config_path()?;
        let user: Settings = if path.exists() {
            serde_json::from_slice(&fs::read(path)?)?
        } else {
            Settings::default()
        };
        let mut records: Vec<Value> = serde_json::from_str(include_str!("../../languages.json"))?;
        if user.jetbrains {
            let mut idea = records[0].clone();
            idea["id"] = json!(IDEA);
            idea["package"] = json!(IDEA);
            idea["languages"]["kt"] = json!(KOTLIN_LANG);
            idea["command"] = json!([IDEA]);
            records.retain(|s| s["id"] != JAVA && s["id"] != KOTLIN);
            records.push(idea);
        }
        for custom in user.servers {
            let id = custom["id"].as_str().context(msg::MISSING_COMMAND)?;
            if !user.jetbrains && id == IDEA || user.jetbrains && matches!(id, JAVA | KOTLIN) {
                continue;
            }
            if let Some(value) = records.iter_mut().find(|s| s["id"] == id) {
                if custom.get("command").is_some() && custom.get("package").is_none() {
                    value["package"] = Value::Null
                }
                value
                    .as_object_mut()
                    .context(msg::MISSING_COMMAND)?
                    .extend(custom.as_object().context(msg::MISSING_COMMAND)?.clone());
            } else {
                records.push(custom)
            }
        }
        let mut servers = vec![];
        for record in records {
            let mut server: Server = serde_json::from_value(record)?;
            if user.disabled.contains(&server.id) {
                continue;
            }
            if server.id == TS && user.disabled.contains(VUE) {
                server.languages.remove(VUE_LANG);
            }
            server.auto_install = server.auto_install.or(user.auto_install);
            let mut patterns = GlobSetBuilder::new();
            for pattern in &server.markers {
                patterns.add(Glob::new(pattern)?);
            }
            server.roots = patterns.build()?;
            servers.push(Arc::new(server));
        }
        Ok(Self {
            servers,
            idle: Duration::from_secs(user.idle_seconds.unwrap_or(IDLE)),
        })
    }
    pub fn server(&self, id: &str) -> Option<&Arc<Server>> {
        self.servers.iter().find(|s| s.id == id)
    }
}
pub fn nearest(cwd: &Path) -> Result<Option<&Path>> {
    let cfg = Config::read()?;
    for dir in cwd.ancestors().filter(|p| p.parent().is_some()) {
        if cfg
            .servers
            .iter()
            .any(|s| s.markers.iter().any(|m| m != GIT && dir.join(m).is_file()))
        {
            return Ok(Some(dir));
        }
    }
    Ok(None)
}
