use super::{
    Source, VUE, child,
    lines::Lines,
    script::{analyze, bind, parse},
    walk,
    web::scripts,
};
use anyhow::Result;
use lsp_types::Position;
use oxc_allocator::Allocator;
use oxc_ast::AstKind;
use oxc_semantic::{NodeId, Semantic};
use oxc_span::Span;
use oxc_syntax::module_record::{
    ExportEntry, ExportExportName, ExportImportName, ImportImportName, ModuleRecord,
};

pub const DEFAULT: &str = "default";
const QUOTES: [char; 3] = ['\'', '"', '`'];
const INTERPOLATION: (&str, &str) = ("{{", "}}");
// Slot directives are absent because they declare names.
const DIRECTIVES: [&str; 3] = [":", "@", "v-"];
const SLOT: &str = "v-slot";
const LOOP: &str = "v-for";
const LOOP_SOURCE: [&str; 2] = [" in ", " of "];

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Imported {
    Name(String),
    All,
}

/// `import { name as local } from 'request'`
#[derive(Debug)]
pub struct Import {
    pub request: String,
    pub name: Imported,
    pub local: String,
    pub position: Position,
}

/// `export { name as exported } from 'request'`. A bare `export *` has no exported name.
#[derive(Debug)]
pub struct Forward {
    pub request: String,
    pub name: Imported,
    pub exported: Option<String>,
    pub position: Position,
}

/// `export { local as name }`
#[derive(Debug)]
pub struct Export {
    pub name: String,
    pub local: String,
}

#[derive(Debug, Default)]
pub struct Module {
    pub imports: Vec<Import>,
    pub forwards: Vec<Forward>,
    pub exports: Vec<Export>,
    /// Requests of `import('request')`, whose result only types can follow.
    pub dynamic: Vec<String>,
    /// Syntax errors hid some or all of the module.
    pub broken: bool,
    /// Uses ES module syntax. CommonJS exports are not bound statically.
    pub esm: bool,
}

impl Module {
    /// Every module that this one asks for.
    pub fn requests(&self) -> impl Iterator<Item = &String> {
        let imports = self.imports.iter().map(|import| &import.request);
        let forwards = self.forwards.iter().map(|forward| &forward.request);
        imports.chain(forwards).chain(&self.dynamic)
    }
}

/// How far a declaration can be used.
#[derive(Debug, PartialEq, Eq)]
pub enum Reach {
    /// Only through these export names.
    Exported(Vec<String>),
    Local,
    /// A class, interface or object member. Types decide where it is used.
    Member,
}

pub fn module(language: &str, text: &str) -> Result<Module> {
    let mut module = Module::default();
    scripts(language, text, |script, start| {
        let allocator = Allocator::default();
        let parsed = parse(&allocator, script);
        module.broken |= parsed.fatal_error;
        module.esm |= parsed.module_record.has_module_syntax;
        module
            .dynamic
            .extend(parsed.module_record.dynamic_imports.iter().map(|import| {
                let request = import.module_request;
                let text = &script[request.start as usize..request.end as usize];
                text.trim_matches(QUOTES).to_owned()
            }));
        module.read(&parsed.module_record, &Lines::new(script, start));
        Ok(())
    })?;
    Ok(module)
}

impl Module {
    fn read(&mut self, record: &ModuleRecord, lines: &Lines) {
        for entry in &record.import_entries {
            let (name, span) = match &entry.import_name {
                ImportImportName::Name(name) => (Imported::Name(name.name.to_string()), name.span),
                ImportImportName::Default(span) => (Imported::Name(DEFAULT.into()), *span),
                ImportImportName::NamespaceObject => (Imported::All, entry.local_name.span),
                ImportImportName::Source(_) => continue,
            };
            self.imports.push(Import {
                request: entry.module_request.name.to_string(),
                name,
                local: entry.local_name.name.to_string(),
                position: lines.position(span.start as usize),
            });
        }
        let exports = record
            .local_export_entries
            .iter()
            .chain(&record.indirect_export_entries)
            .chain(&record.star_export_entries);
        for entry in exports {
            self.export(entry, lines);
        }
    }

    fn export(&mut self, entry: &ExportEntry, lines: &Lines) {
        let exported = match &entry.export_name {
            ExportExportName::Name(name) => Some(name.name.to_string()),
            ExportExportName::Default(_) => Some(DEFAULT.into()),
            ExportExportName::Null => None,
        };
        let Some(request) = &entry.module_request else {
            if let Some(name) = exported {
                let local = entry.local_name.name();
                self.exports.push(Export {
                    local: local.map_or_else(|| name.clone(), |local| local.to_string()),
                    name,
                });
            }
            return;
        };
        let (name, span) = match &entry.import_name {
            ExportImportName::Name(name) => (Imported::Name(name.name.to_string()), name.span),
            _ => (Imported::All, entry.span),
        };
        self.forwards.push(Forward {
            request: request.name.to_string(),
            name,
            exported,
            position: lines.position(span.start as usize),
        });
    }
}

/// Uses of a module-level binding. A Vue component may declare it in its other script.
fn references<'a>(
    semantic: &'a Semantic,
    local: &str,
) -> impl Iterator<Item = (Span, NodeId)> + 'a {
    let scoping = semantic.scoping();
    let root = scoping.root_scope_id();
    let binding = scoping
        .symbol_ids()
        .find(|id| scoping.symbol_scope_id(*id) == root && scoping.symbol_name(*id) == local);
    let resolved = binding
        .into_iter()
        .flat_map(|id| scoping.get_resolved_reference_ids(id));
    let unresolved = scoping
        .root_unresolved_references()
        .iter()
        .find(|(name, _)| name.as_str() == local)
        .into_iter()
        .flat_map(|(_, ids)| ids.iter());
    resolved
        .chain(unresolved)
        .map(|id| scoping.get_reference(*id))
        .map(|reference| (semantic.reference_span(reference), reference.node_id()))
}

