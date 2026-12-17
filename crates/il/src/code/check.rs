use super::{
    Task,
    config::TS,
    files::{self, Project},
    pool::Service,
    query::{References, references},
    scan::{parallel, source},
    symbols::{Hit, Point, contains, resolve},
    typescript::{self, Change, EXTRA_PROJECTS, Unknown},
};
use crate::{
    cli::{Command, Report},
    messages as msg,
    workspace::{file, portable, uri},
};
use anyhow::{Context, Result, anyhow};
use futures::{StreamExt, future::join_all, stream};
use il_installer::JAVA;
use il_lsp::Feature;
use il_symbols::{Changes, Declaration, changes, declarations, mentions, modules::Reach};
use serde_json::{Value, json};
use std::{
    collections::{BTreeSet, HashMap},
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::task::spawn_blocking;

const ERROR: &str = "error";
const LEVELS: [&str; 5] = ["info", ERROR, "warning", "info", "hint"];
/// Requests in flight keep a server busy without flooding it.
const REQUESTS: usize = 8;

/// A committed file whose declarations changed.
struct Edit {
    path: PathBuf,
    uri: String,
    before: String,
    after: String,
    changes: Changes,
}

impl Edit {
    /// Changes that other scripts may see.
    fn exposed(&self) -> impl Iterator<Item = Change> {
        let Changes {
            removed,
            reshaped,
            altered,
            ..
        } = &self.changes;
        let list = |items: &[Declaration], text: &str, narrow: bool| {
            let change = |declaration: &Declaration| Change {
                path: self.path.clone(),
                text: text.to_owned(),
                declaration: declaration.clone(),
                narrow,
            };
            items.iter().map(change).collect::<Vec<_>>()
        };
        list(removed, &self.before, false)
            .into_iter()
            .chain(list(reshaped, &self.after, false))
            .chain(list(altered, &self.before, true))
    }
}

impl Task<'_> {
    pub(super) async fn check(&self, paths: &BTreeSet<PathBuf>, report: &mut Report) {
        let examined = join_all(self.items.iter().map(|p| self.examine(p, paths))).await;
        let mut files = vec![];
        for (rows, part) in examined {
            files.extend(rows);
            report.problems.extend(part.problems);
        }
        let dependents = files.iter().filter(|row| row["dependent"] == true).count();
        if dependents > 0 {
            report.notes.push(msg::dependents(dependents));
        }
        report.data = json!({"files":files});
    }

    async fn examine(&self, p: &Arc<Project>, paths: &BTreeSet<PathBuf>) -> (Vec<Value>, Report) {
        let mut report = Report::new(Command::Check, self.root.clone());
        let (edited, deleted) = paths
            .iter()
            .filter(|path| p.owns(path))
            .cloned()
            .partition::<Vec<_>, _>(|path| path.is_file());
        let outcomes = async {
            let mut service = self.get(p).await?;
            inspect(&mut service, &self.root, &edited, deleted, &mut report).await
        }
        .await
        .unwrap_or_else(|e| {
            let failed = |path: &PathBuf| (path.clone(), false, Err(anyhow!("{e:#}")));
            edited.iter().map(failed).collect()
        });
        let rows = outcomes
            .into_iter()
            .map(|(path, dependent, outcome)| {
                let name = portable(path.strip_prefix(&self.root).unwrap_or(&path));
                let mut row = json!({"path":name,"language":p.server.lang(&path),"server":p.server.id,"dependent":dependent});
                match outcome {
                    Ok(mut issues) => {
                        // Other issues in unchanged files are old news.
                        issues.retain(|issue| !dependent || issue["severity"] == ERROR);
                        row["issues"] = json!(issues);
                    }
                    Err(e) => {
                        row["reason"] = json!(format!("{e:#}"));
                        report.problem(&p.server.id, e);
                    }
                }
                row
            })
            .collect();
        (rows, report)
    }
}

/// A file, whether it only depends on a change, and its issues.
type Outcome = (PathBuf, bool, Result<Vec<Value>>);

