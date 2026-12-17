use super::{Declaration, Kind, changes::Contract, lines::Lines, query::MEMBER};
use lsp_types::Position;
use oxc_allocator::Allocator;
use oxc_ast::{
    AstKind,
    ast::{BindingPattern, Expression, PropertyKey},
};
use oxc_parser::{Parser, ParserReturn};
use oxc_semantic::{NodeId, Semantic, SemanticBuilder};
use oxc_span::{GetSpan, SourceType, Span};
use std::collections::HashMap;

const MACROS: [&str; 6] = [
    "defineComponent",
    "defineProps",
    "defineEmits",
    "defineModel",
    "defineExpose",
    "defineSlots",
];

pub(super) fn parse<'a>(allocator: &'a Allocator, text: &'a str) -> ParserReturn<'a> {
    // JSX and angle-bracket casts exclude each other, and JavaScript files may contain either.
    let plain = Parser::new(allocator, text, SourceType::ts()).parse();
    if plain.diagnostics.is_empty() {
        return plain;
    }
    let jsx = Parser::new(allocator, text, SourceType::tsx()).parse();
    if jsx.diagnostics.is_empty() {
        jsx
    } else {
        plain
    }
}

pub(super) fn bind<'a>(parsed: &'a ParserReturn<'a>) -> Semantic<'a> {
    SemanticBuilder::new()
        .with_build_nodes(true)
        .build(&parsed.program)
        .semantic
}

pub(super) fn analyze<T>(text: &str, read: impl FnOnce(&Semantic) -> T) -> T {
    let allocator = Allocator::default();
    let parsed = parse(&allocator, text);
    read(&bind(&parsed))
}

fn key(key: &PropertyKey) -> Vec<Span> {
    key.is_identifier()
        .then(|| key.span())
        .into_iter()
        .collect()
}

fn binding(pattern: &BindingPattern) -> Vec<Span> {
    let names = pattern.get_binding_identifiers();
    names.into_iter().map(|name| name.span).collect()
}

fn declared(kind: AstKind) -> Option<(Kind, Vec<Span>)> {
    let function = |value: &Option<Expression>| value.as_ref().is_some_and(Expression::is_function);
    Some(match kind {
        AstKind::Function(it) => (Kind::Function, vec![it.id.as_ref()?.span]),
        AstKind::VariableDeclarator(it) if function(&it.init) => (Kind::Function, binding(&it.id)),
        AstKind::VariableDeclarator(it) => (Kind::Variable, binding(&it.id)),
        AstKind::Class(it) => (Kind::Class, vec![it.id.as_ref()?.span]),
        AstKind::TSInterfaceDeclaration(it) => (Kind::Interface, vec![it.id.span]),
        AstKind::TSEnumDeclaration(it) => (Kind::Enum, vec![it.id.span]),
        AstKind::TSTypeAliasDeclaration(it) => (Kind::Symbol, vec![it.id.span]),
        AstKind::TSNamespaceDeclaration(it) => (Kind::Symbol, vec![it.id.span]),
        AstKind::MethodDefinition(it) => (Kind::Method, key(&it.key)),
        AstKind::TSMethodSignature(it) => (Kind::Method, key(&it.key)),
        AstKind::ObjectMethodProperty(it) => (Kind::Method, key(&it.key)),
        AstKind::PropertyDefinition(it) if function(&it.value) => (Kind::Method, key(&it.key)),
        AstKind::PropertyDefinition(it) => (Kind::Property, key(&it.key)),
        AstKind::TSPropertySignature(it) => (Kind::Property, key(&it.key)),
        AstKind::TSEnumMember(it) => (Kind::Property, vec![it.id.span()]),
        _ => return None,
    })
}

/// Name of the type whose body holds a member.
fn owner(semantic: &Semantic, member: NodeId) -> Option<Span> {
    semantic
        .nodes()
        .ancestor_kinds(member)
        .find_map(|parent| match parent {
            AstKind::Class(it) => Some(it.id.as_ref().map(|id| id.span)),
            AstKind::TSInterfaceDeclaration(it) => Some(Some(it.id.span)),
            AstKind::TSTypeAliasDeclaration(it) => Some(Some(it.id.span)),
            AstKind::TSEnumDeclaration(it) => Some(Some(it.id.span)),
            AstKind::ObjectExpression(_) | AstKind::FunctionBody(_) => Some(None),
            _ => None,
        })?
}

fn text(source: &str, span: Span) -> &str {
    &source[span.start as usize..span.end as usize]
}

fn visit(
    source: &str,
    origin: Position,
    semantic: &Semantic,
    mut add: impl FnMut(Declaration, AstKind, Span),
) {
    let lines = Lines::new(source, origin);
    let nodes = semantic.nodes();
    for node in nodes.iter() {
        let Some((kind, ids)) = declared(node.kind()) else {
            continue;
        };
        let span = nodes
            .ancestor_kinds(node.id())
            .take_while(|parent| {
                matches!(
                    parent,
                    AstKind::VariableDeclaration(_)
                        | AstKind::ExportNamedDeclaration(_)
                        | AstKind::ExportDefaultDeclaration(_)
                )
            })
            .last()
            .map_or(node.kind().span(), |parent| parent.span());
        let range = lines.range(span.start as usize..span.end as usize);
        let owner = matches!(kind, Kind::Method | Kind::Property)
            .then(|| owner(semantic, node.id()))
            .flatten();
        for id in ids {
            let name = text(source, id);
            let declaration = Declaration {
                name: name.to_owned(),
                signature: owner.map_or_else(
                    || name.to_owned(),
                    |owner| format!("{}{MEMBER}{name}", text(source, owner)),
                ),
                kind: kind.label().to_owned(),
                position: lines.position(id.start as usize),
                range,
            };
            add(declaration, node.kind(), span);
        }
    }
}

