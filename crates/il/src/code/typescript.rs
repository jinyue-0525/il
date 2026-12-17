use super::{
    config::PACKAGE,
    files::Project,
    pool::Service,
    scan::{parallel, source},
    symbols::{Hit, Point, contains, extract, read},
};
use crate::{
    cli::Report,
    messages as msg,
    workspace::{file, portable, uri},
};
use anyhow::{Context, Result};
use il_lsp::NotReady;
use il_symbols::{
    Declaration, call_sites, declarations, mentions,
    modules::{self, DEFAULT, Imported, Module, Reach},
};
use lsp_types::{Position, Range};
use oxc_resolver::{ResolveOptions, Resolver, TsconfigDiscovery};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

/// Each loaded project holds a complete program in tsserver, so a query may only add a few.
pub(super) const EXTRA_PROJECTS: usize = 4;
const EXTENSIONS: [&str; 10] = [
    ".ts", ".tsx", ".mts", ".cts", ".d.ts", ".vue", ".js", ".jsx", ".mjs", ".cjs",
];
const CONDITIONS: [&str; 3] = ["types", "import", "default"];
const FIELDS: [&str; 4] = ["types", "typings", "module", "main"];

#[derive(Deserialize)]
struct Manifest {
    name: Option<String>,
}

type Target = (PathBuf, String, Option<String>);

/// A module that uses the target, directly or through a local binding.
struct Usage {
    file: PathBuf,
    position: Option<Position>,
    local: Option<String>,
    member: Option<String>,
}

/// Import graph of one JavaScript workspace. ES modules bind names statically, so uses of an
/// export in other packages are known without loading their TypeScript projects.
pub struct Modules {
    entries: HashMap<PathBuf, Module>,
    packages: HashMap<String, PathBuf>,
    resolver: Resolver,
    resolved: HashMap<(PathBuf, String), Resolved>,
}

#[derive(Clone, Default)]
struct Resolved {
    file: Option<PathBuf>,
    /// Found in the workspace although the importing package has not installed it.
    missing: bool,
}

impl Modules {
    fn new(project: &Project) -> Self {
        let dirs = project
            .files
            .iter()
            .flat_map(|f| {
                f.ancestors()
                    .skip(1)
                    .take_while(|dir| dir.starts_with(&project.root))
            })
            .collect::<BTreeSet<_>>();
        let packages = dirs
            .into_iter()
            .filter_map(|dir| {
                let text = fs::read(dir.join(PACKAGE)).ok()?;
                let manifest = serde_json::from_slice::<Manifest>(&text).ok()?;
                Some((manifest.name?, dir.to_owned()))
            })
            .collect();
        let list = |items: &[&str]| items.iter().map(|item| item.to_string()).collect();
        Self {
            entries: HashMap::new(),
            packages,
            resolver: Resolver::new(ResolveOptions {
                tsconfig: Some(TsconfigDiscovery::Auto),
                extensions: list(&EXTENSIONS),
                condition_names: list(&CONDITIONS),
                main_fields: list(&FIELDS),
                extension_alias: vec![
                    (".js".into(), list(&[".ts", ".tsx", ".d.ts", ".js"])),
                    (".mjs".into(), list(&[".mts", ".mjs"])),
                ],
                ..Default::default()
            }),
            resolved: HashMap::new(),
        }
    }

    pub fn forget(&mut self, file: &Path) {
        self.entries.remove(file);
        self.resolved.clear();
        self.resolver.clear_cache();
    }

    fn refresh(&mut self, project: &Project) -> Result<()> {
        self.entries.retain(|path, _| project.files.contains(path));
        let missing = project
            .files
            .iter()
            .filter(|path| !self.entries.contains_key(*path))
            .collect::<Vec<_>>();
        let parsed = parallel(&missing, |path| {
            let language = project.server.lang(path).unwrap_or_default();
            let module = modules::module(language, &source(path)?)?;
            Ok(vec![(path.to_path_buf(), module)])
        })?;
        self.entries.extend(parsed);
        Ok(())
    }

