use super::{
    Task,
    config::{JAVA_LANG, TS, VUE, VUE_LANG},
    files,
    pool::Service,
    symbols::{self, Hit, Point, contains, extract, merge, read, resolve},
};
use crate::{
    cli::{Command, Report, State},
    messages as msg,
    workspace::{file, portable, uri},
};
use anyhow::{Context, Result, bail};
use futures::future::{BoxFuture, join_all};
use il_installer::{JAVA, KOTLIN};
use il_lsp::{Feature, Unsupported};
use il_symbols::{Declaration, declarations};
use lsp_types::{
    Position, Range,
    request::{CallHierarchyIncomingCalls, CallHierarchyOutgoingCalls, Request},
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs,
    path::PathBuf,
};

const LEVELS: [&str; 5] = ["info", "error", "warning", "info", "hint"];
const METHOD: &str = "method";
struct Node {
    hit: Hit,
    site: Point,
}
fn values(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}
async fn confirm(service: &mut Service, target: &Hit, site: &Point) -> Result<bool> {
    if service.id() != KOTLIN || target.language != JAVA_LANG {
        return Ok(true);
    }
    let found = resolve(service, site, Feature::Def, false).await?;
    Ok(found.len() == 1 && found[0].point == target.point)
}
async fn references(
    service: &mut Service,
    target: &Hit,
) -> Result<(Vec<(Point, Option<String>)>, bool)> {
    let point = &target.point;
    let s = service.session()?;
    s.require(Feature::Refs)?;
    s.open(&point.uri).await?;
    let refs = if service.id() == TS
        && target.language == VUE_LANG
        && point.position == Position::default()
    {
        s.file_references(&point.uri).await?
    } else {
        let mut params = point.params();
        params["context"] = json!({"includeDeclaration":false});
        s.request(Feature::Refs.method(), params).await?
    };
    let mut hits = vec![];
    let mut missed = false;
    let mut sources = HashMap::new();
    for item in values(&refs) {
        let site = Point::from_item(item)?;
        let range: Range = serde_json::from_value(item["range"].clone())?;
        if point.uri == site.uri && (site == *point || contains(range, point.position)) {
            continue;
        }
        if !confirm(service, target, &site).await? {
            missed = true;
            continue;
        }
        if !sources.contains_key(&site.uri) {
            sources.insert(site.uri.clone(), read(service, &site.uri).await?.0);
        }
        let source = &sources[&site.uri];
        // JDT reports generated accessor sites with the field's range length.
        if let Some(name) = &target.accessor {
            let end = Position::new(site.position.line, u32::MAX);
            let rest = extract(source, Range::new(site.position, end));
            if !rest
                .strip_prefix(name.as_str())
                .is_some_and(|tail| !tail.starts_with(|c: char| c.is_alphanumeric() || c == '_'))
            {
                continue;
            }
        }
        let text = source
            .lines()
            .nth(site.position.line as usize)
            .map(|s| s.trim().to_owned());
        hits.push((site, text));
    }
    Ok((hits, missed))
}
async fn direct(service: &mut Service, target: &Hit, incoming: bool) -> Result<(Vec<Node>, bool)> {
    let s = service.session()?.clone();
    s.require(Feature::Calls)?;
    s.open(&target.point.uri).await?;
    let prepared = s
        .request(Feature::Calls.method(), target.point.params())
        .await?;
    if values(&prepared).next().is_none() {
        bail!(Unsupported(format!(
            "{} {}",
            msg::NO_HIERARCHY,
            target.label(&service.project.root)
        )))
    }
    let method = if incoming {
        CallHierarchyIncomingCalls::METHOD
    } else {
        CallHierarchyOutgoingCalls::METHOD
    };
    let mut nodes = vec![];
    let mut missed = false;
    let mut positions = HashMap::new();
    for item in values(&prepared) {
        let calls = s.request(method, json!({"item":item})).await?;
        for call in values(&calls) {
            let next = &call[if incoming { "from" } else { "to" }];
            let pos = Point {
                uri: next["uri"].as_str().context(msg::BAD_POSITION)?.into(),
                position: serde_json::from_value(next["selectionRange"]["start"].clone())?,
            };
            let resolved = if service.project.server.jvm() && file(&pos.uri).is_some() {
                symbols::at(service, &pos, false).await?
            } else {
                None
            };
            let hit = if let Some(h) = resolved {
                h
            } else {
                let mut hit = Hit::new(&service.project, pos);
                let name = next["name"].as_str().context(msg::NO_RANGE)?;
                hit.signature = if service.project.server.jvm()
                    && let Some(detail) = next["detail"].as_str().filter(|s| !s.is_empty())
                {
                    format!("{detail}#{name}")
                } else {
                    name.into()
                };
                hit.kind = METHOD.into();
                hit
            };
            for value in values(&call["fromRanges"]) {
                let range: Range = serde_json::from_value(value.clone())?;
                let mut site = Point {
                    uri: if incoming {
                        hit.point.uri.clone()
                    } else {
                        item["uri"].as_str().context(msg::BAD_POSITION)?.into()
                    },
                    position: range.start,
                };
                if service.id() == JAVA
                    && let Some(path) = file(&site.uri)
                {
                    let calls = match positions.entry(path) {
                        std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                        std::collections::hash_map::Entry::Vacant(entry) => {
                            let text = fs::read_to_string(entry.key())?;
                            entry.insert(il_symbols::java_call_sites(&text)?)
                        }
                    };
                    if let Some(pos) = calls.get(&range) {
                        site.position = *pos
                    }
                }
                if incoming && !confirm(service, target, &site).await? {
                    missed = true;
                    continue;
                }
                nodes.push(Node {
                    hit: hit.clone(),
                    site,
                })
            }
        }
    }
    Ok((nodes, missed))
}
impl Task<'_> {
    pub(super) async fn run(self, point: Option<&Point>, changes: &BTreeSet<PathBuf>) -> Report {
        let mut report = Report::new(self.req.command, self.root.clone());
        if let Err(e) = self.execute(point, changes, &mut report).await {
            report.problem(self.req.server.as_deref().unwrap_or_default(), e)
        }
        report.finish()
    }
    async fn execute(
        &self,
        point: Option<&Point>,
        changes: &BTreeSet<PathBuf>,
        report: &mut Report,
    ) -> Result<()> {
        let command = self.req.command;
        let mixed = self.items.iter().any(|p| p.server.id == KOTLIN)
            && self.items.iter().any(|p| p.server.id == JAVA);
        if command == Command::Check {
            if mixed {
                report.notes.push(msg::JAVA_MIXED.into())
            }
            let results = join_all(self.items.iter().map(|p| async move {
                let mut session = self.get(p).await;
                let changed = changes
                    .iter()
                    .filter(|f| p.files.contains(*f))
                    .cloned()
                    .collect::<Vec<_>>();
                let mut targets = changed
                    .iter()
                    .map(|f| (f.clone(), false))
                    .collect::<Vec<_>>();
                let mut failure = None;
                if let Ok(service) = &mut session
                    && p.server.jvm()
                {
                    match affected(service, &self.root, &changed).await {
                        Ok(paths) => targets.extend(paths.into_iter().map(|f| (f, true))),
                        Err(e) => failure = Some(e),
                    }
                }
                let mut files = vec![];
                for (path, dependent) in targets {
                    let outcome = match &mut session {
                        Ok(service) => diagnose(service, &path, &self.root).await,
                        Err(e) => Err(anyhow::anyhow!("{e:#}")),
                    };
                    files.push((path, dependent, outcome));
                }
                (p, files, failure)
            }))
            .await;
            let mut files = vec![];
            let mut dependents = 0;
            for (p, rows, failure) in results {
                if let Some(e) = failure {
                    report.problem(&p.server.id, e)
                }
                for (path, dependent, result) in rows {
                    let mut row = json!({"path":portable(path.strip_prefix(&self.root).unwrap_or(&path)),"language":p.server.lang(&path),"server":p.server.id,"dependent":dependent});
                    if dependent {
                        dependents += 1
                    }
                    match result {
                        Ok(issues) => row["issues"] = json!(issues),
                        Err(e) => {
                            row["reason"] = json!(format!("{e:#}"));
                            report.problem(&p.server.id, e)
                        }
                    }
                    files.push(row)
                }
            }
            if dependents > 0 {
                report.notes.push(msg::dependents(dependents))
            }
            report.data = json!({"files":files});
            return Ok(());
        }
        if command == Command::Start {
            for (p, result) in self.items.iter().zip(
                join_all(
                    self.items
                        .iter()
                        .map(|p| async move { self.get(p).await.map(drop) }),
                )
                .await,
            ) {
                if let Err(e) = result {
                    report.problem(&p.server.id, e)
                }
            }
            let services = self
                .code
                .pool
                .status()
                .into_iter()
                .filter(|s| {
                    s["root"] == json!(self.root)
                        && self.items.iter().any(|p| p.server.id == s["id"])
                })
                .collect::<Vec<_>>();
            report.data = json!({"services":services});
            return Ok(());
        }
        if mixed
            && matches!(
                command,
                Command::Refs | Command::Callers | Command::Callees | Command::Impl
            )
        {
            report.notes.push(msg::COVERAGE.into())
        }
        let items = if let Some(pos) = point {
            self.candidates(pos, false)
        } else {
            self.items
                .iter()
                .filter(|p| p.server.id != VUE || self.req.server.is_some())
                .cloned()
                .collect()
        };
        let mut hits = vec![];
        let mut success = false;
        let tasks = items.iter().map(|p| async move {
            let mut service = self.get(p).await?;
            if let Some(pos) = point {
                if matches!(command, Command::Def | Command::Source) {
                    resolve(&mut service, pos, Feature::Def, command == Command::Source).await
                } else {
                    if p.server.jvm()
                        && let Some(d) = symbols::at(&mut service, pos, true).await?
                    {
                        return Ok(vec![d]);
                    }
                    Ok(vec![Hit::new(p, pos.clone())])
                }
            } else {
                symbols::named(&mut service, self.req.input()?, command == Command::Symbol).await
            }
        });
        for (p, result) in items.iter().zip(join_all(tasks).await) {
            match result {
                Ok(list) => {
                    success = true;
                    hits.extend(list)
                }
                Err(e) => report.problem(&p.server.id, e),
            }
        }
        if !success {
            if report.problems.is_empty() {
                bail!(Unsupported(msg::NO_ENGINE.into()))
            }
            return Ok(());
        }
        if point.is_none()
            && hits
                .iter()
                .any(|h| file(&h.point.uri).is_some_and(|p| p.starts_with(&self.root)))
        {
            hits.retain(|h| file(&h.point.uri).is_some_and(|p| p.starts_with(&self.root)))
        }
        let mut hits = merge(hits);
        if hits.is_empty() {
            if command == Command::Source && point.is_some() {
                bail!(Unsupported(msg::NO_RANGE.into()))
            }
            report.status = State::Empty
        }
        let describe = |hit: &Hit| hit.describe(&self.root);
        if command == Command::Symbol {
            report.data = json!({"symbols":hits.iter().map(describe).collect::<Vec<_>>()});
            return Ok(());
        }
        if hits.len() > 1 {
            report.status = State::Ambiguous
        }
        if command == Command::Def {
            report.data = json!({"definitions":hits.iter().map(describe).collect::<Vec<_>>()});
            return Ok(());
        }
        if hits.len() > 1 {
            report.candidates = hits.iter().map(describe).collect();
            return Ok(());
        }
        let Some(mut hit) = hits.pop() else {
            return Ok(());
        };
        let declaration = describe(&hit);
        match command {
            Command::Source => {
                let p = self
                    .items
                    .iter()
                    .find(|p| hit.servers.contains(&p.server.id))
                    .context(msg::NO_ENGINE)?;
                let mut service = self.get(p).await?;
                if hit.range.is_none() && point.is_none() {
                    let mut items = resolve(&mut service, &hit.point, Feature::Def, true).await?;
                    if items.len() > 1 {
                        report.status = State::Ambiguous;
                        report.candidates = items.iter().map(describe).collect();
                        return Ok(());
                    }
                    if let Some(found) = items.pop() {
                        hit = found
                    }
                }
                let range = hit.range.ok_or_else(|| Unsupported(msg::NO_RANGE.into()))?;
                let (text, origin) = read(&service, &hit.point.uri).await?;
                report.data = json!({"declaration":describe(&hit),"origin":origin,"text":extract(&text,range)});
            }
            Command::Refs => {
                let mut refs = BTreeMap::<Point, (Option<String>, Vec<String>)>::new();
                let mut done = false;
                for p in self.candidates(&hit.point, true) {
                    let result = async {
                        let mut s = self.get(&p).await?;
                        references(&mut s, &hit).await
                    }
                    .await;
                    match result {
                        Ok((rows, incomplete)) => {
                            done = true;
                            if incomplete {
                                report.notes.push(msg::OVERLOAD.into())
                            }
                            for (site, text) in rows {
                                refs.entry(site)
                                    .or_insert_with(|| (text, vec![]))
                                    .1
                                    .push(p.server.id.clone())
                            }
                        }
                        Err(e) => report.problem(&p.server.id, e),
                    }
                }
                if !done {
                    return Ok(());
                }
                if refs.is_empty() {
                    report.status = State::Empty
                }
                let count = refs.keys().map(|s| &s.uri).collect::<BTreeSet<_>>().len();
                let rows=refs.into_iter().map(|(site,(text,servers))|json!({"location":site.location(&self.root),"text":text,"servers":servers})).collect::<Vec<_>>();
                report.data =
                    json!({"declaration":declaration,"references":rows,"fileCount":count});
            }
            Command::Impl => {
                let mut found = vec![];
                let mut done = false;
                for p in self.candidates(&hit.point, true) {
                    let result = async {
                        let mut s = self.get(&p).await?;
                        resolve(&mut s, &hit.point, Feature::Impl, false).await
                    }
                    .await;
                    match result {
                        Ok(items) => {
                            done = true;
                            found.extend(items)
                        }
                        Err(e) => report.problem(&p.server.id, e),
                    }
                }
                if !done {
                    return Ok(());
                }
                let rows = merge(found)
                    .iter()
                    .filter(|h| h.point != hit.point)
                    .map(describe)
                    .collect::<Vec<_>>();
                if rows.is_empty() {
                    report.status = State::Empty
                }
                report.data = json!({"declaration":declaration,"implementations":rows});
            }
            Command::Callers | Command::Callees => {
                let incoming = command == Command::Callers;
                let edges = self
                    .visit(&hit, incoming, vec![hit.point.clone()], report)
                    .await?;
                if let Some(edges) = edges {
                    if edges.is_empty() {
                        report.status = State::Empty
                    }
                    report.data = json!({"declaration":declaration,"direction":if incoming{"incoming"}else{"outgoing"},"edges":edges})
                }
            }
            _ => bail!(msg::UNKNOWN),
        }
        Ok(())
    }
    fn visit<'a>(
        &'a self,
        target: &'a Hit,
        incoming: bool,
        path: Vec<Point>,
        report: &'a mut Report,
    ) -> BoxFuture<'a, Result<Option<Vec<Value>>>> {
        Box::pin(async move {
            let mut nodes = BTreeMap::<(Point, Point), (Hit, Vec<String>)>::new();
            let mut done = false;
            let candidates = self.candidates(&target.point, incoming);
            if candidates.is_empty() {
                report.problem("", Unsupported(msg::NO_ENGINE.into()).into());
            }
            for p in candidates {
                let result = async {
                    let mut s = self.get(&p).await?;
                    direct(&mut s, target, incoming).await
                }
                .await;
                match result {
                    Ok((items, incomplete)) => {
                        if incomplete {
                            report.notes.push(msg::OVERLOAD.into())
                        }
                        done = true;
                        for node in items {
                            let key = (node.site, node.hit.point.clone());
                            nodes
                                .entry(key)
                                .or_insert_with(|| (node.hit, vec![]))
                                .1
                                .push(p.server.id.clone());
                        }
                    }
                    Err(e) => report.problem(&p.server.id, e),
                }
            }
            if !done {
                return Ok(None);
            }
            let mut edges = vec![];
            for ((site, pos), (node, servers)) in nodes {
                let cycle = path.contains(&pos);
                let boundary = file(&pos.uri).is_none_or(|f| !f.starts_with(&self.root));
                let children = if !cycle && !boundary && path.len() < self.req.depth {
                    let mut visited = path.clone();
                    visited.push(pos);
                    self.visit(&node, incoming, visited, report)
                        .await?
                        .unwrap_or_default()
                } else {
                    vec![]
                };
                edges.push(json!({"node":node.describe(&self.root),"site":site.location(&self.root),"servers":servers,"cycle":cycle,"boundary":boundary,"children":children}));
            }
            Ok(Some(edges))
        })
    }
}

