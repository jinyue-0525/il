use crate::{
    Session, Unsupported,
    documents::{key, uri},
    messages,
    protocol::TYPESCRIPT,
};
use anyhow::{Context, Result, bail};
use lsp_types::request::{ExecuteCommand, Request};
use oxc_resolver::{ResolveOptions, Resolver, TsconfigDiscovery};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use url::Url;

pub const REQUEST: &str = "tsserver/request";
const RESPONSE: &str = "tsserver/response";
const TSSERVER: &str = "typescript.tsserverRequest";
const REFERENCES: &str = "fileReferences";
const CONFIGS: [&str; 2] = ["tsconfig.json", "jsconfig.json"];
const SOURCE: &str = "src";
const DECLARATION_SUFFIX: &str = ".d.ts";
const DIAGNOSTICS: &[&str] = &[
    "syntacticDiagnosticsSync",
    "semanticDiagnosticsSync",
    "suggestionDiagnosticsSync",
];

fn has_config(dir: &Path) -> bool {
    CONFIGS.iter().any(|name| dir.join(name).is_file())
}

fn check_plugins(root: &Path) -> Result<()> {
    let resolver = Resolver::new(ResolveOptions {
        tsconfig: Some(TsconfigDiscovery::Auto),
        ..Default::default()
    });
    let mut seen = HashSet::new();
    for file in root
        .ancestors()
        .flat_map(|dir| CONFIGS.map(|name| dir.join(name)))
        .filter(|path| path.is_file())
    {
        let mut pending = vec![resolver.resolve_tsconfig(file)?];
        while let Some(config) = pending.pop() {
            if !seen.insert(config.path.clone()) {
                continue;
            }
            // Vue evaluates every inherited plugin list while merging, even if the child clears it.
            for path in std::iter::once(&config.path).chain(config.extended_paths()) {
                let mut bytes = std::fs::read(path)?;
                json_strip_comments::strip_slice(&mut bytes)?;
                let value: Value =
                    serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))
                        .with_context(|| path.display().to_string())?;
                if value["vueCompilerOptions"]["plugins"]
                    .as_array()
                    .is_some_and(|plugins| !plugins.is_empty())
                {
                    bail!("{} {}", messages::PLUGIN_BLOCKED, path.display());
                }
            }
            pending.extend(config.references_resolved.iter().cloned());
        }
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Category {
    Error,
    Warning,
    Suggestion,
    Message,
}

#[derive(Deserialize)]
struct Diagnostic {
    start: Point,
    end: Point,
    category: Category,
    code: u32,
    text: String,
}

fn file_arg(document: &str) -> Result<Value> {
    let file = Url::parse(document)?
        .to_file_path()
        .map_err(|_| anyhow::anyhow!(messages::INVALID_FILE))?;
    Ok(json!({"file":file.to_string_lossy().replace('\\', "/")}))
}
#[derive(Deserialize)]
struct Point {
    line: u32,
    offset: u32,
}

impl Point {
    fn position(self) -> lsp_types::Position {
        lsp_types::Position::new(self.line - 1, self.offset - 1)
    }
}

#[derive(Deserialize)]
struct Reference {
    file: PathBuf,
    start: Point,
    end: Point,
}

#[derive(Deserialize)]
struct References {
    refs: Vec<Reference>,
}

impl Session {
    pub(crate) async fn open_typescript(&self, files: &[PathBuf]) -> Result<()> {
        let root = &self.0.launch.root;
        let dirs = files
            .iter()
            .flat_map(|file| file.ancestors().skip(1).take_while(|d| d.starts_with(root)))
            .collect::<BTreeSet<_>>();
        self.0
            .configs
            .write()
            .extend(dirs.into_iter().filter(|dir| has_config(dir)).map(key));
        let (configured, inferred): (Vec<_>, Vec<_>) = files
            .iter()
            .partition(|file| self.typescript_project(file).is_some());
        // Inferred projects only know open files and their dependencies.
        for file in &inferred {
            self.open(&uri(file)?).await?;
        }
        // Separate projects are loaded by the queries that need them.
        if self.has_typescript_projects() && !has_config(root) {
            return Ok(());
        }
        let source = root.join(SOURCE);
        let main = configured.iter().find(|file| {
            file.starts_with(&source) && !file.to_string_lossy().ends_with(DECLARATION_SUFFIX)
        });
        if let Some(file) = main.or(configured.first()) {
            self.open(&uri(file)?).await?;
        }
        Ok(())
    }

    fn typescript_project(&self, file: &Path) -> Option<PathBuf> {
        let configs = self.0.configs.read();
        key(file)
            .ancestors()
            .skip(1)
            .find(|dir| configs.contains(*dir))
            .map(Path::to_owned)
    }

