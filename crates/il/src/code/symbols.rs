use super::{
    config::{JAVA_LANG, KOTLIN_LANG, VUE_LANG},
    files::Project,
    pool::Service,
    scan::{parallel, source},
};
use crate::{
    messages as msg,
    workspace::{ALIAS, cache, file, portable, uri},
};
use anyhow::{Context, Result};
use il_lsp::{Feature, Unsupported};
use il_symbols::{Declaration, NameQuery, declarations};
use lsp_types::{Position, Range};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs, path::Path, sync::Arc};

const KINDS: [&str; 27] = [
    "unknown",
    "file",
    "module",
    "namespace",
    "package",
    "class",
    "method",
    "property",
    "field",
    "constructor",
    "enum",
    "interface",
    "function",
    "variable",
    "constant",
    "string",
    "number",
    "boolean",
    "array",
    "object",
    "key",
    "null",
    "enumMember",
    "struct",
    "event",
    "operator",
    "typeParameter",
];
const DECOMPILED: [&str; 3] = [
    "// Source code is decompiled",
    "// Compiled from",
    "// Decompiled by kotlin-analyzer",
];
const SYMBOL: &str = "symbol";
const POSITION: &str = "position";
const METHOD: &str = "method";

#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub struct Point {
    pub uri: String,
    pub position: Position,
}
impl Point {
    pub fn parse(cwd: &Path, input: &str) -> Result<Option<Self>> {
        let mut parts = input.rsplitn(3, ':');
        let Some(column) = parts.next().and_then(|v| v.parse::<u32>().ok()) else {
            return Ok(None);
        };
        let Some(line) = parts.next().and_then(|v| v.parse::<u32>().ok()) else {
            return Ok(None);
        };
        let name = parts.next().context(msg::BAD_POSITION)?;
        let uri = if let Some(alias) = name.strip_prefix(ALIAS) {
            let key = alias.split('/').next().context(msg::BAD_POSITION)?;
            fs::read_to_string(cache()?.join(format!("uri-{key}")))?
        } else if name.contains(":/") && !Path::new(name).is_absolute() {
            name.to_owned()
        } else {
            let path = cwd
                .ancestors()
                .map(|d| d.join(name))
                .find(|p| p.is_file())
                .with_context(|| format!("{} {name}", msg::NO_FILE))?;
            uri(&dunce::canonicalize(path)?)?
        };
        Ok(Some(Self {
            uri,
            position: Position::new(
                line.checked_sub(1).context(msg::BAD_POSITION)?,
                column.checked_sub(1).context(msg::BAD_POSITION)?,
            ),
        }))
    }
    pub fn location(&self, root: &Path) -> Value {
        let path = file(&self.uri)
            .map(|f| portable(f.strip_prefix(root).unwrap_or(&f)))
            .unwrap_or_else(|| self.uri.clone());
        json!({"path":path,"line":self.position.line+1,"column":self.position.character+1})
    }
    pub fn params(&self) -> Value {
        json!({"textDocument":{"uri":self.uri},"position":self.position})
    }
    pub fn from_item(item: &Value) -> Result<Self> {
        let (uri, position) = if item["targetUri"].is_string() {
            (&item["targetUri"], &item["targetSelectionRange"]["start"])
        } else {
            (&item["uri"], &item["range"]["start"])
        };
        Ok(Self {
            uri: uri.as_str().context(msg::BAD_POSITION)?.to_owned(),
            position: serde_json::from_value(position.clone())?,
        })
    }
}

