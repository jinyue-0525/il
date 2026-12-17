use super::{
    CLASS, Declaration, ENUM, FUNCTION, INTERFACE, Kind, NAME, Source, VARIABLE,
    VARIABLE_DECLARATION, child, walk,
};
use anyhow::Result;
use lsp_types::Position;

const SCRIPT: &str = "script_element";
const STYLE: &str = "style_element";
const CONTENT: &str = "raw_text";
const RULE: &str = "rule_set";
const SELECTORS: &str = "selectors";
const EXPORT: &str = "export_statement";
const LEXICAL: &str = "lexical_declaration";

pub(super) fn vue(text: &str) -> Result<Vec<Declaration>> {
    let html = Source::parse(text, tree_sitter_html::LANGUAGE.into(), Position::default())?;
    let root = html.tree.root_node();
    let mut declarations = Vec::new();
    for block in root.named_children(&mut root.walk()) {
        let parse = match block.kind() {
            SCRIPT => script,
            STYLE => styles,
            _ => continue,
        };
        if let Some(body) = child(block, CONTENT) {
            declarations.extend(parse(html.text(body), html.start(body))?);
        }
    }
    Ok(declarations)
}

pub(super) fn script(text: &str, origin: Position) -> Result<Vec<Declaration>> {
    let source = Source::parse(text, tree_sitter_typescript::LANGUAGE_TSX.into(), origin)?;
    let mut declarations = Vec::new();
    walk(source.tree.root_node(), &mut |node| {
        let kind = match node.kind() {
            FUNCTION => Kind::Function,
            "method_definition" => Kind::Method,
            VARIABLE => Kind::Variable,
            CLASS => Kind::Class,
            INTERFACE => Kind::Interface,
            ENUM => Kind::Enum,
            "property_signature" => Kind::Property,
            "type_alias_declaration" => Kind::Symbol,
            _ => return,
        };
        if let Some(id) = node.child_by_field_name(NAME) {
            let span = node
                .parent()
                .filter(|parent| matches!(parent.kind(), LEXICAL | VARIABLE_DECLARATION | EXPORT))
                .unwrap_or(node);
            declarations.push(source.declaration(id, span, kind, source.text(id).to_owned()));
        }
    });
    Ok(declarations)
}

pub(super) fn styles(text: &str, origin: Position) -> Result<Vec<Declaration>> {
    let source = Source::parse(text, tree_sitter_css::LANGUAGE.into(), origin)?;
    let mut declarations = Vec::new();
    walk(source.tree.root_node(), &mut |node| {
        if node.kind() == RULE
            && let Some(id) = child(node, SELECTORS)
        {
            declarations.push(source.declaration(
                id,
                node,
                Kind::Symbol,
                source.text(id).to_owned(),
            ));
        }
    });
    Ok(declarations)
}