async fn inspect(
    service: &mut Service,
    root: &Path,
    edited: &[PathBuf],
    deleted: Vec<PathBuf>,
    report: &mut Report,
) -> Result<Vec<Outcome>> {
    let mut dependents = BTreeSet::new();
    if service.project.server.parsed() {
        match affected(service, root, edited, deleted, report).await {
            Ok(files) => dependents = files,
            Err(e) => report.problem(service.id(), e),
        }
    }
    let session = service.session()?;
    // Each TypeScript project holds a complete program, so the last ones are closed again.
    let passing = if service.id() == TS {
        let projects = session.unloaded_projects(&dependents).into_values();
        projects.skip(EXTRA_PROJECTS).collect::<Vec<_>>()
    } else {
        vec![]
    };
    dependents.retain(|path| !passing.iter().any(|files| files.contains(path)));
    let mut outcomes = diagnose(service, root, edited, false).await;
    let lasting = dependents.into_iter().collect::<Vec<_>>();
    outcomes.extend(diagnose(service, root, &lasting, true).await);
    for files in passing {
        outcomes.extend(diagnose(service, root, &files, true).await);
        for path in &files {
            session.hide(&uri(path)?)?;
        }
    }
    Ok(outcomes)
}

/// What the sources tell about a change before a server is asked.
#[derive(Default)]
struct Plan {
    edits: Vec<Edit>,
    /// Files that can refer to a changed name. Only complete for Java.
    mentions: HashMap<String, Vec<PathBuf>>,
    /// Files that name a deleted declaration.
    broken: Vec<PathBuf>,
}

/// Generated accessors change the case of the first letter.
fn tail(name: &str) -> &str {
    let mut letters = name.chars();
    letters.next();
    letters.as_str()
}

fn plan(project: &Project, root: &Path, edited: &[PathBuf], deleted: &[PathBuf]) -> Result<Plan> {
    let language = |path: &Path| project.server.lang(path).unwrap_or_default();
    // Other imports of a deleted script still name its declarations.
    let paths = edited
        .iter()
        .chain(deleted.iter().filter(|_| !project.server.jvm()));
    let edits = parallel(&paths.collect::<Vec<_>>(), |path| {
        // Nothing relied on a file without a committed version.
        let Some(before) = files::original(root, path)? else {
            return Ok(vec![]);
        };
        let after = if deleted.contains(path) {
            String::new()
        } else {
            source(path)?
        };
        let changes = changes(language(path), &before, &after)?;
        Ok(vec![Edit {
            path: path.to_path_buf(),
            uri: uri(path)?,
            before,
            after,
            changes,
        }])
    })?;
    if !project.server.jvm() {
        return Ok(Plan {
            edits,
            ..Plan::default()
        });
    }
    let gone = parallel(deleted, |path| {
        let before = files::original(root, path)?.unwrap_or_default();
        let found = declarations(language(path), &before)?;
        let nested = |d: &Declaration| {
            let mut others = found.iter().filter(|other| other.range != d.range);
            others.any(|other| contains(other.range, d.position))
        };
        let outer = found.iter().filter(|d| !nested(d));
        Ok(outer.map(|d| d.name.clone()).collect())
    })?;
    let names = edits
        .iter()
        .filter(|_| project.server.id == JAVA)
        .flat_map(|edit| &edit.changes.removed)
        .map(|d| d.name.as_str())
        .collect::<BTreeSet<_>>();
    if gone.is_empty() && names.is_empty() {
        return Ok(Plan {
            edits,
            ..Plan::default()
        });
    }
    let others = project
        .files
        .iter()
        .filter(|path| !edited.contains(path))
        .collect::<Vec<_>>();
    let scanned = parallel(&others, |path| {
        let text = source(path)?;
        let broken = gone.iter().any(|name| mentions(&text, name));
        let named = names.iter().filter(|name| text.contains(tail(name)));
        Ok(vec![(*path, broken, named.copied().collect::<Vec<_>>())])
    })?;
    let mut mentions = names
        .iter()
        .map(|name| (name.to_string(), vec![]))
        .collect::<HashMap<_, _>>();
    let mut broken = vec![];
    for (path, orphan, named) in scanned {
        if orphan {
            broken.push(path.clone());
        }
        for name in named {
            mentions
                .entry(name.to_owned())
                .or_default()
                .push(path.clone());
        }
    }
    Ok(Plan {
        edits,
        mentions,
        broken,
    })
}

