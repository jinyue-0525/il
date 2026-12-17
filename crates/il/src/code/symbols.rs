use super::{
    config::{JAVA_LANG, KOTLIN_LANG, VUE_LANG},
    files::Project,
    pool::Service,
};
use crate::{
    messages as msg,
    workspace::{ALIAS, cache, file, portable, uri},
};
use anyhow::{Context, Result, bail};
use il_installer::JAVA;
use il_lsp::{Feature, Unsupported};
use il_symbols::{Declaration, JvmQuery, declarations};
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
const FIELD: &str = "field";
const METHOD: &str = "method";

#[derive(Clone, Debug, PartialEq, Eq, Ord, PartialOrd)]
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
    fn named(p: &Project, uri: &str, d: &Declaration) -> Self {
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
pub async fn read(service: &Service, uri: &str) -> Result<(String, &'static str)> {
    if let Some(path) = file(uri) {
        let origin = if path.starts_with(&service.project.root) {
            "project"
        } else {
            "dependency"
        };
        return Ok((fs::read_to_string(path)?, origin));
    }
    let text = service.session()?.read_virtual(uri).await?;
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
    if let Some(old) = service.running()?.declarations.get(uri) {
        return Ok(old.clone());
    }
    let lang = language(&service.project, uri);
    let mut entries = vec![];
    if service.project.server.jvm() {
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
        if entries.is_empty() && lang == VUE_LANG {
            entries = declarations(&lang, &read(service, uri).await?.0)?;
        }
    }
    let entries = Arc::new(entries);
    if file(uri).is_some_and(|f| f.starts_with(&service.project.root)) {
        service
            .running()?
            .declarations
            .insert(uri.into(), entries.clone());
    }
    Ok(entries)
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
    let mut hit = Hit::new(p, point.clone());
    hit.kind = KINDS[1].into();
    hit.signature = point.uri.rsplit('/').next()?.into();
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

pub async fn named(service: &mut Service, input: &str, fuzzy: bool) -> Result<Vec<Hit>> {
    let plan = service
        .project
        .server
        .jvm()
        .then(|| JvmQuery::new(input, fuzzy));
    let s = service.session()?;
    let supported = s.supports(Feature::Symbols);
    let result = if supported {
        s.request(
            Feature::Symbols.method(),
            json!({"query":plan.as_ref().map_or(input,JvmQuery::query)}),
        )
        .await?
    } else {
        Value::Null
    };
    let symbols = result.as_array().map(Vec::as_slice).unwrap_or_default();
    let lower = input.to_lowercase();
    let matches = |name: &str| {
        if fuzzy {
            name.to_lowercase().contains(&lower)
        } else {
            name == input
        }
    };
    let mut hits = vec![];
    let mut accessors = vec![];
    if !supported || symbols.is_empty() && service.project.server.document_fallback {
        s.require(Feature::Outline)?;
        let project = service.project.clone();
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
        let local = file(uri).is_some_and(|f| f.starts_with(&service.project.root));
        if local && file(uri).is_some_and(|f| service.project.server.lang(&f).is_none()) {
            continue;
        }
        let pos = location
            .get("range")
            .map(|v| serde_json::from_value::<Position>(v["start"].clone()))
            .transpose()?;
        let container = sym["containerName"].as_str();
        if let Some(query) = &plan {
            if !query.accept(name, container, local) {
                continue;
            }
            for d in outline(service, uri).await?.iter() {
                if let Some(accessor) = query.accessor()
                    && query.matches_accessor(d)
                {
                    accessors.push(Hit::accessor(&service.project, uri, d, accessor));
                }
                if !query.matches(d, name) {
                    continue;
                }
                if local
                    && d.name == name
                    && pos.is_some_and(|p| !contains(d.range, p) && p.line != d.position.line)
                {
                    continue;
                }
                hits.push(Hit::named(&service.project, uri, d));
            }
        } else if matches(name) {
            if local
                && let Some(d) = outline(service, uri).await?.iter().find(|d| {
                    d.name == name
                        && pos.is_none_or(|p| p.line == d.position.line || contains(d.range, p))
                })
            {
                hits.push(Hit::named(&service.project, uri, d));
            } else if let Some(position) = pos {
                let mut hit = Hit::new(
                    &service.project,
                    Point {
                        uri: uri.into(),
                        position,
                    },
                );
                hit.kind = kind(&sym["kind"]).into();
                hit.signature = container
                    .filter(|s| !s.is_empty())
                    .map_or_else(|| name.into(), |c| format!("{c}.{name}"));
                hits.push(hit);
            } else {
                bail!(Unsupported(msg::NO_RANGE.into()))
            }
        }
    }
    if hits.is_empty() {
        hits = accessors;
    }
    if service.id() == JAVA
        && let Some(query) = &plan
        && query.fields()
        && (fuzzy || hits.is_empty())
    {
        if service.running()?.fields.is_none() {
            let project = service.project.clone();
            let fields = tokio::task::spawn_blocking(move || -> Result<_> {
                let mut fields = Vec::new();
                for path in &project.files {
                    let text = fs::read_to_string(path)?;
                    for d in declarations(JAVA_LANG, &text)?
                        .into_iter()
                        .filter(|d| d.kind == FIELD)
                    {
                        fields.push((uri(path)?, d));
                    }
                }
                Ok(fields)
            })
            .await??;
            service.running()?.fields = Some(fields);
        }
        let p = service.project.clone();
        for (uri, d) in service.running()?.fields.iter().flatten() {
            if query.matches_field(d) {
                hits.push(Hit::named(&p, uri, d))
            }
        }
    }
    Ok(hits)
}
