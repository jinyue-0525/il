use crate::{Feature, NotReady, Session, Unsupported, messages, protocol, providers};
use anyhow::{Context, Result, anyhow, bail};
use globset::{GlobBuilder, GlobMatcher};
use lsp_types::notification::{self as note, Notification};
use lsp_types::{
    DidChangeWatchedFilesRegistrationOptions, FileChangeType, GlobPattern, OneOf, Position, Range,
    TextDocumentSyncKind, WatchKind,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::sync::watch;
use tokio::time::timeout;
use url::Url;

const DIAGNOSTIC_TIMEOUT: Duration = Duration::from_secs(15);
const FILE: &str = "file:";
const JAVA: &str = "java";

#[derive(Clone, Debug)]
pub struct Change {
    pub file: PathBuf,
    pub kind: ChangeKind,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChangeKind {
    Created,
    Changed,
    Deleted,
}

impl ChangeKind {
    fn event(self) -> (FileChangeType, WatchKind) {
        match self {
            Self::Created => (FileChangeType::CREATED, WatchKind::Create),
            Self::Changed => (FileChangeType::CHANGED, WatchKind::Change),
            Self::Deleted => (FileChangeType::DELETED, WatchKind::Delete),
        }
    }
}

pub struct Watcher {
    base: PathBuf,
    glob: GlobMatcher,
    kind: WatchKind,
}

impl Watcher {
    pub fn from_options(options: Value, root: &Path) -> Result<Vec<Self>> {
        let options: DidChangeWatchedFilesRegistrationOptions = serde_json::from_value(options)?;
        options
            .watchers
            .into_iter()
            .map(|watcher| {
                let (base, pattern) = match watcher.glob_pattern {
                    GlobPattern::String(pattern) => (root.to_owned(), pattern),
                    GlobPattern::Relative(relative) => {
                        let uri = match relative.base_uri {
                            OneOf::Left(folder) => folder.uri,
                            OneOf::Right(uri) => uri,
                        };
                        (path(uri.as_str())?, relative.pattern)
                    }
                };
                let glob = GlobBuilder::new(&pattern)
                    .literal_separator(true)
                    .build()?
                    .compile_matcher();
                Ok(Self {
                    base,
                    glob,
                    kind: watcher.kind.unwrap_or_else(WatchKind::all),
                })
            })
            .collect()
    }

    fn matches(&self, file: &Path, kind: WatchKind) -> bool {
        self.kind.contains(kind)
            && (self.glob.is_match(file)
                || file
                    .strip_prefix(&self.base)
                    .is_ok_and(|p| self.glob.is_match(p)))
    }
}

pub struct Document {
    text: String,
    version: i32,
    report: watch::Sender<Option<Vec<Value>>>,
}

#[derive(Deserialize)]
struct Publication {
    uri: String,
    version: Option<i32>,
    diagnostics: Vec<Value>,
}

#[derive(Deserialize)]
struct Report {
    items: Vec<Value>,
}

pub fn uri(path: &Path) -> Result<String> {
    Url::from_file_path(path)
        .map(String::from)
        .map_err(|_| anyhow!(messages::INVALID_FILE))
}

fn path(uri: &str) -> Result<PathBuf> {
    Url::parse(uri)?
        .to_file_path()
        .map_err(|_| anyhow!(messages::INVALID_FILE))
}

fn key(file: &Path) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(file.to_string_lossy().to_lowercase())
    } else {
        file.into()
    }
}

impl Session {
    fn language(&self, file: &Path) -> Option<&str> {
        let launch = &self.0.launch;
        if let Some(name) = file.file_name().and_then(|n| n.to_str())
            && let Some(language) = launch.filenames.get(name)
        {
            return Some(language);
        }
        let extension = file.extension()?.to_str()?;
        if self.id() == protocol::KOTLIN && extension == JAVA {
            return Some(JAVA);
        }
        launch.languages.get(extension).map(String::as_str)
    }

    fn map_uri(&self, source: &str, outgoing: bool) -> Result<String> {
        let launch = &self.0.launch;
        let mut file = path(source)?;
        if let Some(alias) = &launch.workspace_root {
            let (from, to) = if outgoing {
                (&launch.root, alias)
            } else {
                (alias, &launch.root)
            };
            if let Ok(suffix) = file.strip_prefix(from) {
                file = to.join(suffix);
            }
        }
        uri(&file)
    }

