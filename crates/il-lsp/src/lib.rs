mod documents;
mod messages;
mod protocol;
mod providers;
mod transport;
mod web;

use anyhow::{Context, Result, bail};
pub use documents::{Change, ChangeKind, Overlay};
use lsp_server::{Message, RequestId, Response};
use lsp_types::notification::{self as note, Notification};
use lsp_types::request::{self as req, Request};
pub use messages::{NotReady, Unsupported};
use parking_lot::{Mutex, RwLock};
pub use protocol::Feature;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tokio::process::Command;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::timeout;

const STARTUP_TIMEOUT: Duration = Duration::from_secs(300);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(10);
const CLIENT: &str = "il";
const LOCALE: &str = "en";

#[derive(Default)]
pub struct Launch {
    pub id: String,
    pub root: PathBuf,
    pub workspace_root: Option<PathBuf>,
    pub command: Vec<String>,
    pub env: HashMap<String, String>,
    pub settings: Value,
    pub initialization_options: Value,
    pub capabilities: Value,
    pub languages: HashMap<String, String>,
    pub filenames: HashMap<String, String>,
    pub ready_progress: Option<String>,
    pub ready_document: Option<String>,
    pub diagnostics: Option<String>,
    pub exclude_methods: Vec<String>,
    pub files: Vec<PathBuf>,
    pub peer: Option<Session>,
    pub managed: bool,
    pub vue: bool,
}

impl Launch {
    fn server_root(&self) -> &Path {
        self.workspace_root.as_deref().unwrap_or(&self.root)
    }
}

enum State {
    // Holds the reason when the build model could not be loaded.
    Importing(Option<String>),
    Ready,
    Failed(String),
    Exited(String),
}

struct Inner {
    launch: Launch,
    pid: u32,
    folders: Value,
    outbox: mpsc::UnboundedSender<Message>,
    state: watch::Sender<State>,
    ready_ms: AtomicU64,
    next_id: AtomicI32,
    pending: Mutex<HashMap<RequestId, oneshot::Sender<Response>>>,
    capabilities: RwLock<protocol::Capabilities>,
    documents: Mutex<HashMap<PathBuf, documents::Document>>,
    settling: tokio::sync::Mutex<()>,
    configs: RwLock<HashSet<PathBuf>>,
    vetted: Mutex<HashSet<PathBuf>>,
}

#[derive(Clone)]
pub struct Session(Arc<Inner>);

impl Session {
    pub async fn start(mut launch: Launch) -> Result<Self> {
        let started = Instant::now();
        let files = std::mem::take(&mut launch.files);
        let (program, arguments) = launch
            .command
            .split_first()
            .context(messages::INVALID_COMMAND)?;
        let mut command = Command::new(program);
        #[cfg(windows)]
        command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
        let mut child = command
            .args(arguments)
            .envs(&launch.env)
            .current_dir(launch.server_root())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .with_context(|| program.clone())?;
        let pid = child.id().context(messages::SERVER_EXITED)?;
        let stdin = child.stdin.take().context(messages::SERVER_EXITED)?;
        let stdout = child.stdout.take().context(messages::SERVER_EXITED)?;
        let root_uri = documents::uri(launch.server_root())?;
        let folders =
            json!([{"uri": root_uri, "name": launch.root.file_name().map(|n|n.to_string_lossy())}]);
        let (outbox, receiver) = mpsc::unbounded_channel();
        let session = Self(Arc::new(Inner {
            launch,
            pid,
            folders,
            outbox,
            state: watch::Sender::new(State::Importing(None)),
            next_id: AtomicI32::new(1),
            ready_ms: AtomicU64::new(0),
            pending: Mutex::default(),
            capabilities: RwLock::default(),
            documents: Mutex::default(),
            settling: tokio::sync::Mutex::default(),
            configs: RwLock::default(),
            vetted: Mutex::default(),
        }));
        tokio::spawn(transport::serve(
            child,
            stdin,
            stdout,
            receiver,
            Arc::downgrade(&session.0),
        ));
        timeout(STARTUP_TIMEOUT, session.initialize(root_uri, &files))
            .await
            .map_err(|_| NotReady(messages::NOT_READY.into()))??;
        session
            .0
            .ready_ms
            .store(started.elapsed().as_millis() as u64, Ordering::Relaxed);
        Ok(session)
    }

