use super::{
    config::{Config, TS, VUE, VUE_LANG},
    files::{Project, Projects},
    provider,
};
use crate::{
    daemon::Progress,
    messages as msg,
    workspace::{INDEX, cache, exclusive, hash, now},
};
use anyhow::{Context, Result};
use il_lsp::{Change, Session};
use il_symbols::Declaration;
use parking_lot::Mutex;
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs::{self, File},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};
use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard};

#[derive(Clone, Copy, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
enum Phase {
    Starting,
    Importing,
    Ready,
    Failed,
    Stopping,
    Stopped,
    Waiting,
}
struct Status {
    phase: Phase,
    session: Option<Session>,
    version: Option<String>,
    reason: Option<String>,
    last_use: u64,
}
pub struct Running {
    pub session: Session,
    pub declarations: HashMap<String, Arc<Vec<Declaration>>>,
    pub fields: Option<Vec<(String, Declaration)>>,
    pub vue: bool,
    _lease: File,
}
struct Slot {
    root: PathBuf,
    id: String,
    cache: PathBuf,
    job: Arc<AsyncMutex<Option<Running>>>,
    status: Mutex<Status>,
    dirty: Mutex<HashMap<PathBuf, Change>>,
    active: AtomicUsize,
}
pub struct Service {
    pub project: Arc<Project>,
    guard: OwnedMutexGuard<Option<Running>>,
    _usage: Usage,
}
impl Service {
    pub fn running(&mut self) -> Result<&mut Running> {
        self.guard.as_mut().context(msg::NO_ENGINE)
    }
    pub fn session(&self) -> Result<&Session> {
        Ok(&self.guard.as_ref().context(msg::NO_ENGINE)?.session)
    }
    pub fn id(&self) -> &str {
        &self.project.server.id
    }
}
struct Usage(Arc<Slot>);
impl Drop for Usage {
    fn drop(&mut self) {
        self.0.status.lock().last_use = now();
        self.0.active.fetch_sub(1, Ordering::Relaxed);
    }
}
impl Slot {
    fn info(&self) -> Option<Value> {
        let status = self.status.lock();
        if status.phase == Phase::Stopped {
            return None;
        }
        let session = status.session.as_ref();
        Some(
            json!({"id":self.id,"root":self.root,"pid":session.map(Session::pid),"version":status.version,
   "state":if session.is_some_and(Session::exited){Phase::Failed}else{status.phase},"reason":status.reason,
   "readyMs":session.map(Session::ready_ms),"capabilities":session.map(Session::capabilities).unwrap_or_default(),
   "activeRequests":self.active.load(Ordering::Relaxed),"lastUse":status.last_use,"index":self.cache}),
        )
    }
    async fn close(&self, job: &mut Option<Running>) -> Result<()> {
        self.status.lock().phase = Phase::Stopping;
        if let Some(old) = job.take() {
            old.session.close().await?
        }
        let mut status = self.status.lock();
        status.phase = Phase::Stopped;
        status.session = None;
        Ok(())
    }
    async fn start(
        &self,
        p: &Project,
        cfg: &Config,
        peer: Option<Session>,
        progress: &Progress,
    ) -> Result<Running> {
        self.status.lock().phase = Phase::Starting;
        fs::create_dir_all(&self.cache)?;
        let (launch, version) = provider::launch(p, cfg, &self.cache, progress, peer).await?;
        let path = self.cache.join("owner");
        self.status.lock().phase = Phase::Waiting;
        let lease = tokio::task::spawn_blocking(move || exclusive(&path)).await??;
        self.status.lock().phase = Phase::Importing;
        let _ = progress.send(format!("{} {}", msg::INDEXING, self.id));
        let session = Session::start(launch).await?;
        let mut status = self.status.lock();
        status.phase = Phase::Ready;
        status.version = Some(version);
        status.session = Some(session.clone());
        status.reason = None;
        Ok(Running {
            session,
            declarations: HashMap::new(),
            fields: None,
            vue: p.languages.contains_key(VUE_LANG),
            _lease: lease,
        })
    }
    async fn acquire(
        self: Arc<Self>,
        p: Arc<Project>,
        cfg: &Config,
        peer: Option<Session>,
        progress: &Progress,
    ) -> Result<Service> {
        self.active.fetch_add(1, Ordering::Relaxed);
        let usage = Usage(self.clone());
        let mut guard = self.job.clone().lock_owned().await;
        let changes = std::mem::take(&mut *self.dirty.lock())
            .into_values()
            .collect::<Vec<_>>();
        if guard.as_ref().is_some_and(|s| {
            s.session.exited()
                || changes.iter().any(|c| p.server.build(&c.file))
                || self.id == TS && s.vue != p.languages.contains_key(VUE_LANG)
        }) {
            self.close(&mut guard).await?;
        }
        if let Some(job) = guard.as_mut() {
            if !changes.is_empty() {
                for change in &changes {
                    job.declarations
                        .remove(&crate::workspace::uri(&change.file)?);
                    if change.file.extension().is_some_and(|ext| ext == "java") {
                        job.fields = None;
                    }
                }
                job.session.sync(&changes).await?;
            }
        } else {
            match self.start(&p, cfg, peer, progress).await {
                Ok(job) => *guard = Some(job),
                Err(e) => {
                    let mut status = self.status.lock();
                    status.phase = Phase::Failed;
                    status.reason = Some(format!("{e:#}"));
                    return Err(e);
                }
            }
        }
        Ok(Service {
            project: p,
            guard,
            _usage: usage,
        })
    }
}

