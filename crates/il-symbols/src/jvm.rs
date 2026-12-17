use super::changes::Contract;
use super::query::{MEMBER, QUALIFIER};
use super::{
    CLASS, Declaration, ENUM, FUNCTION, INTERFACE, Kind, NAME, Source, VARIABLE,
    VARIABLE_DECLARATION, child, walk,
};
use anyhow::Result;
use lsp_types::{Position, Range};
use std::collections::HashMap;
use tree_sitter::Node;

const IDENTIFIER: &str = "identifier";
const SIMPLE_NAME: &str = "simple_identifier";
const TYPE_NAME: &str = "type_identifier";
const FIELD: &str = "field_declaration";
const METHOD: &str = "method_declaration";
const CONSTRUCTOR: &str = "constructor_declaration";
const BODY: &str = "function_body";
const PARAMETERS: &str = "parameters";
const VALUE_PARAMETERS: &str = "function_value_parameters";
const VARIADIC: &str = "spread_parameter";
const INVOCATION: &str = "method_invocation";

#[derive(Clone, Copy)]
enum Scope {
    Package,
    Type,
    Local,
}

struct Index<'a> {
    source: &'a Source<'a>,
    imports: HashMap<&'a str, &'a str>,
    path: String,
    declarations: Vec<Declaration>,
    /// Declarations without their bodies.
    headers: Vec<std::ops::Range<usize>>,
}

fn index<'a>(source: &'a Source) -> Index<'a> {
    let mut index = Index {
        source,
        imports: HashMap::new(),
        path: String::new(),
        declarations: Vec::new(),
        headers: Vec::new(),
    };
    index.visit_children(source.tree.root_node(), Scope::Package);
    index
}

pub(super) fn declarations(source: &Source) -> Vec<Declaration> {
    index(source).declarations
}

/// Strings in a header belong to annotations and do not change what it declares.
fn unquoted(header: &str) -> String {
    let (mut quoted, mut escaped) = (false, false);
    header
        .chars()
        .filter(|c| {
            let hidden = quoted;
            if *c == '"' && !escaped {
                quoted = !quoted;
            }
            escaped = *c == '\\' && !escaped;
            !hidden
        })
        .collect()
}

pub(super) fn contracts(source: &Source) -> Vec<Contract> {
    let Index {
        declarations,
        headers,
        ..
    } = index(source);
    declarations
        .into_iter()
        .zip(headers)
        .map(|(declaration, header)| {
            let end = source.lines.position(header.end);
            let required = declaration.kind == Kind::Method.label() && end == declaration.range.end;
            Contract::new(declaration, &unquoted(&source.text[header]), required)
        })
        .collect()
}

pub fn java_call_sites(text: &str) -> Result<HashMap<Range, Position>> {
    let source = Source::parse(text, tree_sitter_java::LANGUAGE.into(), Position::default())?;
    let mut calls = HashMap::new();
    walk(source.tree.root_node(), &mut |node| {
        if node.kind() == INVOCATION
            && let Some(id) = node.child_by_field_name(NAME)
        {
            calls.insert(source.range(node), source.start(id));
        }
    });
    Ok(calls)
}