    pub(crate) fn translate(&self, value: &mut Value, outgoing: bool) -> Result<()> {
        if outgoing && self.0.launch.workspace_root.is_none() {
            return Ok(());
        }
        match value {
            Value::Array(entries) => {
                for entry in entries {
                    self.translate(entry, outgoing)?;
                }
            }
            Value::Object(entries) => {
                for (name, entry) in entries {
                    if matches!(name.as_str(), "uri" | "targetUri")
                        && let Value::String(uri) = entry
                        && uri.starts_with(FILE)
                    {
                        *uri = self.map_uri(uri, outgoing)?;
                    } else if name != "data" {
                        self.translate(entry, outgoing)?;
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub async fn open(&self, uri: &str) -> Result<()> {
        if !uri.starts_with(FILE) {
            return Ok(());
        }
        let file = path(uri)?;
        let Some(language) = self.language(&file) else {
            return Ok(());
        };
        if !key(&file).starts_with(key(&self.0.launch.root)) {
            return Ok(());
        }
        let text = tokio::fs::read_to_string(&file).await?;
        let mut documents = self.0.documents.lock();
        let name = key(&file);
        let previous = documents.get(&name);
        if previous.is_some_and(|doc| doc.text == text) {
            return Ok(());
        }
        let uri = self.map_uri(uri, true)?;
        let version = previous.map_or(1, |doc| doc.version + 1);
        if let Some(old) = previous {
            let sync = &self.0.capabilities.read().raw["textDocumentSync"];
            let mut change = json!({"text":text});
            if sync == &json!(TextDocumentSyncKind::INCREMENTAL)
                || sync["change"] == json!(TextDocumentSyncKind::INCREMENTAL)
            {
                let mut lines = old.text.split('\n').rev();
                let character = lines.next().unwrap_or_default().encode_utf16().count() as u32;
                let end = Position::new(lines.count() as u32, character);
                change["range"] = json!(Range::new(Position::default(), end));
            }
            self.notify(
                note::DidChangeTextDocument::METHOD,
                json!({
                    "textDocument":{"uri":uri,"version":version},"contentChanges":[change]
                }),
            )?;
        } else {
            self.notify(
                note::DidOpenTextDocument::METHOD,
                json!({
                    "textDocument":{"uri":uri,"languageId":language,"version":version,"text":text}
                }),
            )?;
        }
        documents.insert(
            name,
            Document {
                text,
                version,
                report: watch::Sender::new(None),
            },
        );
        Ok(())
    }

    pub async fn sync(&self, changes: &[Change]) -> Result<()> {
        let mut events = Vec::new();
        let mut updated = Vec::new();
        for change in changes {
            let file = &change.file;
            let (kind, filter) = change.kind.event();
            let source = self.language(file).is_some();
            if !source
                && !self
                    .0
                    .capabilities
                    .read()
                    .watchers
                    .values()
                    .flatten()
                    .any(|w| w.matches(file, filter))
            {
                continue;
            }
            let actual = uri(file)?;
            let uri = self.map_uri(&actual, true)?;
            if change.kind == ChangeKind::Deleted {
                if self.0.documents.lock().remove(&key(file)).is_some() {
                    self.notify(
                        note::DidCloseTextDocument::METHOD,
                        json!({"textDocument":{"uri":uri}}),
                    )?;
                }
            } else if source {
                updated.push(actual);
            }
            events.push(json!({"uri":uri, "type":kind}));
        }
        if !events.is_empty() {
            self.notify(
                note::DidChangeWatchedFiles::METHOD,
                json!({"changes": events}),
            )?;
            for uri in updated {
                self.open(&uri).await?;
            }
        }
        Ok(())
    }

    pub(crate) fn publish(&self, params: Value) -> Result<()> {
        let report: Publication = serde_json::from_value(params)?;
        if !report.uri.starts_with(FILE) {
            return Ok(());
        }
        self.0.capabilities.write().published = true;
        let file = path(&self.map_uri(&report.uri, false)?)?;
        if let Some(doc) = self.0.documents.lock().get(&key(&file))
            && (self.id() != protocol::PYRIGHT || report.version.is_some())
            && report.version.is_none_or(|version| version >= doc.version)
        {
            doc.report.send_replace(Some(report.diagnostics));
        }
        Ok(())
    }

    pub async fn diagnose(&self, uri: &str) -> Result<Vec<Value>> {
        self.open(uri).await?;
        if self.supports(Feature::Check) {
            let response = self
                .request(Feature::Check.method(), json!({"textDocument":{"uri":uri}}))
                .await?;
            let report: Report =
                serde_json::from_value(response).context(messages::MISSING_DIAGNOSTICS)?;
            return Ok(report.items);
        }
        if matches!(
            self.0.launch.diagnostics.as_deref(),
            Some(protocol::NONE | protocol::PULL)
        ) {
            bail!(Unsupported(Feature::Check.method().into()));
        }
        if self.id() == protocol::TYPESCRIPT && self.has_tsserver() {
            return self.typescript_diagnostics(uri).await;
        }
        let mut reports = {
            let docs = self.0.documents.lock();
            let doc = docs
                .get(&key(&path(uri)?))
                .context(messages::INVALID_FILE)?;
            if self.id() == protocol::JDT {
                doc.report.send_replace(None);
                self.notify(providers::VALIDATE, json!({"textDocument":{"uri":uri}}))?;
            }
            doc.report.subscribe()
        };
        let mut state = self.0.state.subscribe();
        tokio::select! {
            result = timeout(DIAGNOSTIC_TIMEOUT, reports.wait_for(Option::is_some)) => {
                result.map_err(|_| NotReady(messages::NO_PUSH.into()))??.clone().context(messages::NO_PUSH)
            }
            changed = state.changed() => {
                changed?;
                self.check_state()?;
                bail!(NotReady(messages::NO_PUSH.into()))
            }
        }
    }
}