// Body-only edits keep every declaration line, so dependents need no recheck.
async fn affected(
    service: &mut Service,
    root: &std::path::Path,
    changed: &[PathBuf],
) -> Result<BTreeSet<PathBuf>> {
    let mut found = BTreeSet::new();
    for path in changed {
        let language = service.project.server.lang(path).context(msg::NO_ENGINE)?;
        let text = fs::read_to_string(path)?;
        let previous = files::original(root, path)?.unwrap_or_default();
        let current = declarations(language, &text)?;
        let headers = |items: &[Declaration], source: &str| {
            items
                .iter()
                .map(|d| {
                    let line = source.lines().nth(d.position.line as usize);
                    (d.owner().to_owned(), line.map(str::trim).map(str::to_owned))
                })
                .collect::<BTreeSet<_>>()
        };
        let before = headers(&declarations(language, &previous)?, &previous);
        let after = headers(&current, &text);
        let owners = before
            .symmetric_difference(&after)
            .map(|(owner, _)| owner.as_str())
            .collect::<BTreeSet<_>>();
        let uri = uri(path)?;
        for d in current
            .iter()
            .filter(|d| d.is_type() && owners.contains(d.signature.as_str()))
        {
            let s = service.session()?;
            s.open(&uri).await?;
            let mut params = Point {
                uri: uri.clone(),
                position: d.position,
            }
            .params();
            params["context"] = json!({"includeDeclaration":false});
            let refs = s.request(Feature::Refs.method(), params).await?;
            for item in values(&refs) {
                if let Some(site) = file(&Point::from_item(item)?.uri)
                    && service.project.files.contains(&site)
                    && !changed.contains(&site)
                {
                    found.insert(site);
                }
            }
        }
    }
    Ok(found)
}

async fn diagnose(
    service: &Service,
    path: &std::path::Path,
    root: &std::path::Path,
) -> Result<Vec<Value>> {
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