type Key = (PathBuf, String);
pub struct Pool {
    scope: String,
    slots: Mutex<HashMap<Key, Arc<Slot>>>,
}
impl Pool {
    pub fn new(scope: &str) -> Self {
        Self {
            scope: scope.into(),
            slots: Mutex::default(),
        }
    }
    fn list(&self) -> Vec<Arc<Slot>> {
        self.slots.lock().values().cloned().collect()
    }
    fn slot(&self, p: &Project) -> Result<Arc<Slot>> {
        let key = (p.root.clone(), p.server.id.clone());
        let mut slots = self.slots.lock();
        if let Some(slot) = slots.get(&key) {
            return Ok(slot.clone());
        }
        let id = hash(serde_json::to_vec(&json!([self.scope, p.root, p.server]))?);
        let slot = Arc::new(Slot {
            root: p.root.clone(),
            id: p.server.id.clone(),
            cache: cache()?.join(INDEX).join(id),
            status: Mutex::new(Status {
                phase: Phase::Stopped,
                session: None,
                reason: None,
                version: None,
                last_use: now(),
            }),
            job: Arc::new(AsyncMutex::new(None)),
            dirty: Mutex::default(),
            active: AtomicUsize::new(0),
        });
        slots.insert(key, slot.clone());
        Ok(slot)
    }
    pub async fn get(
        &self,
        p: Arc<Project>,
        projects: &Projects,
        cfg: &Config,
        progress: &Progress,
    ) -> Result<Service> {
        let peer = if p.server.id == VUE {
            let ts = projects
                .iter()
                .find(|q| q.root == p.root && q.server.id == TS)
                .context(msg::NO_ENGINE)?;
            let service = self
                .slot(ts)?
                .acquire(ts.clone(), cfg, None, progress)
                .await?;
            Some(service.session()?.clone())
        } else {
            None
        };
        self.slot(&p)?.acquire(p, cfg, peer, progress).await
    }
    pub fn changes(&self, changes: Vec<Change>) {
        if changes.is_empty() {
            return;
        }
        for slot in self.list() {
            if slot.status.lock().phase == Phase::Stopped {
                continue;
            }
            let mut dirty = slot.dirty.lock();
            for c in changes.iter().filter(|c| c.file.starts_with(&slot.root)) {
                dirty.insert(c.file.clone(), c.clone());
            }
        }
    }
    pub fn status(&self) -> Vec<Value> {
        self.list().iter().filter_map(|s| s.info()).collect()
    }
    pub async fn stop(&self, id: Option<&str>) -> Result<Vec<String>> {
        let mut stopped = vec![];
        for slot in self.list() {
            if id.is_none_or(|s| s == slot.id) {
                let mut guard = slot.job.lock().await;
                if guard.is_some() {
                    stopped.push(slot.id.clone())
                }
                slot.close(&mut guard).await?;
            }
        }
        Ok(stopped)
    }
    pub async fn reap(&self, age: u64) {
        for slot in self.list() {
            if slot.active.load(Ordering::Relaxed) != 0 || slot.status.lock().last_use >= age {
                continue;
            }
            if let Ok(mut guard) = slot.job.try_lock()
                && let Err(e) = slot.close(&mut guard).await
            {
                slot.status.lock().reason = Some(e.to_string());
            }
        }
    }
}
