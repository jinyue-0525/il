use super::config::{BUILDS, CARGO, Config, GRADLE, PACKAGE, POM, Server};
use crate::{
    messages as msg,
    workspace::{GIT, portable},
};
use anyhow::{Result, ensure};
use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use il_lsp::{Change, ChangeKind};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use parking_lot::Mutex;
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
};

const EXCLUDED: [&str; 16] = [
    GIT,
    "node_modules",
    "build",
    "target",
    "dist",
    "vendor",
    ".gradle",
    ".idea",
    ".venv",
    "__pycache__",
    ".next",
    ".nuxt",
    "coverage",
    "out",
    "venv",
    ".cache",
];
#[derive(Debug)]
pub struct Project {
    pub root: PathBuf,
    pub server: Arc<Server>,
    pub files: BTreeSet<PathBuf>,
    pub languages: BTreeMap<String, usize>,
    pub marked: bool,
}
impl Project {
    pub fn includes(&self, cwd: &Path) -> bool {
        self.root.starts_with(cwd)
            || cwd.starts_with(&self.root)
                && self
                    .files
                    .range(cwd.to_owned()..)
                    .next()
                    .is_some_and(|f| f.starts_with(cwd))
    }
    /// Deleted files are no longer listed.
    pub fn owns(&self, path: &Path) -> bool {
        self.files.contains(path)
            || !path.is_file() && path.starts_with(&self.root) && self.server.lang(path).is_some()
    }
}
pub type Projects = Vec<Arc<Project>>;

pub(super) fn excluded(path: &Path) -> bool {
    path.iter()
        .filter_map(|p| p.to_str())
        .any(|s| EXCLUDED.contains(&s))
}
fn git(root: &Path, args: &[&str]) -> Result<Vec<PathBuf>> {
    let output = Command::new("git").current_dir(root).args(args).output()?;
    ensure!(
        output.status.success(),
        "{} {}",
        msg::NOT_GIT,
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(String::from_utf8(output.stdout)?
        .split('\0')
        .filter(|p| !p.is_empty() && !excluded(Path::new(p)))
        .map(|f| root.join(f))
        .collect())
}
/// Files that differ from the last commit, including deleted ones.
pub fn changed(root: &Path) -> Result<BTreeSet<PathBuf>> {
    let mut files = git(
        root,
        &["diff", "--cached", "--name-only", "--no-renames", "-z"],
    )?;
    files.extend(git(
        root,
        &[
            "ls-files",
            "--modified",
            "--others",
            "--exclude-standard",
            "-z",
        ],
    )?);
    Ok(files.into_iter().collect())
}
// Untracked files have no committed version.
pub fn original(root: &Path, path: &Path) -> Result<Option<String>> {
    let relative = portable(path.strip_prefix(root)?);
    let output = Command::new("git")
        .current_dir(root)
        .args(["show", &format!("HEAD:./{relative}")])
        .output()?;
    Ok(output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned()))
}
fn inventory(root: &Path) -> Result<BTreeSet<PathBuf>> {
    if root.join(GIT).exists() {
        return Ok(git(
            root,
            &[
                "ls-files",
                "--cached",
                "--others",
                "--exclude-standard",
                "-z",
            ],
        )?
        .into_iter()
        .filter(|p| p.is_file())
        .collect());
    }
    let walker = ignore::WalkBuilder::new(root)
        .hidden(false)
        .filter_entry(|e| !excluded(Path::new(e.file_name())))
        .build();
    let mut files = BTreeSet::new();
    for e in walker {
        let e = e?;
        if e.file_type().is_some_and(|t| t.is_file()) {
            files.insert(e.into_path());
        }
    }
    Ok(files)
}

#[derive(Default, Deserialize)]
struct Modules {
    #[serde(default)]
    module: Vec<String>,
}
#[derive(Deserialize)]
struct Pom {
    #[serde(default)]
    modules: Modules,
}
#[derive(Deserialize)]
struct Manifest {
    workspace: Option<Members>,
}
#[derive(Deserialize)]
struct Members {
    #[serde(default)]
    members: Vec<String>,
    #[serde(default)]
    exclude: Vec<String>,
}
#[derive(Deserialize)]
struct Package {
    workspaces: Option<serde_json::Value>,
}
fn patterns(names: &[String]) -> Result<GlobSet> {
    let mut builder = GlobSetBuilder::new();
    for name in names {
        builder.add(
            GlobBuilder::new(name.trim_end_matches('/'))
                .literal_separator(true)
                .build()?,
        );
    }
    Ok(builder.build()?)
}