    /// Files by TypeScript project, limited to projects tsserver has not loaded and cannot search.
    pub fn unloaded_projects(&self, files: &BTreeSet<PathBuf>) -> BTreeMap<PathBuf, Vec<PathBuf>> {
        let mut projects = BTreeMap::<_, Vec<_>>::new();
        if self.0.configs.read().len() < 2 {
            return projects;
        }
        let loaded = self
            .0
            .documents
            .lock()
            .keys()
            .filter_map(|file| self.typescript_project(file))
            .collect::<HashSet<_>>();
        for file in files {
            if let Some(dir) = self.typescript_project(file)
                && !loaded.contains(&dir)
            {
                projects.entry(dir).or_default().push(file.clone());
            }
        }
        projects
    }

    pub fn same_typescript_project(&self, a: &Path, b: &Path) -> bool {
        self.typescript_project(a) == self.typescript_project(b)
    }

    /// tsserver rejects workspace queries until a file is open.
    pub fn has_documents(&self) -> bool {
        !self.0.documents.lock().is_empty()
    }

    pub fn has_typescript_projects(&self) -> bool {
        self.0.configs.read().len() > 1
    }

    // Every opened file may make the Vue plugin evaluate another configuration.
    pub(crate) fn vet(&self, file: &Path) -> Result<()> {
        let dir = file.parent().context(messages::INVALID_FILE)?;
        if !self.0.vetted.lock().contains(dir) {
            check_plugins(dir)?;
            self.0.vetted.lock().insert(dir.into());
        }
        Ok(())
    }

    pub(crate) fn has_tsserver(&self) -> bool {
        self.0.capabilities.read().raw["executeCommandProvider"]["commands"]
            .as_array()
            .is_some_and(|commands| commands.iter().any(|cmd| cmd == TSSERVER))
    }

    async fn tsserver(&self, command: &str, args: Value) -> Result<Value> {
        if !self.has_tsserver() {
            bail!(Unsupported(TSSERVER.into()));
        }
        let mut response = self
            .request(
                ExecuteCommand::METHOD,
                json!({"command":TSSERVER,"arguments":[command,args]}),
            )
            .await?;
        Ok(response["body"].take())
    }

    pub(crate) fn forward(&self, params: Value) -> Result<()> {
        let [(sequence, command, args)]: [(i64, String, Value); 1] =
            serde_json::from_value(params)?;
        let Some(peer) = &self.0.launch.peer else {
            bail!(Unsupported(TYPESCRIPT.into()));
        };
        let peer = peer.clone();
        let client = self.clone();
        tokio::spawn(async move {
            let result = async {
                if let Some(file) = args["file"].as_str() {
                    peer.open(&uri(Path::new(file))?).await?;
                }
                peer.tsserver(&command, args).await
            }
            .await;
            let body = match result {
                Ok(body) => body,
                Err(error) => {
                    client.fail(error.to_string());
                    Value::Null
                }
            };
            if let Err(error) = client.notify(RESPONSE, json!([[sequence, body]])) {
                client.fail(error.to_string());
            }
        });
        Ok(())
    }

    pub async fn file_references(&self, document: &str) -> Result<Value> {
        let body = self.tsserver(REFERENCES, file_arg(document)?).await?;
        let references: References = serde_json::from_value(body)?;
        let locations: Result<Vec<_>> = references
            .refs
            .into_iter()
            .map(|entry| {
                let range = lsp_types::Range::new(entry.start.position(), entry.end.position());
                Ok(json!({"uri":uri(&entry.file)?,"range":range}))
            })
            .collect();
        Ok(Value::Array(locations?))
    }

    pub(crate) async fn typescript_diagnostics(&self, document: &str) -> Result<Vec<Value>> {
        use lsp_types::DiagnosticSeverity;
        // The TS LSP publishes unversioned, debounced batches and suppresses repeated empty reports.
        let args = file_arg(document)?;
        let mut results = Vec::new();
        for command in DIAGNOSTICS {
            let body = self.tsserver(command, args.clone()).await?;
            for diagnostic in serde_json::from_value::<Vec<Diagnostic>>(body)? {
                let severity = match diagnostic.category {
                    Category::Error => DiagnosticSeverity::ERROR,
                    Category::Warning => DiagnosticSeverity::WARNING,
                    Category::Suggestion => DiagnosticSeverity::HINT,
                    Category::Message => DiagnosticSeverity::INFORMATION,
                };
                let range =
                    lsp_types::Range::new(diagnostic.start.position(), diagnostic.end.position());
                results.push(json!({"range":range,"severity":severity,"message":diagnostic.text,"code":diagnostic.code}));
            }
        }
        Ok(results)
    }
}
