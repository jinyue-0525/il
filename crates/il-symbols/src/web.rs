use super::{Declaration, Kind, Source, VUE, changes::Contract, child, script, walk};
use anyhow::Result;
use lsp_types::{Position, Range};
use std::collections::HashSet;

const SCRIPT: &str = "script_element";
const STYLE: &str = "style_element";
const CONTENT: &str = "raw_text";
const RULE: &str = "rule_set";
const SELECTORS: &str = "selectors";

pub(super) fn vue(text: &str) -> Result<Vec<Declaration>> {
    let mut declarations = Vec::new();
    blocks(text, |kind, body, start| {
        declarations.extend(match kind {
            SCRIPT => script::declarations(body, start),
            STYLE => styles(body, start)?,
            _ => Vec::new(),
        });
        Ok(())
    })?;
    Ok(declarations)
}

pub(super) fn contracts(text: &str) -> Result<Vec<Contract>> {
    let mut found = Vec::new();
    let mut macros = String::new();
    scripts(VUE, text, |script, start| {
        found.extend(script::contracts(script, start));
        macros.push_str(&script::macros(script));
        Ok(())
    })?;
    // The component itself has no name in its source. Its file position stands for it.
    let component = Declaration {
        name: String::new(),
        signature: String::new(),
        kind: Kind::Symbol.label().to_owned(),
        position: Position::default(),
        range: Range::default(),
    };
    found.push(Contract::new(component, &macros, false));
    Ok(found)
}

fn blocks(text: &str, mut visit: impl FnMut(&str, &str, Position) -> Result<()>) -> Result<()> {
    let html = Source::parse(text, tree_sitter_html::LANGUAGE.into(), Position::default())?;
    let root = html.tree.root_node();
    for block in root.named_children(&mut root.walk()) {
        if let Some(body) = child(block, CONTENT) {
            visit(block.kind(), html.text(body), html.start(body))?;
        }
    }
    Ok(())
}

/// Visits each script with its position in the file. Vue components may hold two.
pub(super) fn scripts(
    language: &str,
    text: &str,
    mut visit: impl FnMut(&str, Position) -> Result<()>,
) -> Result<()> {
    if language == VUE {
        blocks(text, |kind, body, start| {
            if kind == SCRIPT {
                visit(body, start)?;
            }
            Ok(())
        })
    } else {
        visit(text, Position::default())
    }
}

/// Positions of the called names.
pub fn call_sites(language: &str, text: &str) -> Result<HashSet<Position>> {
    let mut found = HashSet::new();
    scripts(language, text, |script, start| {
        found.extend(script::calls(script, start));
        Ok(())
    })?;
    Ok(found)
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