    fn resolve(&mut self, from: &Path, request: &str) -> Resolved {
        let key = (from.parent().unwrap_or(from).to_owned(), request.to_owned());
        if let Some(known) = self.resolved.get(&key) {
            return known.clone();
        }
        let linked = self.resolver.resolve_file(from, request).ok();
        let missing = linked.is_none();
        let found = linked.or_else(|| {
            let dir = self.packages.get(package(request))?;
            self.resolver.resolve(dir, request).ok()
        });
        let result = Resolved {
            missing: missing && found.is_some(),
            file: found.map(|found| found.into_path_buf()),
        };
        self.resolved.insert(key, result.clone());
        result
    }

    /// Whether tsserver lacks types in a file because workspace packages are not installed.
    fn untyped(&mut self, file: &Path) -> bool {
        let requests = self.entries.get(file).map(|module| {
            module
                .requests()
                .filter(|request| self.packages.contains_key(package(request)))
                .cloned()
                .collect::<Vec<_>>()
        });
        requests
            .unwrap_or_default()
            .iter()
            .any(|request| self.resolve(file, request).missing)
    }

    /// Binds the imports of deleted files to them again and returns the importing files.
    fn restore(&mut self, deleted: &[PathBuf]) -> Vec<PathBuf> {
        let entries = std::mem::take(&mut self.entries);
        let mut found = vec![];
        for (file, module) in &entries {
            for request in module.requests() {
                // A directory stands for its index file in an import.
                let Some(target) = deleted.iter().find(|path| {
                    let names = [Some(path.as_path()), path.parent()];
                    names
                        .into_iter()
                        .flatten()
                        .filter_map(|path| path.file_name()?.to_str())
                        .any(|name| stem(name) == stem(request))
                }) else {
                    continue;
                };
                // Files of one directory share a resolution, so it may be restored already.
                let resolved = self.resolve(file, request).file;
                if resolved.is_none_or(|path| path == *target) {
                    let dir = file.parent().unwrap_or(file).to_owned();
                    let lost = Resolved {
                        file: Some(target.clone()),
                        missing: false,
                    };
                    self.resolved.insert((dir, request.clone()), lost);
                    found.push(file.clone());
                }
            }
        }
        self.entries = entries;
        found
    }

    /// Every use of the exported names, following renames and re-exports, and the files that
    /// may hold others.
    fn usages(&mut self, origin: &Path, names: &[String]) -> (Vec<Usage>, BTreeSet<PathBuf>) {
        let mut queue = names
            .iter()
            .map(|name| (origin.to_owned(), name.clone(), None))
            .collect::<Vec<Target>>();
        let mut seen = queue.iter().cloned().collect::<HashSet<_>>();
        let mut found = vec![];
        let mut unsure = BTreeSet::new();
        let entries = std::mem::take(&mut self.entries);
        while let Some((target, name, member)) = queue.pop() {
            let mut follow = |file: &Path, name: &str, member: Option<String>| {
                let next = (file.to_owned(), name.to_owned(), member);
                if seen.insert(next.clone()) {
                    queue.push(next);
                }
            };
            let wanted = Imported::Name(name.clone());
            let whole = member.is_none() && name != DEFAULT;
            for (file, module) in &entries {
                if module.broken
                    || module
                        .dynamic
                        .iter()
                        .any(|request| self.resolve(file, request).file.as_ref() == Some(&target))
                {
                    unsure.insert(file.clone());
                }
                for import in &module.imports {
                    let direct = import.name == wanted;
                    if !direct && !(whole && import.name == Imported::All)
                        || self.resolve(file, &import.request).file.as_ref() != Some(&target)
                    {
                        continue;
                    }
                    let member = if direct {
                        member.clone()
                    } else {
                        Some(name.clone())
                    };
                    for export in module.exports.iter().filter(|e| e.local == import.local) {
                        follow(file, &export.name, member.clone());
                    }
                    found.push(Usage {
                        file: file.clone(),
                        position: (direct && member.is_none()).then_some(import.position),
                        local: Some(import.local.clone()),
                        member,
                    });
                }
                for forward in &module.forwards {
                    let direct = forward.name == wanted;
                    if !direct && !(name != DEFAULT && forward.name == Imported::All)
                        || self.resolve(file, &forward.request).file.as_ref() != Some(&target)
                    {
                        continue;
                    }
                    match &forward.exported {
                        None => follow(file, &name, member.clone()),
                        Some(exported) if direct => follow(file, exported, member.clone()),
                        Some(space) if whole => follow(file, space, Some(name.clone())),
                        Some(_) => {}
                    }
                    if direct && member.is_none() {
                        found.push(Usage {
                            file: file.clone(),
                            position: Some(forward.position),
                            local: None,
                            member: None,
                        });
                    }
                }
            }
        }
        self.entries = entries;
        (found, unsure)
    }
}