/// Unchanged files that rely on something that the edits removed, changed or now require.
async fn affected(
    service: &mut Service,
    root: &Path,
    edited: &[PathBuf],
    deleted: Vec<PathBuf>,
    report: &mut Report,
) -> Result<BTreeSet<PathBuf>> {
    let project = service.project.clone();
    let keep = |path: &PathBuf| project.files.contains(path) && !edited.contains(path);
    let Plan {
        edits,
        mentions,
        broken,
    } = {
        let (project, root) = (project.clone(), root.to_owned());
        let (edited, deleted) = (edited.to_vec(), deleted.clone());
        spawn_blocking(move || plan(&project, &root, &edited, &deleted)).await??
    };
    let mut found = broken.into_iter().collect::<BTreeSet<_>>();
    if service.id() == TS {
        let changes = edits.iter().flat_map(Edit::exposed).collect::<Vec<_>>();
        if !changes.is_empty() || !deleted.is_empty() {
            found.extend(typescript::dependents(service, changes, deleted).await?);
            found.retain(keep);
        }
    }
    {
        // Old positions only exist while the server sees the old sources.
        let session = service.session()?.clone();
        let _overlays = edits
            .iter()
            .filter(|edit| !edit.changes.removed.is_empty() && edited.contains(&edit.path))
            .map(|edit| session.overlay(&edit.uri, edit.before.clone(), edit.after.clone()))
            .collect::<Result<Vec<_>>>()?;
        for edit in edits.iter().filter(|edit| edited.contains(&edit.path)) {
            for declaration in &edit.changes.removed {
                if mentions
                    .get(&declaration.name)
                    .is_some_and(|files| files.iter().all(|path| found.contains(path)))
                {
                    continue;
                }
                let hit = Hit::named(&project, &edit.uri, declaration);
                found.extend(users(service, &hit, report).await?.into_iter().filter(keep));
                if project.server.jvm() && declaration.is_callable() {
                    found.extend(heirs(service, &hit).await?.into_iter().filter(keep));
                }
            }
        }
    }
    for edit in &edits {
        for declaration in &edit.changes.extended {
            let hit = Hit::named(&project, &edit.uri, declaration);
            found.extend(heirs(service, &hit).await?.into_iter().filter(keep));
        }
        for declaration in &edit.changes.reshaped {
            let hit = Hit::named(&project, &edit.uri, declaration);
            found.extend(users(service, &hit, report).await?.into_iter().filter(keep));
        }
    }
    if service.id() == TS && !found.is_empty() {
        let unknown = Unknown {
            uninstalled: typescript::uninstalled(service, found.clone()).await?,
            ..Unknown::default()
        };
        found.retain(|path| !unknown.uninstalled.contains(path));
        unknown.report(service, report);
    }
    Ok(found)
}

/// Files that refer to a declaration.
async fn users(service: &mut Service, hit: &Hit, report: &mut Report) -> Result<Vec<PathBuf>> {
    // The import graph has already followed the others.
    if service.id() == TS && typescript::reach(service, &hit.point).await? != Reach::Member {
        return Ok(vec![]);
    }
    let References { sites, unknown, .. } = references(service, hit, report).await?;
    let sites = sites.iter().filter_map(|(site, _)| file(&site.uri));
    // Their own diagnostics tell whether they use the member.
    let unknown = unknown
        .unloaded
        .concat()
        .into_iter()
        .chain(unknown.uninstalled);
    Ok(sites.chain(unknown).collect())
}

/// Files that implement or override a declaration.
async fn heirs(service: &mut Service, hit: &Hit) -> Result<Vec<PathBuf>> {
    let hits = resolve(service, &hit.point, Feature::Impl, false).await?;
    Ok(hits.iter().filter_map(|hit| file(&hit.point.uri)).collect())
}

async fn diagnose(
    service: &Service,
    root: &Path,
    files: &[PathBuf],
    dependent: bool,
) -> Vec<Outcome> {
    let tasks = files
        .iter()
        .map(|path| async move { (path.clone(), dependent, issues(service, root, path).await) })
        .collect::<Vec<_>>();
    stream::iter(tasks).buffered(REQUESTS).collect().await
}

async fn issues(service: &Service, root: &Path, path: &Path) -> Result<Vec<Value>> {
    let uri = uri(path)?;
    let diagnostics = service.session()?.diagnose(&uri).await?;
    diagnostics
        .iter()
        .map(|d| {
            let position = serde_json::from_value(d["range"]["start"].clone())?;
            let at = Point {
                uri: uri.clone(),
                position,
            };
            let level = d["severity"].as_u64().unwrap_or_default() as usize;
            let message = d["message"]
                .as_str()
                .or_else(|| d["message"]["value"].as_str())
                .context(msg::UNAVAILABLE)?;
            let mut issue =
                json!({"location":at.location(root),"severity":LEVELS[level],"message":message});
            if let Some(code) = d.get("code") {
                issue["code"] = code.clone()
            }
            Ok(issue)
        })
        .collect()
}
