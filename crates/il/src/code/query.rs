use super::{
    Task,
    config::{JAVA_LANG, TS, VUE, VUE_LANG},
    files::Projects,
    pool::Service,
    symbols::{self, Hit, Point, contains, extract, merge, read, resolve},
    typescript::{self, Unknown},
};
use crate::{
    cli::{Command, Report, State},
    messages as msg,
    workspace::file,
};
use anyhow::{Context, Result, bail};
use futures::future::{BoxFuture, join_all};
use il_installer::{JAVA, KOTLIN};
use il_lsp::{Feature, Unsupported};
use il_symbols::{NameQuery, is_type};
use lsp_types::{
    Position, Range,
    request::{CallHierarchyIncomingCalls, CallHierarchyOutgoingCalls, Request},
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs,
    path::PathBuf,
};

/// Agents read every line, so a broad keyword lists only the closest names.
const LISTED: usize = 50;
const METHOD: &str = "method";
const FIELD: &str = "field";
struct Node {
    hit: Hit,
    site: Point,
}
pub(super) struct References {
    pub sites: Vec<(Point, Option<String>)>,
    /// The server offered sites that it could not tie to the target.
    pub missed: bool,
    pub unknown: Unknown,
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
pub(super) async fn references(
    service: &mut Service,
    target: &Hit,
    report: &mut Report,
) -> Result<References> {
    let point = &target.point;
    let mut outside = vec![];
    let mut unknown = Unknown::default();
    if service.id() == TS && service.session()?.has_typescript_projects() {
        let found = resolve(service, point, Feature::Def, true).await?;
        let declared = found.first().map_or(point, |hit| &hit.point).clone();
        (outside, unknown) = typescript::outside(service, &declared, report).await?;
    }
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
    let known = hits
        .iter()
        .map(|(site, _)| site.clone())
        .collect::<HashSet<_>>();
    hits.extend(
        outside
            .into_iter()
            .filter(|(site, _)| site != point && !known.contains(site)),
    );
    Ok(References {
        sites: hits,
        missed,
        unknown,
    })
}
async fn accessor_callers(
    service: &mut Service,
    target: &Hit,
    report: &mut Report,
) -> Result<(Vec<Node>, bool)> {
    let References { sites, missed, .. } = references(service, target, report).await?;
    let mut nodes = vec![];
    for (site, _) in sites {
        if let Some(hit) = symbols::at(service, &site, false).await? {
            nodes.push(Node { hit, site });
        }
    }
    Ok((nodes, missed))
}
async fn direct(
    service: &mut Service,
    target: &Hit,
    incoming: bool,
    report: &mut Report,
) -> Result<(Vec<Node>, bool)> {
    // Generated accessors have no source, so the server cannot build their hierarchy.
    if target.accessor.is_some() {
        return if incoming {
            accessor_callers(service, target, report).await
        } else {
            Ok((vec![], false))
        };
    }
    if target.kind == FIELD {
        bail!(Unsupported(format!(
            "{} {}",
            msg::NO_HIERARCHY,
            target.label(&service.project.root)
        )))
    }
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
    if incoming && service.id() == TS && s.has_typescript_projects() {
        let References { sites, unknown, .. } = references(service, target, report).await?;
        unknown.report(service, report);
        let sites = sites.into_iter().map(|(site, _)| site).collect();
        let callers = typescript::outside_callers(service, &target.point, sites)?;
        nodes.extend(callers.into_iter().map(|(hit, site)| Node { hit, site }));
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
            if self.items.iter().any(|p| p.server.id == KOTLIN) {
                report.notes.push(msg::KOTLIN_NAMES.into())
            }
            self.check(changes, report).await;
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
        let (sources, others) = self
            .items
            .iter()
            .filter(|p| p.server.id != VUE || self.req.server.is_some())
            .cloned()
            .partition::<Projects, _>(|p| p.server.parsed());
        let mut hits = match point {
            Some(pos) if command == Command::Source => symbols::declaration(&self.items, pos)?,
            Some(_) => vec![],
            None => {
                symbols::declared(&sources, self.req.input()?, command == Command::Symbol).await?
            }
        };
        // Servers are slow to start, so they only complete what the sources cannot answer.
        let mut success = !hits.is_empty();
        let items = match point {
            Some(_) if success => vec![],
            Some(pos) => self.candidates(pos, false),
            None if success => others,
            None => [sources, others].concat(),
        };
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
            let query = NameQuery::new(self.req.input()?, true);
            hits.sort_by_key(|hit| (query.distance(&hit.signature), !is_type(&hit.kind)));
            if hits.len() > LISTED {
                report.notes.push(msg::more(hits.len() - LISTED));
                hits.truncate(LISTED)
            }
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
                if let Some(range) = hit.range
                    && let Some((text, origin)) = symbols::local(p, &hit.point.uri)?
                {
                    report.data = json!({"declaration":declaration,"origin":origin,"text":extract(&text,range)});
                    return Ok(());
                }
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
                        let found = references(&mut s, &hit, report).await?;
                        found.unknown.report(&s, report);
                        Ok((found.sites, found.missed))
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
                        if p.server.id == TS && s.session()?.has_typescript_projects() {
                            report.notes.push(msg::TS_SCOPE.into())
                        }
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
                    direct(&mut s, target, incoming, report).await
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