/// Files in projects without installed dependencies, where every import is an error.
pub(super) async fn uninstalled(
    service: &mut Service,
    files: BTreeSet<PathBuf>,
) -> Result<Vec<PathBuf>> {
    with_modules(service, move |modules, _| {
        Ok(files
            .into_iter()
            .filter(|path| modules.untyped(path))
            .collect())
    })
    .await
}

/// A declaration whose type changed, in the version of the source that has it.
pub(super) struct Change {
    pub path: PathBuf,
    pub text: String,
    pub declaration: Declaration,
    /// Only members changed.
    pub narrow: bool,
}

/// Files that import deleted modules or use changed exports, also through the declarations of
/// other files that are typed by them.
pub(super) async fn dependents(
    service: &mut Service,
    mut changes: Vec<Change>,
    deleted: Vec<PathBuf>,
) -> Result<BTreeSet<PathBuf>> {
    with_modules(service, move |modules, project| {
        let language = |path: &Path| project.server.lang(path).unwrap_or_default();
        let mut found = modules
            .restore(&deleted)
            .into_iter()
            .collect::<BTreeSet<_>>();
        let mut seen = HashSet::new();
        while let Some(change) = changes.pop() {
            let Change {
                path,
                text,
                declaration,
                narrow,
            } = change;
            let Reach::Exported(names) =
                modules::reach(language(&path), &text, declaration.position)?
            else {
                continue;
            };
            let (usages, unsure) = modules.usages(&path, &names);
            if !narrow {
                found.extend(usages.iter().map(|usage| usage.file.clone()));
                found.extend(unsure.into_iter().filter(|path| {
                    !modules.entries[path].broken
                        || source(path)
                            .is_ok_and(|text| names.iter().any(|name| mentions(&text, name)))
                }));
            }
            let followers = parallel(&usages, |usage| {
                let Some(name) = usage.member.as_ref().or(usage.local.as_ref()) else {
                    return Ok(vec![]);
                };
                let text = source(&usage.file)?;
                let found = il_symbols::followers(language(&usage.file), &text, name, narrow)?;
                Ok(found
                    .into_iter()
                    .map(|declaration| Change {
                        path: usage.file.clone(),
                        text: text.clone(),
                        declaration,
                        narrow: false,
                    })
                    .collect())
            })?;
            changes.extend(followers.into_iter().filter(|change| {
                seen.insert((change.path.clone(), change.declaration.signature.clone()))
            }));
        }
        Ok(found)
    })
    .await
}

/// The last part of an import without its extension.
fn stem(request: &str) -> &str {
    let name = request.rsplit('/').next().unwrap_or(request);
    name.split('.').next().unwrap_or(name)
}

