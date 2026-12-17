use crate::{daemon, management, messages as msg, render, workspace::Workspace};
use anyhow::{Result, anyhow, bail, ensure};
use clap::{Parser, ValueEnum};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{env, path::PathBuf, process::ExitCode};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const BUILD: &str = env!("IL_BUILD");
pub const ENGINE: &str = env!("IL_ENGINE");
pub const PROTOCOL: u32 = 2;
pub const FAILURE: u8 = 2;
pub const ATTENTION: u8 = 1;
pub const APP: &str = "il";
pub const DAEMON: &str = "--daemon";
const JSON: &str = "--json";

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Command {
    Symbol,
    Refs,
    Impl,
    Def,
    Source,
    Check,
    Callers,
    Callees,
    Start,
    Status,
    Stop,
    Languages,
    Servers,
    Doctor,
    Install,
    Update,
    Uninstall,
    Registry,
    Setup,
}

#[derive(Parser, Serialize, Deserialize, Debug, Clone)]
#[command(disable_help_flag = true, disable_version_flag = true)]
pub struct Query {
    pub command: Command,
    pub target: Option<String>,
    #[arg(long)]
    pub server: Option<String>,
    #[arg(long, default_value_t = 1)]
    pub depth: usize,
    #[arg(long)]
    pub changed: bool,
    #[arg(long)]
    pub all: bool,
    #[arg(long)]
    pub json: bool,
    #[arg(long)]
    pub verbose: bool,
    #[arg(long)]
    pub accept_eula: Option<String>,
}

#[derive(Serialize, Deserialize, Copy, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    Ok,
    Empty,
    Ambiguous,
    Partial,
    Unsupported,
    NotReady,
    Failed,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct Problem {
    pub server: String,
    pub status: State,
    pub message: String,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct Report {
    pub command: Command,
    pub root: PathBuf,
    pub status: State,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub data: Value,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub candidates: Vec<Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub problems: Vec<Problem>,
}
impl Report {
    pub fn new(command: Command, root: PathBuf) -> Self {
        Self {
            command,
            root,
            status: State::Ok,
            data: Value::Null,
            candidates: vec![],
            notes: vec![],
            problems: vec![],
        }
    }
    pub fn problem(&mut self, id: &str, error: anyhow::Error) {
        let status = if error.is::<il_lsp::Unsupported>() {
            State::Unsupported
        } else if error.is::<il_lsp::NotReady>() {
            State::NotReady
        } else {
            State::Failed
        };
        let message = format!("{error:#}");
        if !self
            .problems
            .iter()
            .any(|p| p.server == id && p.message == message)
        {
            self.problems.push(Problem {
                server: id.into(),
                status,
                message,
            });
        }
    }
    pub fn finish(mut self) -> Self {
        if let Some(p) = self.problems.first() {
            self.status = if self.data.is_null() && self.candidates.is_empty() {
                p.status
            } else {
                State::Partial
            };
        }
        self
    }
}
impl Query {
    pub fn input(&self) -> Result<&str> {
        self.target.as_deref().ok_or_else(|| anyhow!(msg::HELP))
    }
    pub fn matches(&self, id: &str) -> bool {
        self.server.as_deref().is_none_or(|s| s == id)
    }
}

fn execute(args: &[String], json_mode: bool) -> Result<u8> {
    if args.iter().any(|s| s == "--version") {
        if json_mode {
            println!("{}", json!({"version":VERSION}))
        } else {
            println!("{VERSION}")
        };
        return Ok(0);
    }
    if args.len() == 1
        || args.iter().any(|s| matches!(s.as_str(), "--help" | "-h"))
        || args[1] == "help"
    {
        if json_mode {
            println!("{}", json!({"help":msg::HELP}))
        } else {
            println!("{}", msg::HELP)
        };
        return Ok(0);
    }
    if args[1] == DAEMON {
        return tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()?
            .block_on(daemon::serve());
    }
    let req = Query::try_parse_from(args).map_err(|e| anyhow!("{} · {}", msg::UNKNOWN, e))?;
    ensure!(req.depth > 0, "{}", msg::BAD_DEPTH);
    use Command::*;
    match req.command {
        Symbol | Refs | Impl | Def | Source | Callers | Callees => {
            req.input()?;
        }
        Check if !req.changed => bail!(msg::NEED_CHANGED),
        _ => {}
    }
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            match req.command {
                Servers | Doctor | Install | Update | Uninstall | Registry | Setup => {
                    management::run(&req).await
                }
                _ => {
                    let cwd = dunce::canonicalize(env::current_dir()?)?;
                    let workspace = Workspace::discover(&cwd)?;
                    let reports = daemon::query(&workspace, &cwd, &req).await?;
                    render::present(&req, reports, &cwd)
                }
            }
        })
}

pub fn run() -> ExitCode {
    let args = env::args().collect::<Vec<_>>();
    let json_mode = args.iter().any(|s| s == JSON);
    match execute(&args, json_mode) {
        Ok(code) => ExitCode::from(code),
        Err(err) => {
            if json_mode {
                println!(
                    "{}",
                    json!({"status":State::Failed,"code":FAILURE,"message":format!("{err:#}")})
                )
            } else {
                eprintln!("{APP} · {err:#}")
            }
            ExitCode::from(FAILURE)
        }
    }
}
