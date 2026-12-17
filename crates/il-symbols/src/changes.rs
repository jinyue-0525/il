use super::{Declaration, Kind, VUE, grammar, jvm, mentions, parse, script, web};
use anyhow::Result;
use lsp_types::Position;
use std::collections::HashSet;

// Lombok derives constructor parameters from these fields.
const ALL_FIELDS: [&str; 2] = ["@AllArgsConstructor", "@Value"];
const FINAL_FIELDS: [&str; 2] = ["@RequiredArgsConstructor", "@Data"];
const FINAL: &str = "final ";

/// The part of a declaration that other files rely on.
pub(super) struct Contract {
    pub declaration: Declaration,
    pub text: String,
    /// Implementations and literals of the owner must provide this member.
    pub required: bool,
}

impl Contract {
    pub fn new(declaration: Declaration, text: &str, required: bool) -> Self {
        Self {
            declaration,
            text: text.split_whitespace().collect::<Vec<_>>().join(" "),
            required,
        }
    }

    fn key(&self) -> (&str, &str) {
        (&self.declaration.signature, &self.text)
    }

    /// Whether a field of this type is a parameter of its generated constructor.
    fn constructs(&self, field: &Contract) -> bool {
        let annotated = |names: &[&str]| names.iter().any(|name| self.text.contains(name));
        field.declaration.kind == Kind::Field.label()
            && (annotated(&ALL_FIELDS) || annotated(&FINAL_FIELDS) && field.text.contains(FINAL))
    }
}

/// What differs between two versions of a source for the files that use it.
#[derive(Debug, Default)]
pub struct Changes {
    /// Declarations of the old version that are gone or read differently.
    pub removed: Vec<Declaration>,
    /// Types of the new version whose subtypes must provide another member.
    pub extended: Vec<Declaration>,
    /// Types of the new version that are created differently.
    pub reshaped: Vec<Declaration>,
    /// Types of the old version whose members changed, for scripts.
    pub altered: Vec<Declaration>,
}

fn contracts(language: &str, text: &str) -> Result<Vec<Contract>> {
    if language == VUE {
        return web::contracts(text);
    }
    match grammar(language) {
        Some(grammar) => Ok(jvm::contracts(&parse(text, grammar)?)),
        None => Ok(script::contracts(text, Position::default())),
    }
}

fn find<'a>(contracts: &'a [Contract], signature: &str) -> Option<&'a Contract> {
    contracts
        .iter()
        .find(|c| c.declaration.signature == signature)
}

fn push(list: &mut Vec<Declaration>, declaration: &Declaration) {
    if !list.contains(declaration) {
        list.push(declaration.clone());
    }
}

pub fn changes(language: &str, before: &str, after: &str) -> Result<Changes> {
    let (old, new) = (contracts(language, before)?, contracts(language, after)?);
    let (known, current) = (
        old.iter().map(Contract::key).collect::<HashSet<_>>(),
        new.iter().map(Contract::key).collect::<HashSet<_>>(),
    );
    let removed = old.iter().filter(|c| !current.contains(&c.key()));
    let added = new.iter().filter(|c| !known.contains(&c.key()));
    let scripted = grammar(language).is_none();
    let mut changes = Changes::default();
    for contract in removed.clone() {
        let declaration = &contract.declaration;
        // Users of a deleted type fail on its name, so its members need no search of their own.
        let owner = declaration.owner();
        if owner == declaration.signature
            || find(&old, owner).is_none()
            || find(&new, owner).is_some()
        {
            push(&mut changes.removed, declaration);
        }
    }
    for contract in added.clone().filter(|c| c.required) {
        let owner = contract.declaration.owner();
        if let Some(owner) = find(&new, owner).filter(|_| find(&old, owner).is_some()) {
            let list = if scripted {
                &mut changes.reshaped
            } else {
                &mut changes.extended
            };
            push(list, &owner.declaration);
        }
    }
    for contract in added.chain(removed) {
        if let Some(owner) = find(&new, contract.declaration.owner())
            && owner.constructs(contract)
        {
            push(&mut changes.reshaped, &owner.declaration);
        }
    }
    if scripted {
        for declaration in &changes.removed {
            if let Some(owner) = find(&old, declaration.owner())
                && owner.declaration != *declaration
            {
                push(&mut changes.altered, &owner.declaration);
            }
        }
        let seeds = |list: &[Declaration], narrow: bool| {
            let names = list.iter().filter(|d| d.owner() == d.signature);
            names.map(|d| (d.name.clone(), narrow)).collect::<Vec<_>>()
        };
        let queue = [
            seeds(&changes.removed, false),
            seeds(&changes.reshaped, false),
            seeds(&changes.altered, true),
        ];
        for declaration in spread(&old, queue.concat()) {
            push(&mut changes.removed, &declaration);
        }
    }
    Ok(changes)
}

/// A name whose type changed. Only its members did when it is narrow, so just the components
/// that take it as their properties change with it.
type Seed = (String, bool);

/// Scripts infer types and compare them by structure, so a changed declaration also changes
/// those that mention it.
fn spread(contracts: &[Contract], mut queue: Vec<Seed>) -> Vec<Declaration> {
    let mut found = Vec::new();
    while let Some((name, narrow)) = queue.pop() {
        for contract in contracts {
            let component = contract.declaration.name.is_empty();
            let owner = contract.declaration.owner();
            if narrow && !component || owner == name || !mentions(&contract.text, &name) {
                continue;
            }
            let declaration = &find(contracts, owner).unwrap_or(contract).declaration;
            if !found.contains(declaration) {
                found.push(declaration.clone());
                queue.push((declaration.name.clone(), false));
            }
        }
    }
    found
}

/// Declarations of another script that change with a name it imports.
pub fn followers(language: &str, text: &str, name: &str, narrow: bool) -> Result<Vec<Declaration>> {
    let seed = (name.to_owned(), narrow);
    Ok(spread(&contracts(language, text)?, vec![seed]))
}
