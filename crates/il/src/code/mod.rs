mod check;
mod config;
#[cfg(target_os = "macos")]
mod events;
mod files;
mod pool;
mod provider;
mod query;
mod scan;
mod symbols;
mod typescript;

use crate::{
    cli::{Command, Query, Report, State},
    daemon::Progress,
    messages as msg,
    workspace::{Workspace, file},
};
use anyhow::{Result, ensure};
pub use config::{Config, nearest};
use config::{JAVA_LANG, VUE};
use files::{Index, Project, Projects};
use futures::future::join_all;
use il_installer::{IDEA, JAVA, KOTLIN};
use parking_lot::Mutex;
use pool::Pool;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
};
use symbols::Point;

pub struct Code {
    root: PathBuf,
    cfg: Config,
    index: Mutex<Option<Index>>,
    pool: Pool,
    last: AtomicU64,
    active: AtomicUsize,
}
struct Access<'a>(&'a Code);
impl Drop for Access<'_> {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, Ordering::Relaxed);
        self.0
            .last
            .store(crate::workspace::now(), Ordering::Relaxed);
    }
}

impl Code {
    pub fn new(w: &Workspace) -> Result<Self> {
        Ok(Self {
            root: w.root.clone(),
            cfg: Config::read()?,
            index: Mutex::new(None),
            pool: Pool::new(&w.config_id),
            last: AtomicU64::new(crate::workspace::now()),
            active: AtomicUsize::new(0),
        })
    }
    pub fn last_use(&self) -> u64 {
        self.last.load(Ordering::Relaxed)
    }
    pub fn busy(&self) -> usize {
        self.active.load(Ordering::Relaxed)
    }
    fn expired(&self) -> u64 {
        crate::workspace::now().saturating_sub(self.cfg.idle.as_millis() as u64)
    }
    pub fn idle(&self) -> bool {
        self.busy() == 0 && self.last_use() < self.expired()
    }
    pub async fn status(&self) -> Vec<Value> {
        self.pool.status()
    }
    pub async fn stop(&self, id: Option<&str>) -> Result<Vec<String>> {
        self.pool.stop(id).await
    }
    pub async fn reap(&self) {
        self.pool.reap(self.expired()).await
    }
    fn projects(&self) -> Result<Projects> {
        let mut index = self.index.lock();
        if index.is_none() {
            *index = Some(Index::new(&self.root, &self.cfg)?)
        }
        let (projects, changes) = index
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!(msg::NO_PROJECT))?
            .snapshot(&self.cfg)?;
        self.pool.changes(changes);
        Ok(projects)
    }
    pub async fn execute(
        &self,
        cwd: &Path,
        req: &Query,
        progress: Progress,
    ) -> Result<Vec<Report>> {
        self.active.fetch_add(1, Ordering::Relaxed);
        let _access = Access(self);
        let mut report = Report::new(req.command, self.root.clone());
        if let Some(id) = &req.server {
            ensure!(self.cfg.server(id).is_some(), "{} {id}", msg::DISABLED)
        }
        if req.command == Command::Stop {
            report.data = json!({"stopped":self.stop(req.server.as_deref()).await?});
            return Ok(vec![report]);
        }
        let projects = self.projects()?;
        let point = match req.command {
            Command::Def
            | Command::Refs
            | Command::Impl
            | Command::Callers
            | Command::Callees
            | Command::Source => Point::parse(cwd, req.input()?)?,
            _ => None,
        };
        ensure!(
            req.command != Command::Def || point.is_some(),
            "{}",
            msg::BAD_POSITION
        );
        let changes = if req.command == Command::Check {
            files::changed(&self.root)?
        } else {
            Default::default()
        };
        let mut selected = projects
            .iter()
            .filter(|p| {
                req.matches(&p.server.id)
                    && if req.command == Command::Check {
                        changes.iter().any(|f| p.owns(f))
                    } else if req.command == Command::Start {
                        p.includes(cwd) && (p.server.primary() || req.server.is_some())
                    } else if let Some(pos) = &point {
                        if let Some(f) = file(&pos.uri) {
                            p.files.contains(&f)
                                || p.server.id == KOTLIN
                                    && f.extension().is_some_and(|e| e == JAVA_LANG)
                                    && matches!(
                                        req.command,
                                        Command::Refs | Command::Impl | Command::Callers
                                    )
                                    && projects
                                        .iter()
                                        .any(|q| q.root == p.root && q.files.contains(&f))
                        } else {
                            p.includes(cwd)
                                && matches!(
                                    (p.server.id.as_str(), pos.uri.split(':').next()),
                                    (JAVA, Some("jdt"))
                                        | (KOTLIN, Some("kotlin-analyzer-library"))
                                        | (IDEA, Some("jar" | "jrt"))
                                )
                        }
                    } else {
                        p.includes(cwd)
                    }
            })
            .cloned()
            .collect::<Projects>();
        if req.command == Command::Languages {
            let entries = selected
                .iter()
                .map(|p| json!({"root":p.root,"server":p.server.id,"languages":p.languages}))
                .collect::<Vec<_>>();
            report.data = json!({"projects":entries});
            return Ok(vec![report]);
        }
        if !matches!(req.command, Command::Start | Command::Check) {
            if point.is_none() {
                if req.server.is_none() && selected.iter().any(|p| p.server.primary()) {
                    selected.retain(|p| p.server.primary())
                }
                if selected
                    .iter()
                    .any(|p| p.marked && cwd.starts_with(&p.root))
                {
                    let closest = selected
                        .iter()
                        .filter(|p| p.marked && cwd.starts_with(&p.root))
                        .map(|p| p.root.components().count())
                        .max();
                    selected.retain(|p| {
                        p.marked
                            && cwd.starts_with(&p.root)
                            && Some(p.root.components().count()) == closest
                    })
                }
                if req.input()?.contains('#') && selected.iter().any(|p| p.server.jvm()) {
                    selected.retain(|p| p.server.jvm())
                }
            }
            if req.server.is_none() && !matches!(req.command, Command::Def | Command::Refs) {
                selected.retain(|p| p.server.id != VUE)
            }
            ensure!(!selected.is_empty(), "{} {}", msg::NO_PROJECT, req.input()?);
        }
        let mut groups = BTreeMap::<PathBuf, Projects>::new();
        for p in selected {
            groups.entry(p.root.clone()).or_default().push(p);
        }
        let mut reports = join_all(groups.into_iter().map(|(root, items)| {
            let task = Task {
                code: self,
                projects: &projects,
                req,
                progress: &progress,
                root,
                items,
            };
            task.run(point.as_ref(), &changes)
        }))
        .await;
        if req.command == Command::Check {
            let skipped=changes.iter().filter(|f|f.is_file()&&!projects.iter().any(|p|req.matches(&p.server.id)&&p.files.contains(*f)))
       .filter_map(|f|self.cfg.servers.iter().find(|s|req.matches(&s.id)&&s.lang(f).is_some()).map(|s|json!({
         "path":crate::workspace::portable(f.strip_prefix(&self.root).unwrap_or(f)),"server":s.id,"language":s.lang(f),"reason":msg::NO_MARKER}))).collect::<Vec<_>>();
            if !skipped.is_empty() {
                report.data = json!({"files":skipped});
                report.status = State::Partial;
                reports.push(report)
            }
        }
        Ok(reports)
    }
}
struct Task<'a> {
    code: &'a Code,
    projects: &'a Projects,
    req: &'a Query,
    progress: &'a Progress,
    root: PathBuf,
    items: Projects,
}
impl Task<'_> {
    async fn get(&self, p: &Arc<Project>) -> Result<pool::Service> {
        self.code
            .pool
            .get(p.clone(), self.projects, &self.code.cfg, self.progress)
            .await
    }
    fn candidates(&self, point: &Point, supplement: bool) -> Projects {
        let Some(path) = file(&point.uri) else {
            return self.items.clone();
        };
        self.items
            .iter()
            .filter(|p| {
                p.server.lang(&path).is_some()
                    || supplement
                        && p.server.id == KOTLIN
                        && path.extension().is_some_and(|ext| ext == JAVA_LANG)
            })
            .cloned()
            .collect()
    }
}