fn roots(root: &Path, files: &BTreeSet<PathBuf>, cfg: &Config) -> Result<Projects> {
    let mut parents = HashMap::new();
    for pom in files.iter().filter(|p| p.ends_with(POM)) {
        let Some(dir) = pom.parent() else { continue };
        let project: Pom = quick_xml::de::from_str(&fs::read_to_string(pom)?)?;
        for module in project.modules.module {
            parents.insert(dir.join(module), dir);
        }
    }
    let mut workspaces = HashMap::new();
    for file in files.iter().filter(|p| p.ends_with(CARGO)) {
        let manifest: Manifest = toml::from_str(&fs::read_to_string(file)?)?;
        if let Some(members) = manifest.workspace
            && let Some(dir) = file.parent()
        {
            workspaces.insert(
                dir,
                (patterns(&members.members)?, patterns(&members.exclude)?),
            );
        }
    }
    // Repositories may keep malformed manifests as fixtures. Those declare no workspace.
    let packages = files
        .iter()
        .filter(|p| p.ends_with(PACKAGE))
        .filter(|p| {
            fs::read(p).is_ok_and(|text| {
                serde_json::from_slice::<Package>(&text).is_ok_and(|p| p.workspaces.is_some())
            })
        })
        .filter_map(|p| p.parent())
        .collect::<Vec<_>>();
    let mut projects = vec![];
    for server in &cfg.servers {
        let marked = files
            .iter()
            .filter(|p| p.file_name().is_some_and(|f| server.roots.is_match(f)))
            .filter_map(|p| p.parent())
            .collect::<HashSet<_>>();
        let priority = patterns(&server.workspace_markers)?;
        let mut outer = files
            .iter()
            .filter(|p| p.file_name().is_some_and(|f| priority.is_match(f)))
            .filter_map(|p| p.parent())
            .collect::<HashSet<_>>();
        if server.markers.iter().any(|m| m == PACKAGE) {
            outer.extend(&packages);
        }
        let mut by_root = BTreeMap::new();
        for file in files {
            let Some(lang) = server.lang(file) else {
                continue;
            };
            if file.extension().is_some_and(|e| e == "kts") && server.build(file) {
                continue;
            }
            let mut project_root = file
                .ancestors()
                .skip(1)
                .find(|p| !server.auxiliary && marked.contains(p))
                .unwrap_or(root);
            if let Some(parent) = project_root.ancestors().find(|p| outer.contains(p)) {
                project_root = parent;
            }
            if server.markers.iter().any(|m| m == CARGO) {
                let member = project_root;
                for dir in member.ancestors().skip(1) {
                    if let Some((include, exclude)) = workspaces.get(dir) {
                        let relative = member.strip_prefix(dir)?;
                        if include.is_match(relative) && !exclude.is_match(relative) {
                            project_root = dir;
                        }
                        break;
                    }
                }
            }
            if server.jvm() {
                if let Some(gradle) = file
                    .ancestors()
                    .skip(1)
                    .find(|p| GRADLE.iter().any(|f| files.contains(&p.join(f))))
                {
                    project_root = gradle
                }
                while let Some(parent) = parents.get(project_root) {
                    if !project_root.starts_with(parent) || project_root == *parent {
                        break;
                    }
                    project_root = parent;
                }
            }
            let p = by_root.entry(project_root).or_insert_with(|| Project {
                root: project_root.into(),
                server: server.clone(),
                files: BTreeSet::new(),
                languages: BTreeMap::new(),
                marked: marked.contains(project_root),
            });
            p.files.insert(file.clone());
            *p.languages.entry(lang.to_owned()).or_default() += 1;
        }
        projects.extend(by_root.into_values().map(Arc::new));
    }
    Ok(projects)
}
pub struct Index {
    root: PathBuf,
    files: BTreeSet<PathBuf>,
    projects: Projects,
    dirty: Arc<Mutex<HashSet<PathBuf>>>,
    _watch: RecommendedWatcher,
    #[cfg(target_os = "macos")]
    events: super::events::Events,
}
impl Index {
    pub fn new(root: &Path, cfg: &Config) -> Result<Self> {
        let dirty = Arc::new(Mutex::new(HashSet::new()));
        let queue = dirty.clone();
        let base = root.to_owned();
        let mut watcher =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                let mut pending = queue.lock();
                match event {
                    Ok(event) if !event.need_rescan() => pending.extend(
                        event
                            .paths
                            .into_iter()
                            .filter(|p| p.strip_prefix(&base).is_ok_and(|r| !excluded(r))),
                    ),
                    _ => {
                        pending.insert(base.clone());
                    }
                }
            })?;
        watcher.watch(root, RecursiveMode::Recursive)?;
        let files = inventory(root)?;
        let projects = roots(root, &files, cfg)?;
        Ok(Self {
            #[cfg(target_os = "macos")]
            events: super::events::Events::new(root, &files, cfg)?,
            root: root.into(),
            files,
            projects,
            dirty,
            _watch: watcher,
        })
    }
    pub fn snapshot(&mut self, cfg: &Config) -> Result<(Projects, Vec<Change>)> {
        let mut paths = std::mem::take(&mut *self.dirty.lock());
        #[cfg(target_os = "macos")]
        self.events.collect(&self.files, &mut paths)?;
        if paths.is_empty() {
            return Ok((self.projects.clone(), vec![]));
        }
        let mut refresh = false;
        let mut changes = vec![];
        let mut added = vec![];
        for dir in paths.iter().filter(|p| p.is_dir()) {
            let new = inventory(dir)?;
            added.extend(new.iter().filter(|p| !self.files.contains(*p)).cloned());
            added.extend(
                self.files
                    .range(dir.to_owned()..)
                    .take_while(|p| p.starts_with(dir))
                    .filter(|p| !new.contains(*p))
                    .cloned(),
            );
        }
        paths.extend(added);
        let unseen = paths
            .iter()
            .filter(|p| p.is_file() && !self.files.contains(*p))
            .collect::<Vec<_>>();
        if !unseen.is_empty() && self.root.join(GIT).exists() {
            let mut args = vec![
                "ls-files",
                "--cached",
                "--others",
                "--exclude-standard",
                "-z",
                "--",
            ];
            let names = unseen
                .iter()
                .filter_map(|p| p.strip_prefix(&self.root).ok().map(portable))
                .collect::<Vec<_>>();
            args.extend(names.iter().map(String::as_str));
            let allowed = git(&self.root, &args)?.into_iter().collect::<HashSet<_>>();
            paths.retain(|p| !p.is_file() || self.files.contains(p) || allowed.contains(p));
        }
        #[cfg(target_os = "macos")]
        self.events.refresh(&paths, cfg)?;
        for file in paths {
            if file.is_dir() {
                continue;
            }
            let kind = if file.is_file() {
                if self.files.insert(file.clone()) {
                    refresh = true;
                    ChangeKind::Created
                } else {
                    ChangeKind::Changed
                }
            } else if self.files.remove(&file) {
                refresh = true;
                ChangeKind::Deleted
            } else {
                let deleted = self
                    .files
                    .range(file.clone()..)
                    .take_while(|f| f.starts_with(&file))
                    .cloned()
                    .collect::<Vec<_>>();
                for f in deleted {
                    self.files.remove(&f);
                    refresh = true;
                    changes.push(Change {
                        file: f,
                        kind: ChangeKind::Deleted,
                    });
                }
                continue;
            };
            refresh |= file.ends_with(POM)
                || file.ends_with(CARGO)
                || file.ends_with(PACKAGE)
                || BUILDS.iter().any(|name| file.ends_with(name));
            changes.push(Change { file, kind });
        }
        if refresh {
            self.projects = roots(&self.root, &self.files, cfg)?;
        }
        Ok((self.projects.clone(), changes))
    }
}