/// `@scope/name/path` and `name/path` both belong to the package before the path.
fn package(request: &str) -> &str {
    let parts = if request.starts_with('@') { 2 } else { 1 };
    request
        .match_indices('/')
        .nth(parts - 1)
        .map_or(request, |(end, _)| &request[..end])
}

async fn with_modules<T: Send + 'static>(
    service: &mut Service,
    work: impl FnOnce(&mut Modules, &Project) -> Result<T> + Send + 'static,
) -> Result<T> {
    let project = service.project.clone();
    let cached = service.running()?.modules.take();
    let (modules, result) = tokio::task::spawn_blocking(move || {
        let mut modules = cached.unwrap_or_else(|| Modules::new(&project));
        let result = modules
            .refresh(&project)
            .and_then(|()| work(&mut modules, &project));
        (modules, result)
    })
    .await?;
    service.running()?.modules = Some(modules);
    result
}

fn identifier(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '$')
}

type Site = (Point, Option<String>);

/// Files that mention a member, in projects whose types were not available.
#[derive(Default)]
pub(super) struct Unknown {
    /// By project. Loading all of them at once takes too much memory.
    pub unloaded: Vec<Vec<PathBuf>>,
    pub uninstalled: Vec<PathBuf>,
}

impl Unknown {
    pub fn report(&self, service: &Service, report: &mut Report) {
        let project = &service.project;
        if !self.unloaded.is_empty() {
            let files = relative(
                project,
                self.unloaded.iter().filter_map(|files| files.first()),
            );
            report.problem(service.id(), NotReady(msg::unloaded(&files)).into());
        }
        if !self.uninstalled.is_empty() {
            let files = relative(project, self.uninstalled.iter());
            report.problem(service.id(), NotReady(msg::uninstalled(&files)).into());
        }
    }
}

/// Finds which names expose a declaration to other files.
pub(super) async fn reach(service: &Service, target: &Point) -> Result<Reach> {
    let project = &service.project;
    let Some(language) = file(&target.uri)
        .filter(|path| project.files.contains(path))
        .and_then(|path| project.server.lang(&path))
    else {
        return Ok(Reach::Member);
    };
    let text = read(service, &target.uri).await?.0;
    modules::reach(language, &text, target.position)
}

/// Completes references from the other TypeScript projects, which tsserver does not search.
pub(super) async fn outside(
    service: &mut Service,
    target: &Point,
    report: &mut Report,
) -> Result<(Vec<Site>, Unknown)> {
    match reach(service, target).await? {
        Reach::Local => Ok(Default::default()),
        Reach::Exported(names) => Ok((
            bound(service, target, names, report).await?,
            Unknown::default(),
        )),
        Reach::Member => {
            let text = read(service, &target.uri).await?.0;
            let end = Position::new(target.position.line, u32::MAX);
            let rest = extract(&text, Range::new(target.position, end));
            let name = rest.split(|c| !identifier(c)).next().unwrap_or_default();
            let unknown = load(service, name.to_owned(), report).await?;
            Ok((vec![], unknown))
        }
    }
}

