use crate::documents::Watcher;
use anyhow::Result;
use lsp_types::notification::{self as note, Notification};
use lsp_types::request::{self as req, Request};
use lsp_types::{ConfigurationParams, RegistrationParams, UnregistrationParams};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;

pub const CONTENT: &str = "workspace/textDocumentContent";
pub const JDT: &str = "jdtls";
pub const KOTLIN: &str = "kotlin-analyzer";
pub const IDEA: &str = "jetbrains";
pub const PYRIGHT: &str = "pyright";
pub const TYPESCRIPT: &str = "typescript-language-server";
pub const VUE: &str = "vue-language-server";
pub const PUSH: &str = "push";
pub const PULL: &str = "pull";
pub const NONE: &str = "none";
pub const DIAGNOSTIC: &str = "diagnostic";
pub const PUBLISHED: &str = "publishDiagnostics";
const PROVIDER: &str = "Provider";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feature {
    Symbols,
    Outline,
    Refs,
    Def,
    Impl,
    Calls,
    Check,
}

impl Feature {
    const ALL: [Self; 7] = [
        Self::Symbols,
        Self::Outline,
        Self::Refs,
        Self::Def,
        Self::Impl,
        Self::Calls,
        Self::Check,
    ];

    pub const fn method(self) -> &'static str {
        match self {
            Self::Symbols => req::WorkspaceSymbolRequest::METHOD,
            Self::Outline => req::DocumentSymbolRequest::METHOD,
            Self::Refs => req::References::METHOD,
            Self::Def => req::GotoDefinition::METHOD,
            Self::Impl => req::GotoImplementation::METHOD,
            Self::Calls => req::CallHierarchyPrepare::METHOD,
            Self::Check => req::DocumentDiagnosticRequest::METHOD,
        }
    }

    const fn capability(self) -> &'static str {
        match self {
            Self::Symbols => "workspaceSymbolProvider",
            Self::Outline => "documentSymbolProvider",
            Self::Refs => "referencesProvider",
            Self::Def => "definitionProvider",
            Self::Impl => "implementationProvider",
            Self::Calls => "callHierarchyProvider",
            Self::Check => "diagnosticProvider",
        }
    }
}

#[derive(Default)]
pub struct Capabilities {
    pub raw: Value,
    methods: HashMap<String, String>,
    pub watchers: HashMap<String, Vec<Watcher>>,
    pub published: bool,
}

impl Capabilities {
    pub fn supports(&self, feature: Feature, excluded: &[String]) -> bool {
        let method = feature.method();
        !excluded.iter().any(|m| m == method)
            && (matches!(
                self.raw[feature.capability()],
                Value::Object(_) | Value::Bool(true)
            ) || self.methods.values().any(|m| m == method))
    }

    pub fn list(&self, excluded: &[String], push: bool) -> Vec<String> {
        let mut names: Vec<_> = Feature::ALL
            .into_iter()
            .filter(|&feature| self.supports(feature, excluded))
            .map(|feature| feature.capability().trim_end_matches(PROVIDER).to_owned())
            .collect();
        if push || self.published {
            names.push(note::PublishDiagnostics::METHOD.to_owned());
        }
        if self.raw["workspace"]["textDocumentContent"].is_object() {
            names.push(CONTENT.to_owned());
        }
        names
    }

    pub fn register(&mut self, params: Value, root: &Path) -> Result<()> {
        let params: RegistrationParams = serde_json::from_value(params)?;
        for registration in params.registrations {
            if registration.method == note::DidChangeWatchedFiles::METHOD
                && let Some(options) = registration.register_options
            {
                let watchers = Watcher::from_options(options, root)?;
                self.watchers.insert(registration.id.clone(), watchers);
            }
            self.methods.insert(registration.id, registration.method);
        }
        Ok(())
    }

    pub fn unregister(&mut self, params: Value) -> Result<()> {
        let params: UnregistrationParams = serde_json::from_value(params)?;
        for registration in params.unregisterations {
            self.methods.remove(&registration.id);
            self.watchers.remove(&registration.id);
        }
        Ok(())
    }
}

pub fn configuration(settings: &Value, params: Value) -> Result<Value> {
    let params: ConfigurationParams = serde_json::from_value(params)?;
    let values = params.items.into_iter().map(|item| match item.section {
        Some(section) if !section.is_empty() => section
            .split('.')
            .fold(settings, |value, key| &value[key])
            .clone(),
        _ if settings.is_null() => json!({}),
        _ => settings.clone(),
    });
    Ok(Value::Array(values.collect()))
}

pub fn client_capabilities(extra: &Value) -> Value {
    let mut capabilities = json!({
        "general": { "positionEncodings": [lsp_types::PositionEncodingKind::UTF16] },
        "workspace": {
            "configuration": true, "workspaceFolders": true, "applyEdit": false,
            "symbol": {}, "didChangeWatchedFiles": { "dynamicRegistration": true },
            "diagnostics": { "refreshSupport": true }, "textDocumentContent": {}
        },
        "window": { "workDoneProgress": true },
        "textDocument": {
            "synchronization": { "didSave": true }, "references": {},
            "implementation": { "linkSupport": true }, "definition": { "linkSupport": true },
            "documentSymbol": { "hierarchicalDocumentSymbolSupport": true },
            "callHierarchy": {}, "diagnostic": { "relatedDocumentSupport": true },
            "publishDiagnostics": { "versionSupport": true }
        }
    });
    if let (Some(base), Some(overrides)) = (capabilities.as_object_mut(), extra.as_object()) {
        base.extend(overrides.clone());
    }
    capabilities
}