impl Index<'_> {
    fn visit_children(&mut self, node: Node, scope: Scope) {
        for child in node.named_children(&mut node.walk()) {
            self.visit(child, scope);
        }
    }

    fn visit(&mut self, node: Node, scope: Scope) {
        if matches!(scope, Scope::Local) && node.kind() != FUNCTION {
            self.visit_children(node, scope);
            return;
        }
        let mut span = node;
        let mut id = node
            .child_by_field_name(NAME)
            .or_else(|| child(node, TYPE_NAME))
            .or_else(|| child(node, SIMPLE_NAME));
        let kind = match node.kind() {
            "package_declaration" | "package_header" => {
                if let Some(name) = qualified_name(node) {
                    self.path.push_str(self.source.text(name));
                }
                return;
            }
            "import_declaration" | "import_header" => {
                if let Some(name) = qualified_name(node)
                    && child(node, "asterisk").is_none()
                    && child(node, "wildcard_import").is_none()
                {
                    let path = self.source.text(name);
                    if let Some((_, short)) = path.rsplit_once(QUALIFIER) {
                        let alias =
                            child(node, "import_alias").and_then(|alias| child(alias, TYPE_NAME));
                        self.imports
                            .insert(alias.map_or(short, |alias| self.source.text(alias)), path);
                    }
                }
                return;
            }
            "import_list"
            | "class_body"
            | "interface_body"
            | "enum_body"
            | "enum_body_declarations"
            | "enum_class_body"
            | "primary_constructor"
            | "annotation_type_body"
            | FIELD
            | "constant_declaration" => {
                self.visit_children(node, scope);
                return;
            }
            CLASS
                if node
                    .children(&mut node.walk())
                    .any(|n| n.kind() == "interface") =>
            {
                Kind::Interface
            }
            CLASS => Kind::Class,
            INTERFACE => Kind::Interface,
            ENUM => Kind::Enum,
            "record_declaration" => Kind::Record,
            "object_declaration" => Kind::Object,
            "annotation_type_declaration" => Kind::Annotation,
            CONSTRUCTOR => Kind::Constructor,
            METHOD | FUNCTION => match scope {
                Scope::Type => Kind::Method,
                Scope::Package | Scope::Local => Kind::Function,
            },
            VARIABLE => {
                if let Some(parent) = node.parent() {
                    span = parent;
                }
                Kind::Field
            }
            "enum_constant" | "enum_entry" => Kind::Field,
            "class_parameter" if child(node, "binding_pattern_kind").is_some() => Kind::Property,
            "property_declaration" => {
                id = child(node, VARIABLE_DECLARATION)
                    .and_then(|variable| child(variable, SIMPLE_NAME));
                Kind::Property
            }
            _ => return,
        };
        let Some(id) = id else { return };
        let depth = self.path.len();
        let nested_type = matches!(
            kind,
            Kind::Class
                | Kind::Interface
                | Kind::Enum
                | Kind::Object
                | Kind::Record
                | Kind::Annotation
        );
        if depth > 0 {
            self.path
                .push(if matches!(scope, Scope::Type) && !nested_type {
                    MEMBER
                } else {
                    QUALIFIER
                });
        }
        self.path.push_str(self.source.text(id));
        if matches!(kind, Kind::Function | Kind::Method | Kind::Constructor) {
            self.parameters(node);
        }
        self.declarations
            .push(self.source.declaration(id, span, kind, self.path.clone()));
        let end = self
            .body(node)
            .map_or(span.end_byte(), |body| body.start_byte());
        self.headers.push(span.start_byte()..end);
        if nested_type {
            self.visit_children(node, Scope::Type);
        } else if node.kind() == FUNCTION
            && let Some(body) = child(node, BODY)
        {
            self.visit_children(body, Scope::Local);
        }
        self.path.truncate(depth);
    }

    /// The part that other files cannot rely on.
    fn body<'n>(&self, node: Node<'n>) -> Option<Node<'n>> {
        node.child_by_field_name("body")
            .or_else(|| child(node, "class_body"))
            .or_else(|| child(node, "enum_class_body"))
            // An expression body may define the return type.
            .or_else(|| child(node, BODY).filter(|body| !self.source.text(*body).starts_with('=')))
            .or_else(|| {
                node.child_by_field_name("value")
                    .filter(|_| node.kind() == VARIABLE)
            })
    }

    fn parameters(&mut self, node: Node) {
        let parameters = node
            .child_by_field_name(PARAMETERS)
            .or_else(|| child(node, VALUE_PARAMETERS));
        self.path.push('(');
        if let Some(parameters) = parameters {
            let mut cursor = parameters.walk();
            let values = parameters.named_children(&mut cursor).filter(|value| {
                matches!(value.kind(), "formal_parameter" | "parameter" | VARIADIC)
            });
            for (index, value) in values.enumerate() {
                if index > 0 {
                    self.path.push(',');
                }
                let type_node = value.child_by_field_name("type").or_else(|| {
                    value.named_children(&mut value.walk()).find(|node| {
                        !matches!(
                            node.kind(),
                            SIMPLE_NAME
                                | "modifiers"
                                | "parameter_modifiers"
                                | "type_modifiers"
                                | "marker_annotation"
                                | "annotation"
                        )
                    })
                });
                let text = self.source.text(type_node.unwrap_or(value));
                let end = text.find(['<', '[', '?']).unwrap_or(text.len());
                let (name, suffix) = text.split_at(end);
                self.path
                    .push_str(self.imports.get(name).copied().unwrap_or(name));
                self.path.push_str(suffix);
                if let Some(dimensions) = value.child_by_field_name("dimensions") {
                    self.path.push_str(self.source.text(dimensions));
                }
                if value.kind() == VARIADIC {
                    self.path.push_str("...");
                }
            }
        }
        self.path.push(')');
    }
}

fn qualified_name(node: Node) -> Option<Node> {
    child(node, "scoped_identifier").or_else(|| child(node, IDENTIFIER))
}
