use crate::{
    Session, Unsupported, messages,
    protocol::{CONTENT, IDEA, JDT, KOTLIN, VUE},
    web,
};
use anyhow::{Context, Result, bail};
use lsp_types::MessageType;
use lsp_types::notification::{self as note, Notification};
use lsp_types::request::{ExecuteCommand, Request};
use serde_json::{Value, json};

pub const VALIDATE: &str = "java/validateDocument";
const CONTENTS: &str = "java/classFileContents";
const STATUS: &str = "language/status";
const READY: &str = "ServiceReady";
const ERROR: &str = "Error";
const CLASSPATH_FAILURE: &str = "is not on its project's build path";
const GENERATED: [&str; 2] = [
    "target/generated-sources/",
    "target/generated-test-sources/",
];
const KOTLIN_READY: &str = "kotlin-analyzer/ready/";
const EXPORT: &str = "export";
const LICENSING: &str = "jetbrains/licensing/state";
const IMPORT: &str = "intellij/workspaceImportState";
const IDEA_READY: &str = "intellij/ready-for-test";
const DECOMPILE: &str = "decompile";
const BEGIN: &str = "begin";
const END: &str = "end";
const JDT_SCHEME: &str = "jdt:";
const IDEA_SCHEMES: [&str; 2] = ["jar:", "jrt:"];

impl Session {
    pub(crate) fn waits_for_import(&self) -> bool {
        matches!(self.id(), JDT | KOTLIN | IDEA)
            || self.0.launch.ready_progress.is_some()
            || self.pyright_pull()
    }

    pub(crate) fn notification(&self, method: &str, params: Value) -> Result<()> {
        let text = params["message"].as_str().unwrap_or_default();
        let error = params["type"] == json!(MessageType::ERROR);
        match (self.id(), method) {
            (_, note::PublishDiagnostics::METHOD) => self.publish(params)?,
            (VUE, web::REQUEST) => self.forward(params)?,
            (JDT, STATUS) => match params["type"].as_str() {
                Some(READY) => self.imported(),
                Some(ERROR) => self.fail(format!("{} {text}", messages::JAVA_IMPORT)),
                _ => {}
            },
            (JDT, note::LogMessage::METHOD)
                if error
                    && text.contains(CLASSPATH_FAILURE)
                    && !GENERATED
                        .iter()
                        .any(|path| text.replace('\\', "/").contains(path)) =>
            {
                self.fail(messages::JAVA_CLASSPATH.into());
            }
            (KOTLIN, note::ShowMessage::METHOD)
                if error
                    || params["type"] == json!(MessageType::WARNING)
                        && text.to_lowercase().contains(EXPORT) =>
            {
                self.fail(format!("{} {text}", messages::KOTLIN_IMPORT))
            }
            (_, note::Progress::METHOD) => {
                let token = params["token"].as_str();
                let kind = params["value"]["kind"].as_str();
                let kotlin = self.id() == KOTLIN
                    && kind == Some(BEGIN)
                    && token.is_some_and(|v| v.starts_with(KOTLIN_READY));
                let configured = kind == Some(END)
                    && token.is_some()
                    && token == self.0.launch.ready_progress.as_deref();
                if kotlin || configured {
                    self.imported();
                }
            }
            (IDEA, LICENSING) if params["featuresDeclined"] == true => {
                self.fail(messages::IDEA_LICENSE.into())
            }
            (IDEA, IMPORT) => {
                let failed = params["folders"].as_array().and_then(|folders| {
                    folders
                        .iter()
                        .find(|f| matches!(f["status"].as_str(), Some("FAILED" | "BLOCKED")))
                });
                if failed.is_some()
                    || matches!(params["phase"].as_str(), Some("FAILED" | "CANCELLED"))
                {
                    let reason = failed.and_then(|f| f["message"].as_str()).unwrap_or(text);
                    self.fail(format!("{} {reason}", messages::IMPORT_FAILED));
                }
            }
            (IDEA, IDEA_READY) => self.imported(),
            _ => {}
        }
        Ok(())
    }

    pub async fn read_virtual(&self, uri: &str) -> Result<String> {
        let response = match self.id() {
            JDT if uri.starts_with(JDT_SCHEME) => {
                self.request(CONTENTS, json!({"uri":uri})).await?
            }
            IDEA if IDEA_SCHEMES.iter().any(|prefix| uri.starts_with(prefix)) => {
                if !self.0.capabilities.read().raw["executeCommandProvider"].is_object() {
                    bail!(Unsupported(DECOMPILE.into()));
                }
                self.request(
                    ExecuteCommand::METHOD,
                    json!({"command":DECOMPILE,"arguments":[uri]}),
                )
                .await?["code"]
                    .take()
            }
            _ => {
                let scheme = uri.split(':').next().context(messages::INVALID_FILE)?;
                let supported = self.0.capabilities.read().raw["workspace"]["textDocumentContent"]
                    ["schemes"]
                    .as_array()
                    .is_some_and(|schemes| schemes.iter().any(|item| item == scheme));
                if !supported {
                    bail!(Unsupported(CONTENT.into()));
                }
                self.request(CONTENT, json!({"uri":uri})).await?["text"].take()
            }
        };
        match response {
            Value::String(text) if !text.is_empty() => Ok(text),
            _ => bail!(messages::NO_CONTENT),
        }
    }
}