    async fn initialize(&self, root_uri: String, files: &[PathBuf]) -> Result<()> {
        let launch = &self.0.launch;
        let mut capabilities = protocol::client_capabilities(&launch.capabilities);
        if self.pyright_pull() {
            capabilities["textDocument"]["diagnostic"]["dynamicRegistration"] = Value::Bool(true);
        }
        // Diagnostics are requested per file. Publishing them would check every opened file again.
        if self.id() == protocol::TYPESCRIPT
            && launch.managed
            && let Some(document) = capabilities["textDocument"].as_object_mut()
        {
            document.remove(protocol::PUBLISHED);
        }
        let params = json!({
            "processId": std::process::id(),
            "clientInfo": { "name": CLIENT, "version": env!("CARGO_PKG_VERSION") },
            "locale": LOCALE, "rootUri": root_uri, "rootPath": launch.server_root(),
            "workspaceFolders": self.0.folders, "initializationOptions": launch.initialization_options,
            "capabilities": capabilities,
        });
        let mut response = self.request(req::Initialize::METHOD, params).await?;
        self.0.capabilities.write().raw = response["capabilities"].take();
        if self.pyright_pull() && self.supports(Feature::Check) {
            self.imported();
        }
        self.notify(note::Initialized::METHOD, json!({}))?;
        if !launch.settings.is_null() {
            self.notify(
                note::DidChangeConfiguration::METHOD,
                json!({"settings":launch.settings}),
            )?;
        }
        if self.waits_for_import() {
            self.0
                .state
                .subscribe()
                .wait_for(|state| !matches!(state, State::Importing(_)))
                .await?;
        } else {
            self.imported();
        }
        self.check_state()?;
        if self.id() == protocol::TYPESCRIPT {
            self.open_typescript(files).await?;
        }
        if let (Some(ready), Some(file)) = (launch.ready_document.as_deref(), files.first()) {
            let uri = documents::uri(file)?;
            if ready == protocol::DIAGNOSTIC {
                self.diagnose(&uri).await?;
            } else {
                self.require(Feature::Outline)?;
                self.open(&uri).await?;
                self.request(
                    Feature::Outline.method(),
                    json!({"textDocument":{"uri":uri}}),
                )
                .await?;
            }
        }
        Ok(())
    }

    fn check_state(&self) -> Result<()> {
        match &*self.0.state.borrow() {
            State::Importing(_) | State::Ready => Ok(()),
            State::Failed(message) => bail!(NotReady(message.clone())),
            State::Exited(status) => {
                bail!(NotReady(format!("{} {status}", messages::SERVER_EXITED)))
            }
        }
    }

    fn pyright_pull(&self) -> bool {
        self.id() == protocol::PYRIGHT
            && self.0.launch.initialization_options["disablePullDiagnostics"] != true
            && !self
                .0
                .launch
                .exclude_methods
                .iter()
                .any(|method| method == Feature::Check.method())
    }

    fn imported(&self) {
        self.0.state.send_if_modified(|state| {
            let State::Importing(problem) = state else {
                return false;
            };
            *state = problem.take().map_or(State::Ready, State::Failed);
            true
        });
    }

    fn import_problem(&self, message: String) {
        self.0.state.send_if_modified(|state| {
            if let State::Importing(problem) = state {
                *problem = Some(message);
            }
            false
        });
    }

    fn fail(&self, message: String) {
        self.0.state.send_replace(State::Failed(message));
        self.0.pending.lock().clear();
    }

    fn exited_with(&self, reason: String) {
        self.0.state.send_replace(State::Exited(reason));
        self.0.pending.lock().clear();
    }

    pub fn pid(&self) -> u32 {
        self.0.pid
    }
    pub fn id(&self) -> &str {
        &self.0.launch.id
    }
    pub fn ready_ms(&self) -> u64 {
        self.0.ready_ms.load(Ordering::Relaxed)
    }
    fn child_exited(&self) -> bool {
        matches!(*self.0.state.borrow(), State::Exited(_))
    }

    pub fn exited(&self) -> bool {
        self.child_exited()
            || self
                .0
                .launch
                .peer
                .as_ref()
                .is_some_and(Session::child_exited)
    }

    pub fn supports(&self, feature: Feature) -> bool {
        self.0
            .capabilities
            .read()
            .supports(feature, &self.0.launch.exclude_methods)
    }

    pub fn require(&self, feature: Feature) -> Result<()> {
        if !self.supports(feature) {
            bail!(Unsupported(feature.method().into()));
        }
        Ok(())
    }

    pub fn server_capabilities(&self) -> Value {
        self.0.capabilities.read().raw.clone()
    }

    pub fn capabilities(&self) -> Vec<String> {
        let launch = &self.0.launch;
        self.0.capabilities.read().list(
            &launch.exclude_methods,
            launch.diagnostics.as_deref() == Some(protocol::PUSH) && !self.pyright_pull()
                || self.id() == protocol::JDT,
        )
    }

    pub async fn close(&self) -> Result<()> {
        if self.child_exited() {
            return Ok(());
        }
        timeout(SHUTDOWN_TIMEOUT, async {
            self.request(req::Shutdown::METHOD, Value::Null).await?;
            self.notify(note::Exit::METHOD, Value::Null)?;
            self.0
                .state
                .subscribe()
                .wait_for(|state| matches!(state, State::Exited(_)))
                .await?;
            Ok(())
        })
        .await
        .context(messages::EXIT_TIMEOUT)?
    }
}