/// References to an export, bound through the import graph.
async fn bound(
    service: &mut Service,
    target: &Point,
    names: Vec<String>,
    report: &mut Report,
) -> Result<Vec<Site>> {
    let origin = file(&target.uri).context(msg::BAD_POSITION)?;
    let session = service.session()?.clone();
    let (sites, unsure) = with_modules(service, move |modules, project| {
        let (usages, mut unsure) = modules.usages(&origin, &names);
        let mut files = BTreeMap::<PathBuf, Vec<Usage>>::new();
        for usage in usages {
            files.entry(usage.file.clone()).or_default().push(usage);
        }
        let files = files.into_iter().collect::<Vec<_>>();
        let sites = parallel(&files, |(path, usages)| {
            let text = source(path)?;
            let language = project.server.lang(path).unwrap_or_default();
            let mut positions = BTreeSet::new();
            for usage in usages {
                positions.extend(usage.position);
                if let Some(local) = &usage.local {
                    let member = usage.member.as_deref();
                    positions.extend(modules::usages(language, &text, local, member)?);
                }
            }
            let lines = text.lines().collect::<Vec<_>>();
            let uri = uri(path)?;
            Ok(positions
                .into_iter()
                .map(|position| {
                    let line = lines.get(position.line as usize);
                    let point = Point {
                        uri: uri.clone(),
                        position,
                    };
                    (point, line.map(|line| line.trim().to_owned()))
                })
                .collect())
        })?;
        unsure.retain(|path| {
            !session.same_typescript_project(&origin, path)
                && source(path).is_ok_and(|text| names.iter().any(|name| mentions(&text, name)))
        });
        Ok((sites, unsure))
    })
    .await?;
    if !unsure.is_empty() {
        let files = relative(&service.project, unsure.iter());
        report.problem(service.id(), NotReady(msg::unconfirmed(&files)).into());
    }
    Ok(sites)
}

/// Loads projects that mention a member, because only types tell which names refer to it.
async fn load(service: &mut Service, name: String, report: &mut Report) -> Result<Unknown> {
    if name.is_empty() {
        return Ok(Unknown::default());
    }
    let session = service.session()?.clone();
    let client = session.clone();
    let (mut projects, uninstalled) = with_modules(service, move |modules, project| {
        let files = project.files.iter().collect::<Vec<_>>();
        let mut mentioned = parallel(&files, |path| {
            let found = mentions(&source(path)?, &name);
            Ok(found.then(|| path.to_path_buf()).into_iter().collect())
        })?
        .into_iter()
        .collect::<BTreeSet<PathBuf>>();
        let untyped = mentioned
            .iter()
            .filter(|path| modules.untyped(path))
            .cloned()
            .collect::<Vec<_>>();
        mentioned.retain(|path| !untyped.contains(path));
        let projects = client
            .unloaded_projects(&mentioned)
            .into_values()
            .collect::<Vec<_>>();
        Ok((projects, untyped))
    })
    .await?;
    let unloaded = projects.split_off(projects.len().min(EXTRA_PROJECTS));
    for path in projects.iter().filter_map(|files| files.first()) {
        if let Err(e) = session.open(&uri(path)?).await {
            report.problem(service.id(), e);
        }
    }
    Ok(Unknown {
        unloaded,
        uninstalled,
    })
}

fn relative<'a>(project: &Project, files: impl Iterator<Item = &'a PathBuf>) -> Vec<String> {
    files
        .map(|path| portable(path.strip_prefix(&project.root).unwrap_or(path)))
        .collect()
}

/// tsserver limits call hierarchies to one project. Other callers are derived from references.
pub(super) fn outside_callers(
    service: &Service,
    target: &Point,
    sites: Vec<Point>,
) -> Result<Vec<(Hit, Point)>> {
    let session = service.session()?;
    let project = &service.project;
    let Some(home) = file(&target.uri) else {
        return Ok(vec![]);
    };
    let mut outside = BTreeMap::<PathBuf, Vec<Point>>::new();
    for site in sites {
        if let Some(path) = file(&site.uri)
            && !session.same_typescript_project(&home, &path)
        {
            outside.entry(path).or_default().push(site);
        }
    }
    let mut callers = vec![];
    for (path, sites) in outside {
        let text = source(&path)?;
        let language = project.server.lang(&path).unwrap_or_default();
        let calls = call_sites(language, &text)?;
        let entries = declarations(language, &text)?;
        for site in sites.into_iter().filter(|s| calls.contains(&s.position)) {
            let caller = entries
                .iter()
                .rev()
                .find(|d| d.is_callable() && contains(d.range, site.position));
            let hit = match caller {
                Some(d) => Hit::named(project, &site.uri, d),
                None => Hit::module(project, &site.uri),
            };
            callers.push((hit, site));
        }
    }
    Ok(callers)
}
