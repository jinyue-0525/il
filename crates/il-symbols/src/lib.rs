mod jvm;
mod query;
mod web;

use anyhow::{Context, Result};
use lsp_types::{Position, Range};
use tree_sitter::{Language, Node, Parser, Point, Tree};

pub use jvm::java_call_sites;
pub use query::{JvmQuery, match_name};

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
        TYPES.iter().any(|kind| kind.label() == self.kind)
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

pub fn declarations(language: &str, text: &str) -> Result<Vec<Declaration>> {
    let grammar = match language {
        "java" => tree_sitter_java::LANGUAGE,
        "kotlin" | "kt" | "kts" => tree_sitter_kotlin_sg::LANGUAGE,
        "vue" => return web::vue(text),
        "css" => return web::styles(text, Position::default()),
        "typescript" | "typescriptreact" | "javascript" | "javascriptreact" | "ts" | "tsx"
        | "js" | "jsx" => return web::script(text, Position::default()),
        _ => return Ok(Vec::new()),
    };
    let source = Source::parse(text, grammar.into(), Position::default())?;
    Ok(jvm::declarations(&source))
}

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
    origin: Position,
}

impl<'a> Source<'a> {
    fn parse(text: &'a str, language: Language, origin: Position) -> Result<Self> {
        let mut parser = Parser::new();
        parser.set_language(&language)?;
        let tree = parser.parse(text, None).context(INCOMPLETE_PARSE)?;
        Ok(Self { text, tree, origin })
    }

    fn text(&self, node: Node) -> &'a str {
        &self.text[node.byte_range()]
    }

    // Tree-sitter measures columns in bytes. LSP measures UTF-16 code units.
    fn position(&self, point: Point, byte: usize) -> Position {
        let column = self.text[byte - point.column..byte].encode_utf16().count() as u32;
        let offset = if point.row == 0 {
            self.origin.character
        } else {
            0
        };
        Position::new(self.origin.line + point.row as u32, offset + column)
    }

    fn start(&self, node: Node) -> Position {
        self.position(node.start_position(), node.start_byte())
    }

    fn range(&self, node: Node) -> Range {
        Range::new(
            self.start(node),
            self.position(node.end_position(), node.end_byte()),
        )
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