#[derive(Debug, Clone)]
pub struct Hit {
    pub point: Point,
    pub signature: String,
    pub kind: String,
    pub range: Option<Range>,
    pub servers: Vec<String>,
    pub language: String,
    pub accessor: Option<String>,
}
impl Hit {
    pub fn new(p: &Project, point: Point) -> Self {
        let language = language(p, &point.uri);
        Self {
            point,
            language,
            signature: String::new(),
            kind: POSITION.into(),
            range: None,
            servers: vec![p.server.id.clone()],
            accessor: None,
        }
    }
    pub fn named(p: &Project, uri: &str, d: &Declaration) -> Self {
        let mut item = Self::new(
            p,
            Point {
                uri: uri.into(),
                position: d.position,
            },
        );
        item.signature = d.signature.clone();
        item.kind = d.kind.clone();
        item.range = Some(d.range);
        item
    }
    pub fn module(p: &Project, uri: &str) -> Self {
        let mut item = Self::new(
            p,
            Point {
                uri: uri.into(),
                position: Position::default(),
            },
        );
        item.signature = uri.rsplit('/').next().unwrap_or_default().into();
        item.kind = KINDS[1].into();
        item
    }
    fn accessor(p: &Project, uri: &str, field: &Declaration, name: &str) -> Self {
        let mut item = Self::named(p, uri, field);
        item.signature = format!("{}()", field.member(name));
        item.kind = METHOD.into();
        item.accessor = Some(name.into());
        item
    }
    pub fn describe(&self, root: &Path) -> Value {
        json!({"kind":self.kind,"signature":self.signature,"location":self.point.location(root),"servers":self.servers,"language":self.language})
    }
    pub fn label(&self, root: &Path) -> String {
        if !self.signature.is_empty() {
            return self.signature.clone();
        }
        let p = self.point.location(root);
        format!(
            "{}:{}:{}",
            p["path"].as_str().unwrap_or_default(),
            p["line"],
            p["column"]
        )
    }
}
pub fn merge(items: Vec<Hit>) -> Vec<Hit> {
    let mut hits = BTreeMap::<Point, Hit>::new();
    for item in items {
        if let Some(hit) = hits.get_mut(&item.point) {
            for id in item.servers {
                if !hit.servers.contains(&id) {
                    hit.servers.push(id)
                }
            }
        } else {
            hits.insert(item.point.clone(), item);
        }
    }
    let mut items = hits.into_values().collect::<Vec<_>>();
    items.sort_by(|a, b| a.signature.cmp(&b.signature));
    items
}
pub fn contains(range: Range, point: Position) -> bool {
    range.start <= point && point < range.end
}
pub fn extract(text: &str, range: Range) -> &str {
    let offset = |p: Position| {
        let mut start = 0;
        for (i, line) in text.split_inclusive('\n').enumerate() {
            if i == p.line as usize {
                let mut units = 0;
                for (byte, c) in line.char_indices() {
                    if units >= p.character as usize {
                        return start + byte;
                    }
                    units += c.len_utf16();
                }
                return start + line.len();
            }
            start += line.len();
        }
        text.len()
    };
    &text[offset(range.start)..offset(range.end)]
}
fn language(p: &Project, uri: &str) -> String {
    if let Some(f) = file(uri)
        && let Some(lang) = p.server.lang(&f)
    {
        return lang.into();
    }
    if uri.ends_with(".kt") {
        KOTLIN_LANG.into()
    } else if p.server.jvm() {
        JAVA_LANG.into()
    } else {
        String::new()
    }
}
/// Text of a file on disk and where it comes from.
pub fn local(p: &Project, uri: &str) -> Result<Option<(String, &'static str)>> {
    let Some(path) = file(uri) else {
        return Ok(None);
    };
    let origin = if path.starts_with(&p.root) {
        "project"
    } else {
        "dependency"
    };
    Ok(Some((source(&path)?, origin)))
}
pub async fn read(service: &Service, uri: &str) -> Result<(String, &'static str)> {
    let session = service.session()?;
    if let Some((text, origin)) = local(&service.project, uri)? {
        return Ok((session.overlaid(uri)?.unwrap_or(text), origin));
    }
    let text = session.read_virtual(uri).await?;
    let origin = if DECOMPILED.iter().any(|s| text.starts_with(s)) {
        "decompiled"
    } else {
        "dependency"
    };
    Ok((text, origin))
}
fn kind(value: &Value) -> &'static str {
    value
        .as_u64()
        .and_then(|k| KINDS.get(k as usize))
        .copied()
        .unwrap_or(SYMBOL)
}
fn parse_tree(items: &Value, owner: &str, entries: &mut Vec<Declaration>) -> Result<()> {
    for item in items.as_array().into_iter().flatten() {
        let name = item["name"].as_str().context(msg::NO_RANGE)?;
        let label = if owner.is_empty() {
            name.into()
        } else {
            format!("{owner}#{name}")
        };
        let signature = item["detail"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map_or_else(|| label.clone(), |detail| format!("{label} {detail}"));
        let range: Range = serde_json::from_value(
            item.get("range")
                .unwrap_or(&item["location"]["range"])
                .clone(),
        )?;
        let position = if let Some(selection) = item.get("selectionRange") {
            serde_json::from_value(selection["start"].clone())?
        } else {
            range.start
        };
        entries.push(Declaration {
            name: name.into(),
            signature,
            kind: kind(&item["kind"]).into(),
            position,
            range,
        });
        parse_tree(&item["children"], &label, entries)?;
    }
    Ok(())
}
pub async fn outline(service: &mut Service, uri: &str) -> Result<Arc<Vec<Declaration>>> {
    let cached = file(uri).is_some_and(|f| f.starts_with(&service.project.root))
        && service.session()?.overlaid(uri)?.is_none();
    if cached && let Some(old) = service.running()?.declarations.get(uri) {
        return Ok(old.clone());
    }
    let lang = language(&service.project, uri);
    let mut entries = vec![];
    if service.project.server.parsed() {
        entries = declarations(&lang, &read(service, uri).await?.0)?;
    } else if service.session()?.supports(Feature::Outline) && file(uri).is_some() {
        let s = service.session()?;
        s.open(uri).await?;
        let tree = s
            .request(
                Feature::Outline.method(),
                json!({"textDocument":{"uri":uri}}),
            )
            .await?;
        parse_tree(&tree, "", &mut entries)?;
    }
    let entries = Arc::new(entries);
    if cached {
        service
            .running()?
            .declarations
            .insert(uri.into(), entries.clone());
    }
    Ok(entries)
}
/// The declaration named at a position, found without a language server.
pub fn declaration(projects: &[Arc<Project>], point: &Point) -> Result<Vec<Hit>> {
    let Some((p, language)) = projects.iter().find_map(|p| {
        let language = p.server.lang(&file(&point.uri)?)?;
        p.server.parsed().then_some((p, language))
    }) else {
        return Ok(vec![]);
    };
    if let Some(whole) = whole(p, point) {
        return Ok(vec![whole]);
    }
    let text = local(p, &point.uri)?
        .map(|(text, _)| text)
        .unwrap_or_default();
    Ok(declarations(language, &text)?
        .iter()
        .find(|d| d.contains_name(point.position))
        .map(|d| Hit::named(p, &point.uri, d))
        .into_iter()
        .collect())
}
pub async fn at(service: &mut Service, point: &Point, exact: bool) -> Result<Option<Hit>> {
    let items = outline(service, &point.uri).await?;
    let entry = items
        .iter()
        .find(|d| d.contains_name(point.position))
        .or_else(|| {
            if exact {
                None
            } else {
                items
                    .iter()
                    .rev()
                    .find(|d| contains(d.range, point.position))
            }
        });
    Ok(entry.map(|d| Hit::named(&service.project, &point.uri, d)))
}
fn whole(p: &Project, point: &Point) -> Option<Hit> {
    if point.position != Position::default() || language(p, &point.uri) != VUE_LANG {
        return None;
    }
    let mut hit = Hit::module(p, &point.uri);
    hit.range = Some(Range::new(point.position, Position::new(u32::MAX, 0)));
    Some(hit)
}
pub async fn resolve(
    service: &mut Service,
    point: &Point,
    feature: Feature,
    source: bool,
) -> Result<Vec<Hit>> {
    if source {
        if let Some(file) = whole(&service.project, point) {
            return Ok(vec![file]);
        }
        if let Some(d) = at(service, point, true).await? {
            return Ok(vec![d]);
        }
    }
    let s = service.session()?;
    s.require(feature)?;
    s.open(&point.uri).await?;
    let result = s.request(feature.method(), point.params()).await?;
    let items = match result {
        Value::Null => vec![],
        Value::Array(items) => items,
        item => vec![item],
    };
    let mut hits = vec![];
    for item in items {
        let pos = Point::from_item(&item)?;
        if let Some(hit) = whole(&service.project, &pos) {
            hits.push(hit);
            continue;
        }
        if let Some(mut d) = at(service, &pos, true).await? {
            if !service.project.server.jvm() {
                d.point.position = pos.position;
            }
            hits.push(d);
            continue;
        }
        let range: Range = serde_json::from_value(
            item.get("targetSelectionRange")
                .unwrap_or(&item["range"])
                .clone(),
        )?;
        let mut hit = Hit::new(&service.project, pos);
        hit.kind = SYMBOL.into();
        let name = hit
            .point
            .uri
            .split('?')
            .next()
            .and_then(|u| u.rsplit('/').next())
            .unwrap_or_default()
            .to_owned();
        if file(&hit.point.uri).is_some() || service.project.server.jvm() || source {
            let text = read(service, &hit.point.uri).await?.0;
            let label = extract(&text, range);
            if label.is_empty()
                && let Some(d) = outline(service, &hit.point.uri)
                    .await?
                    .iter()
                    .find(|d| Some(d.name.as_str()) == name.split('.').next())
            {
                hits.push(Hit::named(&service.project, &hit.point.uri, d));
                continue;
            }
            hit.signature = label.lines().next().unwrap_or(&name).to_owned();
        } else {
            hit.signature = name
        }
        if let Some(full) = item.get("targetRange") {
            let full: Range = serde_json::from_value(full.clone())?;
            if full != range {
                hit.range = Some(full)
            }
        }
        hits.push(hit);
    }
    Ok(hits)
}

/// Finds declarations in project sources without a language server.
pub async fn declared(projects: &[Arc<Project>], input: &str, fuzzy: bool) -> Result<Vec<Hit>> {
    let projects = projects.to_vec();
    let input = input.to_owned();
    tokio::task::spawn_blocking(move || {
        let query = NameQuery::new(&input, fuzzy);
        let files = projects
            .iter()
            .flat_map(|p| p.files.iter().map(move |path| (p, path)))
            .collect::<Vec<_>>();
        let found = parallel(&files, |(p, path)| {
            let text = source(path)?;
            if !query.mentioned(&text) {
                return Ok(vec![]);
            }
            let uri = uri(path)?;
            let language = p.server.lang(path).unwrap_or_default();
            Ok(declarations(language, &text)?
                .iter()
                .filter_map(|d| {
                    if query.matches(d) {
                        return Some(Hit::named(p, &uri, d));
                    }
                    let accessor = query.accessor().filter(|_| query.matches_accessor(d))?;
                    Some(Hit::accessor(p, &uri, d, accessor))
                })
                .collect())
        })?;
        // Accessors count only when no source declares the method.
        let (generated, written) = found
            .into_iter()
            .partition::<Vec<_>, _>(|hit: &Hit| hit.accessor.is_some());
        Ok(if written.is_empty() {
            generated
        } else {
            written
        })
    })
    .await?
}

pub async fn named(service: &mut Service, input: &str, fuzzy: bool) -> Result<Vec<Hit>> {
    let s = service.session()?;
    let project = service.project.clone();
    let lower = input.to_lowercase();
    let matches = |name: &str| {
        if fuzzy {
            name.to_lowercase().contains(&lower)
        } else {
            name == input
        }
    };
    // Sources are known by now. The server adds dependencies, which only match whole names.
    let plan = project.server.jvm().then(|| NameQuery::new(input, false));
    if project.server.parsed() && !s.has_documents() && plan.is_none() {
        return Ok(vec![]);
    }
    let supported = s.supports(Feature::Symbols);
    let result = if supported {
        s.request(
            Feature::Symbols.method(),
            json!({"query":plan.as_ref().map_or(input, NameQuery::keyword)}),
        )
        .await?
    } else {
        Value::Null
    };
    let symbols = result.as_array().map(Vec::as_slice).unwrap_or_default();
    let mut hits = vec![];
    if !supported || symbols.is_empty() && project.server.document_fallback {
        s.require(Feature::Outline)?;
        for path in &project.files {
            let uri = uri(path)?;
            for d in outline(service, &uri)
                .await?
                .iter()
                .filter(|d| matches(&d.name))
            {
                hits.push(Hit::named(&project, &uri, d))
            }
        }
        return Ok(hits);
    }
    for sym in symbols {
        let location = &sym["location"];
        let uri = location["uri"].as_str().context(msg::BAD_POSITION)?;
        let name = sym["name"].as_str().context(msg::NO_RANGE)?;
        let container = sym["containerName"].as_str();
        if let Some(query) = &plan {
            if query.accept(name, container) {
                hits.extend(
                    outline(service, uri)
                        .await?
                        .iter()
                        .filter(|d| query.matches(d))
                        .map(|d| Hit::named(&project, uri, d)),
                );
            }
            continue;
        }
        if !matches(name) {
            continue;
        }
        let local = file(uri).filter(|f| f.starts_with(&project.root));
        if local
            .as_ref()
            .is_some_and(|f| project.server.lang(f).is_none())
        {
            continue;
        }
        let position = location
            .get("range")
            .map(|v| serde_json::from_value::<Position>(v["start"].clone()))
            .transpose()?;
        if local.is_some()
            && let Some(d) = outline(service, uri).await?.iter().find(|d| {
                d.name == name
                    && position.is_none_or(|p| p.line == d.position.line || contains(d.range, p))
            })
        {
            hits.push(Hit::named(&project, uri, d));
            continue;
        }
        let mut hit = Hit::new(
            &project,
            Point {
                uri: uri.into(),
                position: position.ok_or_else(|| Unsupported(msg::NO_RANGE.into()))?,
            },
        );
        hit.kind = kind(&sym["kind"]).into();
        hit.signature = container
            .filter(|s| !s.is_empty())
            .map_or_else(|| name.into(), |c| format!("{c}.{name}"));
        hits.push(hit);
    }
    Ok(hits)
}
