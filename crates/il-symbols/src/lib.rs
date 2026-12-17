mod changes;
mod jvm;
mod lines;
pub mod modules;
mod query;
mod script;
mod web;

use anyhow::{Context, Result};
use lines::Lines;
use lsp_types::{Position, Range};
use tree_sitter::{Language, Node, Parser, Tree};

pub use changes::{Changes, changes, followers};
pub use jvm::java_call_sites;
pub use query::{NameQuery, match_name};
pub use web::call_sites;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declaration {
    pub name: String,
    pub signature: String,
    pub kind: String,
    pub position: Position,
    pub range: Range,
}

impl Declaration {
    pub fn contains_name(&self, position: Position) -> bool {
        self.position.line == position.line
            && self.position.character <= position.character
            && position.character
                < self.position.character + self.name.encode_utf16().count() as u32
    }

    pub fn is_type(&self) -> bool {
        is_type(&self.kind)
    }

    pub fn is_callable(&self) -> bool {
        [Kind::Function, Kind::Method, Kind::Constructor]
            .iter()
            .any(|kind| kind.label() == self.kind)
    }

    pub fn owner(&self) -> &str {
        self.signature
            .split_once(query::MEMBER)
            .map_or(&self.signature, |(owner, _)| owner)
    }

    pub fn member(&self, name: &str) -> String {
        format!("{}{}{name}", self.owner(), query::MEMBER)
    }
}

pub fn is_type(kind: &str) -> bool {
    TYPES.iter().any(|known| known.label() == kind)
}

pub fn declarations(language: &str, text: &str) -> Result<Vec<Declaration>> {
    if let Some(grammar) = grammar(language) {
        return Ok(jvm::declarations(&parse(text, grammar)?));
    }
    match language {
        VUE => web::vue(text),
        "css" => web::styles(text, Position::default()),
        "typescript" | "typescriptreact" | "javascript" | "javascriptreact" | "ts" | "tsx"
        | "js" | "jsx" => Ok(script::declarations(text, Position::default())),
        _ => Ok(Vec::new()),
    }
}

/// Whether a text holds a name as a whole identifier.
pub fn mentions(text: &str, name: &str) -> bool {
    let identifier = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$');
    !name.is_empty()
        && text.match_indices(name).any(|(start, _)| {
            !text[..start].ends_with(identifier)
                && !text[start + name.len()..].starts_with(identifier)
        })
}

/// Grammar of a JVM language.
fn grammar(language: &str) -> Option<Language> {
    match language {
        "java" => Some(tree_sitter_java::LANGUAGE.into()),
        "kotlin" | "kt" | "kts" => Some(tree_sitter_kotlin_sg::LANGUAGE.into()),
        _ => None,
    }
}

fn parse(text: &str, grammar: Language) -> Result<Source<'_>> {
    Source::parse(text, grammar, Position::default())
}

const VUE: &str = "vue";
const NAME: &str = "name";
const CLASS: &str = "class_declaration";
const INTERFACE: &str = "interface_declaration";
const ENUM: &str = "enum_declaration";
const FUNCTION: &str = "function_declaration";
const VARIABLE: &str = "variable_declarator";
const VARIABLE_DECLARATION: &str = "variable_declaration";
const INCOMPLETE_PARSE: &str = "Tree-sitter 未完成语法解析";

#[derive(Clone, Copy)]
enum Kind {
    Class,
    Interface,
    Enum,
    Object,
    Record,
    Annotation,
    Method,
    Constructor,
    Function,
    Field,
    Property,
    Variable,
    Symbol,
}

const TYPES: [Kind; 6] = [
    Kind::Class,
    Kind::Interface,
    Kind::Enum,
    Kind::Object,
    Kind::Record,
    Kind::Annotation,
];

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Self::Class => "class",
            Self::Interface => "interface",
            Self::Enum => "enum",
            Self::Object => "object",
            Self::Record => "record",
            Self::Annotation => "annotation",
            Self::Method => "method",
            Self::Constructor => "constructor",
            Self::Function => "function",
            Self::Field => "field",
            Self::Property => "property",
            Self::Variable => "variable",
            Self::Symbol => "symbol",
        }
    }
}

struct Source<'a> {
    text: &'a str,
    tree: Tree,
    lines: Lines,
}

impl<'a> Source<'a> {
    fn parse(text: &'a str, language: Language, origin: Position) -> Result<Self> {
        let mut parser = Parser::new();
        parser.set_language(&language)?;
        let tree = parser.parse(text, None).context(INCOMPLETE_PARSE)?;
        Ok(Self {
            text,
            tree,
            lines: Lines::new(text, origin),
        })
    }

    fn text(&self, node: Node) -> &'a str {
        &self.text[node.byte_range()]
    }

    fn start(&self, node: Node) -> Position {
        self.lines.position(node.start_byte())
    }

    fn range(&self, node: Node) -> Range {
        self.lines.range(node.byte_range())
    }

    fn declaration(&self, id: Node, node: Node, kind: Kind, signature: String) -> Declaration {
        Declaration {
            name: self.text(id).to_owned(),
            signature,
            kind: kind.label().to_owned(),
            position: self.start(id),
            range: self.range(node),
        }
    }
}

fn child<'a>(node: Node<'a>, kind: &str) -> Option<Node<'a>> {
    node.named_children(&mut node.walk())
        .find(|child| child.kind() == kind)
}

fn walk(node: Node, visit: &mut impl FnMut(Node)) {
    visit(node);
    for part in node.named_children(&mut node.walk()) {
        walk(part, visit);
    }
}