/// Span of `name` in `binding.name`, where the node is the binding.
fn property(semantic: &Semantic, node: NodeId, name: &str) -> Option<Span> {
    match semantic.nodes().parent_kind(node) {
        AstKind::StaticMemberExpression(parent) => {
            (parent.property.name == name).then_some(parent.property.span)
        }
        AstKind::TSQualifiedName(parent) => {
            (parent.right.name == name).then_some(parent.right.span)
        }
        _ => None,
    }
}

/// Finds which names expose the declaration at a position.
pub fn reach(language: &str, text: &str, position: Position) -> Result<Reach> {
    if language == VUE && position == Position::default() {
        return Ok(Reach::Exported(vec![DEFAULT.into()]));
    }
    let mut reach = Reach::Member;
    let module = module(language, text)?;
    if module.broken || !module.esm {
        return Ok(reach);
    }
    let mut names = module.exports;
    scripts(language, text, |script, start| {
        let lines = Lines::new(script, start);
        analyze(script, |semantic| {
            let scoping = semantic.scoping();
            let found = scoping
                .symbol_ids()
                .find(|id| lines.position(scoping.symbol_span(*id).start as usize) == position);
            if let Some(id) = found {
                let name = scoping.symbol_name(id);
                names.retain(|export| export.local == name);
                reach = if scoping.symbol_scope_id(id) == scoping.root_scope_id()
                    && !names.is_empty()
                {
                    Reach::Exported(names.iter().map(|export| export.name.clone()).collect())
                } else {
                    Reach::Local
                };
            }
        });
        Ok(())
    })?;
    Ok(reach)
}

/// Positions that use a module-level binding. `member` narrows a namespace import to one name.
pub fn usages(
    language: &str,
    text: &str,
    local: &str,
    member: Option<&str>,
) -> Result<Vec<Position>> {
    let mut found = Vec::new();
    scripts(language, text, |script, start| {
        let lines = Lines::new(script, start);
        analyze(script, |semantic| {
            let spans = references(semantic, local);
            found.extend(
                spans
                    .filter_map(|(span, node)| match member {
                        Some(member) => property(semantic, node, member),
                        None => Some(span),
                    })
                    .map(|span| lines.position(span.start as usize)),
            );
        });
        Ok(())
    })?;
    if language == VUE && member.is_none() {
        template(text, local, &mut found)?;
    }
    Ok(found)
}

fn kebab(name: &str) -> String {
    let mut result = String::new();
    for c in name.chars() {
        if c.is_uppercase() && !result.is_empty() {
            result.push('-');
        }
        result.extend(c.to_lowercase());
    }
    result
}

/// Offsets where a template expression uses a name from the script.
fn expression(code: &str, name: &str) -> Vec<usize> {
    // Objects and arrow bodies need parentheses. Event handlers may hold several statements.
    for (prefix, suffix) in [("(", ")"), ("", "")] {
        let wrapped = format!("{prefix}{code}{suffix}");
        let allocator = Allocator::default();
        let parsed = parse(&allocator, &wrapped);
        if !parsed.diagnostics.is_empty() {
            continue;
        }
        return references(&bind(&parsed), name)
            .map(|(span, _)| span.start as usize - prefix.len())
            .collect();
    }
    Vec::new()
}

fn template(text: &str, name: &str, found: &mut Vec<Position>) -> Result<()> {
    let html = Source::parse(text, tree_sitter_html::LANGUAGE.into(), Position::default())?;
    let lines = Lines::new(text, Position::default());
    let tag = kebab(name);
    walk(html.tree.root_node(), &mut |node| {
        let mut add = |code: &str, start: usize| {
            found.extend(
                expression(code, name)
                    .into_iter()
                    .map(|offset| lines.position(start + offset)),
            );
        };
        match node.kind() {
            "start_tag" | "self_closing_tag" => {
                if let Some(id) = child(node, "tag_name")
                    && (html.text(id) == name || html.text(id) == tag)
                {
                    found.push(html.start(id));
                }
            }
            "attribute" => {
                let directive = child(node, "attribute_name").map(|id| html.text(id));
                let value =
                    child(node, "quoted_attribute_value").and_then(|v| child(v, "attribute_value"));
                if let (Some(directive), Some(value)) = (directive, value)
                    && DIRECTIVES.iter().any(|mark| directive.starts_with(mark))
                    && !directive.starts_with(SLOT)
                {
                    let code = html.text(value);
                    let source = LOOP_SOURCE
                        .iter()
                        .filter_map(|word| Some(code.find(word)? + word.len()))
                        .min()
                        .filter(|_| directive == LOOP)
                        .unwrap_or_default();
                    add(&code[source..], value.start_byte() + source);
                }
            }
            "text" => {
                let mut offset = 0;
                let content = html.text(node);
                while let Some((before, rest)) = content[offset..].split_once(INTERPOLATION.0)
                    && let Some((code, _)) = rest.split_once(INTERPOLATION.1)
                {
                    let start = offset + before.len() + INTERPOLATION.0.len();
                    add(code, node.start_byte() + start);
                    offset = start + code.len() + INTERPOLATION.1.len();
                }
            }
            _ => {}
        }
    });
    Ok(())
}