pub(super) fn declarations(source: &str, origin: Position) -> Vec<Declaration> {
    analyze(source, |semantic| {
        let mut found = Vec::new();
        visit(source, origin, semantic, |declaration, _, _| {
            found.push(declaration)
        });
        found
    })
}

/// Parts of a script that define types for its users. Function bodies do not, except the values
/// they return when no return type is declared.
struct Outline<'a> {
    source: &'a str,
    /// In source order, so the last region around an offset is the innermost.
    regions: Vec<(Span, bool)>,
}

impl<'a> Outline<'a> {
    fn new(source: &'a str, semantic: &Semantic) -> Self {
        let nodes = semantic.nodes();
        let mut outline = Self {
            source,
            regions: Vec::new(),
        };
        let mut returns = HashMap::new();
        for node in nodes.iter() {
            match node.kind() {
                AstKind::Function(it) => {
                    let Some(body) = &it.body else { continue };
                    let open = it.return_type.is_none() && outline.shows(it.span.start);
                    outline.regions.push((body.span, false));
                    returns.insert(node.id(), open);
                }
                AstKind::ArrowFunctionExpression(it) => {
                    let open = it.return_type.is_none() && outline.shows(it.span.start);
                    if !(it.is_expression() && open) {
                        outline.regions.push((it.body.span(), false));
                    }
                    returns.insert(node.id(), open);
                }
                AstKind::ReturnStatement(it) => {
                    let function = nodes
                        .ancestor_ids(node.id())
                        .find_map(|parent| returns.get(&parent));
                    if function == Some(&true) {
                        outline.regions.push((it.span, true));
                    }
                }
                _ => {}
            }
        }
        outline
    }

    fn shows(&self, offset: u32) -> bool {
        self.regions
            .iter()
            .rev()
            .find(|(span, _)| span.start <= offset && offset < span.end)
            .is_none_or(|(_, shown)| *shown)
    }

    fn text(&self, span: Span) -> String {
        let inside = |offset: &u32| span.start < *offset && *offset < span.end;
        let mut edges = self
            .regions
            .iter()
            .flat_map(|(region, _)| [region.start, region.end])
            .filter(inside)
            .chain([span.start, span.end])
            .collect::<Vec<_>>();
        edges.sort_unstable();
        edges
            .windows(2)
            .filter(|edge| self.shows(edge[0]))
            .map(|edge| text(self.source, Span::new(edge[0], edge[1])))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

pub(super) fn contracts(source: &str, origin: Position) -> Vec<Contract> {
    analyze(source, |semantic| {
        let outline = Outline::new(source, semantic);
        let mut found = Vec::new();
        visit(source, origin, semantic, |declaration, node, span| {
            if !outline.shows(span.start) {
                return;
            }
            let (end, required) = match node {
                AstKind::Class(it) => (it.body.span.start, false),
                AstKind::TSInterfaceDeclaration(it) => (it.body.span.start, false),
                AstKind::TSEnumDeclaration(it) => (it.body.span.start, false),
                AstKind::TSPropertySignature(it) => (span.end, !it.optional),
                AstKind::TSMethodSignature(it) => (span.end, !it.optional),
                _ => (span.end, false),
            };
            let text = outline.text(Span::new(span.start, end));
            found.push(Contract::new(declaration, &text, required));
        });
        found
    })
}

/// Text of the calls that declare what a component accepts and exposes.
pub(super) fn macros(source: &str) -> String {
    analyze(source, |semantic| {
        let outline = Outline::new(source, semantic);
        semantic
            .nodes()
            .iter()
            .filter_map(|node| match node.kind() {
                AstKind::CallExpression(it) => Some(it),
                _ => None,
            })
            .filter(|call| {
                let callee = call.callee.get_identifier_reference();
                callee.is_some_and(|callee| MACROS.contains(&callee.name.as_str()))
            })
            .map(|call| outline.text(call.span))
            .collect()
    })
}

/// Start of the called name in each call.
pub(super) fn calls(text: &str, origin: Position) -> Vec<Position> {
    let lines = Lines::new(text, origin);
    analyze(text, |semantic| {
        semantic
            .nodes()
            .iter()
            .filter_map(|node| match node.kind() {
                AstKind::CallExpression(it) => Some(&it.callee),
                AstKind::NewExpression(it) => Some(&it.callee),
                _ => None,
            })
            .map(|callee| match callee.get_inner_expression() {
                Expression::StaticMemberExpression(it) => it.property.span,
                callee => callee.span(),
            })
            .map(|name| lines.position(name.start as usize))
            .collect()
    })
}
