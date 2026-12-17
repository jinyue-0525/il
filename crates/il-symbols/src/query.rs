use super::{Declaration, Kind};

pub(super) const MEMBER: char = '#';
pub(super) const QUALIFIER: char = '.';
// Lombok generates these accessors without source declarations.
const ACCESSORS: [&str; 3] = ["get", "is", "set"];

#[derive(Clone, Copy)]
enum Search {
    Keyword,
    Member,
    Exact,
}

pub struct NameQuery<'a> {
    input: &'a str,
    path: &'a str,
    keyword: &'a str,
    search: Search,
    accessor: Option<(&'a str, String)>,
}

impl<'a> NameQuery<'a> {
    pub fn new(input: &'a str, fuzzy: bool) -> Self {
        let (name, parameters) = split_signature(input);
        let (path, search) = match name.split_once(MEMBER) {
            Some((owner, _)) => (owner, Search::Member),
            None if fuzzy && parameters.is_empty() && !name.contains(QUALIFIER) => {
                (name, Search::Keyword)
            }
            None => (name, Search::Exact),
        };
        let accessor = name
            .split_once(MEMBER)
            .and_then(|(owner, member)| Some((member, property(owner, member)?)));
        Self {
            input,
            path,
            keyword: short_name(path),
            search,
            accessor,
        }
    }

    pub fn accessor(&self) -> Option<&'a str> {
        self.accessor.as_ref().map(|(member, _)| *member)
    }

    /// The short name of the declaration, or of its owner when a member is given.
    pub fn keyword(&self) -> &'a str {
        self.keyword
    }

    /// Whether a source can hold a match. Members are declared beside their owner.
    pub fn mentioned(&self, text: &str) -> bool {
        match self.search {
            Search::Keyword => contains_keyword(text, self.keyword),
            Search::Member | Search::Exact => text.contains(self.keyword),
        }
    }

    /// Whether a type found by its short name belongs to the requested package.
    pub fn accept(&self, name: &str, container: Option<&str>) -> bool {
        let (name, _) = split_signature(name);
        name == self.keyword
            && (!self.path.contains(QUALIFIER)
                || container.is_none_or(|container| {
                    self.path.rsplit_once(QUALIFIER) == Some((container, name))
                }))
    }

    pub fn matches(&self, declaration: &Declaration) -> bool {
        match self.search {
            Search::Member => match_name(&declaration.signature, self.input),
            // Constructors repeat the name of their class.
            _ if declaration.kind == Kind::Constructor.label() => false,
            Search::Keyword => contains_keyword(&declaration.name, self.keyword),
            Search::Exact => {
                declaration.name == self.keyword && match_name(&declaration.signature, self.input)
            }
        }
    }

    /// Orders results: the whole name first, then names that start with it, then the rest.
    pub fn distance(&self, signature: &str) -> u8 {
        let (path, _) = split_signature(signature);
        let name = path.rsplit([QUALIFIER, MEMBER]).next().unwrap_or(path);
        let (name, keyword) = (name.to_lowercase(), self.keyword.to_lowercase());
        match name.strip_prefix(&keyword) {
            Some("") => 0,
            Some(_) => 1,
            None => 2,
        }
    }

    pub fn matches_accessor(&self, declaration: &Declaration) -> bool {
        declaration.kind == Kind::Field.label()
            && self
                .accessor
                .as_ref()
                .is_some_and(|(_, field)| match_name(&declaration.signature, field))
    }
}

pub fn match_name(signature: &str, query: &str) -> bool {
    let (base, expected) = split_signature(query);
    let (name, actual) = split_signature(signature);
    let Some(prefix) = name.strip_suffix(base) else {
        return false;
    };
    if !prefix.is_empty() && !prefix.ends_with([QUALIFIER, MEMBER]) {
        return false;
    }
    if expected.is_empty() || actual == expected {
        return true;
    }
    let mut tokens = parameter_tokens(actual);
    parameter_tokens(expected).all(|b| {
        tokens.next().is_some_and(|a| {
            a == b
                || (!(a.contains(QUALIFIER) && b.contains(QUALIFIER))
                    && short_name(a) == short_name(b))
        })
    }) && tokens.next().is_none()
}

fn property(owner: &str, member: &str) -> Option<String> {
    let rest = ACCESSORS
        .iter()
        .find_map(|prefix| member.strip_prefix(prefix))?;
    let mut chars = rest.chars();
    let first = chars.next().filter(char::is_ascii_uppercase)?;
    Some(format!(
        "{owner}{MEMBER}{}{}",
        first.to_ascii_lowercase(),
        chars.as_str()
    ))
}

fn short_name(name: &str) -> &str {
    name.rsplit_once(QUALIFIER).map_or(name, |(_, short)| short)
}

fn contains_keyword(name: &str, keyword: &str) -> bool {
    name.to_lowercase().contains(&keyword.to_lowercase())
}

// Nested Kotlin functions include their enclosing callable in the qualified name.
fn split_signature(signature: &str) -> (&str, &str) {
    if signature.ends_with(')') {
        let mut depth = 0;
        for (index, ch) in signature.char_indices().rev() {
            match ch {
                ')' => depth += 1,
                '(' if depth == 1 => return signature.split_at(index),
                '(' => depth -= 1,
                _ => {}
            }
        }
    }
    (signature, "")
}

fn parameter_tokens(mut input: &str) -> impl Iterator<Item = &str> {
    let identifier = |ch: char| ch.is_alphanumeric() || matches!(ch, '_' | '$');
    std::iter::from_fn(move || {
        input = input.trim_start();
        let first = input.chars().next()?;
        let length = if identifier(first) {
            let end = input
                .find(|ch| !identifier(ch) && ch != QUALIFIER)
                .unwrap_or(input.len());
            input[..end].trim_end_matches(QUALIFIER).len()
        } else {
            first.len_utf8()
        };
        let (token, rest) = input.split_at(length);
        input = rest;
        Some(token)
    })
}
