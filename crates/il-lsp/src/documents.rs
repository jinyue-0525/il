use crate::{Feature, NotReady, Session, Unsupported, messages, protocol};
use anyhow::{Context, Result, anyhow, bail};
use globset::{GlobBuilder, GlobMatcher};
use lsp_types::notification::{self as note, Notification};
use lsp_types::{
    DidChangeWatchedFilesRegistrationOptions, FileChangeType, GlobPattern, OneOf, WatchKind,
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
    uri: String,
    text: String,
    version: i32,
    /// An overlay hides the file on disk.
    overlaid: bool,
    /// JDT resolves the previous content until it has validated this one.
    stale: bool,
    report: watch::Sender<Option<Vec<Value>>>,
}

pub struct Overlay {
    session: Session,
    uri: String,
    current: String,
}

impl Drop for Overlay {
    fn drop(&mut self) {
        // Also covers cancelled queries. Sending only fails when the server is gone.
        let current = std::mem::take(&mut self.current);
        let _ = self.session.show(&self.uri, current, false);
    }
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

pub(crate) fn key(file: &Path) -> PathBuf {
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
        if self.language(&file).is_none() || !key(&file).starts_with(key(&self.0.launch.root)) {
            return Ok(());
        }
        if self.0.launch.managed && self.0.launch.vue {
            self.vet(&file)?;
        }
        if self.overlaid(uri)?.is_none() {
            self.show(uri, tokio::fs::read_to_string(&file).await?, false)?;
        }
        self.settle().await
    }

    /// Waits until JDT knows the declarations of every changed document.
    async fn settle(&self) -> Result<()> {
        if self.id() != protocol::JDT {
            return Ok(());
        }
        let _turn = self.0.settling.lock().await;
        let stale = {
            let documents = self.0.documents.lock();
            let stale = documents.iter().filter(|(_, document)| document.stale);
            stale
                .map(|(name, document)| (name.clone(), document.uri.clone()))
                .collect::<Vec<_>>()
        };
        for (name, uri) in stale {
            self.validate(&uri).await?;
            if let Some(document) = self.0.documents.lock().get_mut(&name) {
                document.stale = false;
            }
        }
        Ok(())
    }

    /// Shows the server other content for a file until the returned guard is dropped.
    pub fn overlay(&self, uri: &str, content: String, current: String) -> Result<Overlay> {
        self.show(uri, content, true)?;
        Ok(Overlay {
            session: self.clone(),
            uri: uri.into(),
            current,
        })
    }

    /// Content that replaces a file for now. Positions from the server refer to it.
    pub fn overlaid(&self, uri: &str) -> Result<Option<String>> {
        let documents = self.0.documents.lock();
        let document = documents.get(&key(&path(uri)?));
        Ok(document.filter(|d| d.overlaid).map(|d| d.text.clone()))
    }

    fn show(&self, uri: &str, text: String, overlaid: bool) -> Result<()> {
        let file = path(uri)?;
        let Some(language) = self.language(&file) else {
            return Ok(());
        };
        let mut documents = self.0.documents.lock();
        let name = key(&file);
        let previous = documents.get_mut(&name);
        let version = previous.as_ref().map_or(1, |doc| doc.version + 1);
        if let Some(document) = previous
            && document.text == text
        {
            document.overlaid = overlaid;
            return Ok(());
        }
        let source = uri.to_owned();
        let uri = self.map_uri(uri, true)?;
        let opened = documents.contains_key(&name);
        if opened {
            // A change without a range replaces the whole text. JDT can miscalculate ranges.
            self.notify(
                note::DidChangeTextDocument::METHOD,
                json!({
                    "textDocument":{"uri":uri,"version":version},"contentChanges":[{"text":text}]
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
                uri: source,
                text,
                version,
                overlaid,
                stale: opened || overlaid,
                report: watch::Sender::new(None),
            },
        );
        Ok(())
    }

    pub fn hide(&self, uri: &str) -> Result<()> {
        if self.0.documents.lock().remove(&key(&path(uri)?)).is_some() {
            self.notify(
                note::DidCloseTextDocument::METHOD,
                json!({"textDocument":{"uri":self.map_uri(uri, true)?}}),
            )?;
        }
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
                self.hide(&actual)?;
            } else if source
                // JDT reads other files from disk. Opening them would cost a validation each.
                && (self.id() != protocol::JDT
                    || self.opened(&actual)?)
            {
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
            && report.version.is_none_or(|version| version >= doc.version)
        {
            doc.report.send_replace(Some(report.diagnostics));
        }
        Ok(())
    }

    pub async fn diagnose(&self, uri: &str) -> Result<Vec<Value>> {
        if self.id() == protocol::JDT && !self.opened(uri)? {
            let issues = self.inspect(uri).await;
            // JDT validates open documents again on its own and keeps them in memory.
            self.hide(uri)?;
            return issues;
        }
        self.inspect(uri).await
    }

    fn opened(&self, uri: &str) -> Result<bool> {
        Ok(self.0.documents.lock().contains_key(&key(&path(uri)?)))
    }

    async fn inspect(&self, uri: &str) -> Result<Vec<Value>> {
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
        if self.id() == protocol::JDT {
            self.validate(uri).await?;
        }
        let mut reports = self
            .0
            .documents
            .lock()
            .get(&key(&path(uri)?))
            .context(messages::INVALID_FILE)?
            .report
            .subscribe();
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
