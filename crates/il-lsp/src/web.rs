use crate::{Session, Unsupported, documents::uri, messages, protocol::TYPESCRIPT};
use anyhow::{Result, bail};
use lsp_types::request::{ExecuteCommand, Request};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use url::Url;

pub const REQUEST: &str = "tsserver/request";
const RESPONSE: &str = "tsserver/response";
const TSSERVER: &str = "typescript.tsserverRequest";
const REFERENCES: &str = "fileReferences";
const CONFIGS: [&str; 2] = ["tsconfig.json", "jsconfig.json"];
const SOURCE: &str = "src";
const DECLARATION_SUFFIX: &str = ".d.ts";
const OPTIONS: &str = "NODE_OPTIONS";
const ROOT: &str = "IL_WEB_ROOT";
const DENIED: &str = "IL_PLUGIN_DENIED";

// The TypeScript service forks tsserver, so the module restriction must propagate through its environment.
const MODULE_POLICY: &str = r#"
import { registerHooks } from 'node:module';
import { realpathSync } from 'node:fs';
import { isAbsolute, relative, sep } from 'node:path';
import { fileURLToPath } from 'node:url';
const root = realpathSync(process.env.IL_WEB_ROOT);
registerHooks({ resolve(specifier, context, next) {
  const result = next(specifier, context);
  if (result.url.startsWith('file:')) {
    const path = relative(root, fileURLToPath(result.url));
    if (isAbsolute(path) || path === '..' || path.startsWith('..' + sep)) throw Error(process.env.IL_PLUGIN_DENIED);
  }
  return result;
} });
"#;

pub fn web_env(packages: &Path) -> HashMap<String, String> {
    let policy = utf8_percent_encode(MODULE_POLICY, NON_ALPHANUMERIC);
    HashMap::from([
        (
            OPTIONS.into(),
            format!("--import=data:text/javascript,{policy}"),
        ),
        (ROOT.into(), packages.to_string_lossy().into_owned()),
        (DENIED.into(), messages::PLUGIN_BLOCKED.into()),
    ])
}

#[derive(Deserialize)]
struct Point {
    line: u32,
    offset: u32,
}

impl Point {
    fn position(self) -> lsp_types::Position {
        lsp_types::Position::new(self.line - 1, self.offset - 1)
    }
}

#[derive(Deserialize)]
struct Reference {
    file: PathBuf,
    start: Point,
    end: Point,
}

#[derive(Deserialize)]
struct References {
    refs: Vec<Reference>,
}

impl Session {
    pub(crate) async fn open_typescript(&self, files: &[PathBuf]) -> Result<()> {
        let root = &self.0.launch.root;
        if CONFIGS.iter().any(|name| root.join(name).is_file()) {
            let source = root.join(SOURCE);
            if let Some(file) = files
                .iter()
                .find(|p| {
                    p.starts_with(&source) && !p.to_string_lossy().ends_with(DECLARATION_SUFFIX)
                })
                .or_else(|| files.first())
            {
                self.open(&uri(file)?).await?;
            }
        } else {
            // Inferred projects only know open files and their dependencies.
            for file in files {
                self.open(&uri(file)?).await?;
            }
        }
        Ok(())
    }

    async fn tsserver(&self, command: &str, args: Value) -> Result<Value> {
        let supported = self.0.capabilities.read().raw["executeCommandProvider"]["commands"]
            .as_array()
            .is_some_and(|commands| commands.iter().any(|cmd| cmd == TSSERVER));
        if !supported {
            bail!(Unsupported(TSSERVER.into()));
        }
        let mut response = self
            .request(
                ExecuteCommand::METHOD,
                json!({"command":TSSERVER,"arguments":[command,args]}),
            )
            .await?;
        Ok(response["body"].take())
    }

    pub(crate) fn forward(&self, params: Value) -> Result<()> {
        let [(sequence, command, args)]: [(i64, String, Value); 1] =
            serde_json::from_value(params)?;
        let Some(peer) = &self.0.launch.peer else {
            bail!(Unsupported(TYPESCRIPT.into()));
        };
        let peer = peer.clone();
        let client = self.clone();
        tokio::spawn(async move {
            let result = async {
                if let Some(file) = args["file"].as_str() {
                    peer.open(&uri(Path::new(file))?).await?;
                }
                peer.tsserver(&command, args).await
            }
            .await;
            let body = match result {
                Ok(body) => body,
                Err(error) => {
                    client.fail(error.to_string());
                    Value::Null
                }
            };
            if let Err(error) = client.notify(RESPONSE, json!([[sequence, body]])) {
                client.fail(error.to_string());
            }
        });
        Ok(())
    }

    pub async fn file_references(&self, document: &str) -> Result<Value> {
        let file = Url::parse(document)?
            .to_file_path()
            .map_err(|_| anyhow::anyhow!(messages::INVALID_FILE))?;
        let body = self
            .tsserver(
                REFERENCES,
                json!({"file":file.to_string_lossy().replace('\\', "/")}),
            )
            .await?;
        let references: References = serde_json::from_value(body)?;
        let locations: Result<Vec<_>> = references
            .refs
            .into_iter()
            .map(|entry| {
                let range = lsp_types::Range::new(entry.start.position(), entry.end.position());
                Ok(json!({"uri":uri(&entry.file)?,"range":range}))
            })
            .collect();
        Ok(Value::Array(locations?))
    }
}
