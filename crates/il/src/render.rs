use crate::{
    cli::{ATTENTION, Command, FAILURE, Query, Report, State},
    messages as msg,
    workspace::{ALIAS, cache, hash, portable, write_atomic},
};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashSet},
    path::Path,
};
use url::Url;

const GAP: &str = "  ";
const DIVIDER: &str = " · ";
const INCOMING: &str = "←";
const OUTGOING: &str = "→";
const ERROR: &str = "error";
const WARNING: &str = "warning";
const DRAINING: &str = "draining";

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Origin {
    Project,
    Dependency,
    Decompiled,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum ServiceState {
    Starting,
    Waiting,
    Importing,
    Ready,
    Failed,
    Stopping,
    Stopped,
}

#[derive(Serialize)]
struct Output<'a> {
    command: Command,
    code: u8,
    results: &'a [Report],
    #[serde(skip_serializing_if = "Option::is_none")]
    summary: Option<Summary<'a>>,
}

#[derive(Serialize)]
struct Summary<'a> {
    #[serde(flatten)]
    totals: Totals,
    languages: Vec<Group<'a>>,
}

#[derive(Serialize)]
struct Group<'a> {
    language: &'a str,
    server: &'a str,
    #[serde(flatten)]
    totals: Totals,
}

#[derive(Serialize)]
struct Totals {
    checked: usize,
    unchecked: usize,
    errors: Option<usize>,
    warnings: Option<usize>,
}

struct File<'a> {
    path: String,
    data: &'a Value,
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn items(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn join(parts: &[&str], separator: &str) -> String {
    parts
        .iter()
        .copied()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(separator)
}

fn relative(path: &Path, cwd: &Path) -> String {
    if path == cwd {
        return ".".into();
    }
    pathdiff::diff_paths(path, cwd).map_or_else(|| portable(path), |p| portable(&p))
}

struct View<'a> {
    root: &'a Path,
    cwd: &'a Path,
}

impl View<'_> {
    fn at(&self, location: &Value) -> Result<String> {
        let path = location["path"].as_str().context(msg::BAD_POSITION)?;
        let name = if path.contains("://") {
            let id = hash(path);
            let target = cache()?.join(format!("uri-{id}"));
            if !target.exists() {
                write_atomic(&target, path.as_bytes())?;
            }
            let url = Url::parse(path)?;
            let file = url.path().rsplit('/').next().context(msg::BAD_POSITION)?;
            format!("{ALIAS}{id}/{file}")
        } else if Path::new(path).is_absolute() {
            portable(Path::new(path))
        } else {
            relative(&self.root.join(path), self.cwd)
        };
        Ok(format!(
            "{name}:{}:{}",
            location["line"], location["column"]
        ))
    }

    fn symbol(&self, item: &Value) -> Result<String> {
        Ok(join(
            &[
                text(&item["kind"]),
                text(&item["signature"]),
                &self.at(&item["location"])?,
            ],
            GAP,
        ))
    }

    fn branches(
        &self,
        lines: &mut Vec<String>,
        edges: &[Value],
        arrow: &str,
        depth: usize,
    ) -> Result<()> {
        for edge in edges {
            let label = if edge["cycle"] == true {
                format!(" {}", msg::CYCLE)
            } else if edge["boundary"] == true {
                format!("{DIVIDER}{}", msg::BOUNDARY)
            } else {
                String::new()
            };
            let signature = text(&edge["node"]["signature"]);
            let site = self.at(&edge["site"])?;
            lines.push(format!(
                "{}{arrow} {signature}{GAP}{site}{label}",
                GAP.repeat(depth)
            ));
            self.branches(lines, items(&edge["children"]), arrow, depth + 1)?;
        }
        Ok(())
    }

    fn render(&self, result: &Report, verbose: bool, lines: &mut Vec<String>) -> Result<()> {
        use Command::*;
        let data = &result.data;
        if !result.candidates.is_empty() {
            lines.push(msg::AMBIGUOUS.into());
            for candidate in &result.candidates {
                lines.push(self.symbol(candidate)?);
            }
            return Ok(());
        }
        if data.is_null() {
            if result.status == State::Empty {
                lines.push(msg::MISSING.into());
            }
            return Ok(());
        }
        let declaration = &data["declaration"];
        let signature = text(&declaration["signature"]);
        match result.command {
            Languages => {
                for project in items(&data["projects"]) {
                    let dir = relative(Path::new(text(&project["root"])), self.cwd);
                    let counts = project["languages"]
                        .as_object()
                        .into_iter()
                        .flatten()
                        .map(|(lang, count)| format!("{lang} {count}"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    lines.push(join(&[&dir, text(&project["server"]), &counts], GAP));
                }
            }
            Symbol | Def | Impl => {
                let (entries, missing) = match result.command {
                    Symbol => (items(&data["symbols"]), msg::MISSING),
                    Def => (items(&data["definitions"]), msg::MISSING),
                    _ => (items(&data["implementations"]), msg::NO_IMPL),
                };
                if entries.is_empty() && result.problems.is_empty() {
                    lines.push(missing.into());
                }
                if result.status == State::Ambiguous {
                    lines.push(msg::AMBIGUOUS.into());
                }
                for item in entries {
                    lines.push(self.symbol(item)?);
                }
            }
            Refs => {
                let references = items(&data["references"]);
                let title = if signature.is_empty() {
                    self.at(&declaration["location"])?
                } else {
                    signature.into()
                };
                let count = if references.is_empty()
                    && (!result.problems.is_empty() || !result.notes.is_empty())
                {
                    msg::REF_NOT_FOUND.into()
                } else {
                    msg::count(
                        references.len(),
                        data["fileCount"].as_u64().unwrap_or_default(),
                    )
                };
                lines.push(format!("{title}{DIVIDER}{count}"));
                for item in references {
                    let code = item["text"].as_str().unwrap_or(msg::UNAVAILABLE);
                    lines.push(format!("{}{GAP}{code}", self.at(&item["location"])?));
                }
            }
            Source => {
                let origin = match Option::<Origin>::deserialize(&data["origin"])? {
                    Some(Origin::Project) => msg::SOURCE_PROJECT,
                    Some(Origin::Dependency) => msg::SOURCE_DEP,
                    Some(Origin::Decompiled) => msg::SOURCE_DECOMPILED,
                    None => "",
                };
                lines.push(join(
                    &[origin, signature, &self.at(&declaration["location"])?],
                    GAP,
                ));
                if let Some(source) = data["text"].as_str() {
                    lines.push(source.into());
                }
            }
            Callers | Callees => {
                lines.push(join(&[signature, &self.at(&declaration["location"])?], GAP));
                let edges = items(&data["edges"]);
                if edges.is_empty() {
                    lines.push(msg::NO_CALLS.into());
                }
                let arrow = if result.command == Callers {
                    INCOMING
                } else {
                    OUTGOING
                };
                self.branches(lines, edges, arrow, 1)?;
            }
            Start | Status => {
                let services = items(&data["services"]);
                if result.command == Status {
                    let daemon = &data["daemon"];
                    let mut header = portable(self.root);
                    if let Some(pid) = daemon["pid"].as_u64() {
                        header.push_str(&format!(
                            "{GAP}Daemon PID {pid}{GAP}config {}",
                            text(&daemon["configId"])
                        ));
                    }
                    if data["state"] == DRAINING {
                        header.push_str(&format!("{DIVIDER}{}", msg::DRAINING));
                    }
                    if data["compatible"] == false {
                        header.push_str(&format!("{DIVIDER}{}", msg::INCOMPATIBLE));
                    }
                    lines.push(header);
                    if verbose && !daemon.is_null() {
                        lines.push(format!(
                            "CLI {} @{}{GAP}Daemon {} @{}{GAP}Protocol {}",
                            text(&data["cliVersion"]),
                            text(&data["cliBuildId"]),
                            text(&daemon["daemonVersion"]),
                            text(&daemon["buildId"]),
                            daemon["protocolVersion"]
                        ));
                        lines.push(format!(
                            "uptimeMs {}{GAP}activeRequests {}{GAP}lastUse {}{GAP}rssBytes {}",
                            data["uptimeMs"],
                            data["activeRequests"],
                            data["lastUse"],
                            daemon["rssBytes"]
                        ));
                    }
                }
                if services.is_empty() {
                    lines.push(
                        if result.command == Start {
                            msg::NO_SERVICE
                        } else {
                            msg::STOPPED
                        }
                        .into(),
                    );
                }
                for service in services {
                    let state = match ServiceState::deserialize(&service["state"])? {
                        ServiceState::Starting => msg::STARTING.into(),
                        ServiceState::Importing => msg::IMPORTING.into(),
                        ServiceState::Waiting => msg::WAIT_INDEX.into(),
                        ServiceState::Ready => format!("{} {}ms", msg::READY, service["readyMs"]),
                        ServiceState::Failed => {
                            service["reason"].as_str().unwrap_or(msg::FAILED).into()
                        }
                        ServiceState::Stopping => msg::STOPPING.into(),
                        ServiceState::Stopped => msg::STOPPED.into(),
                    };
                    let dir = service["root"]
                        .as_str()
                        .map(Path::new)
                        .filter(|root| *root != self.root)
                        .map(|root| relative(root, self.root))
                        .unwrap_or_default();
                    let pid = service["pid"]
                        .as_u64()
                        .map(|pid| format!("PID {pid}"))
                        .unwrap_or_default();
                    let capabilities = items(&service["capabilities"])
                        .iter()
                        .map(text)
                        .collect::<Vec<_>>()
                        .join(",");
                    lines.push(join(
                        &[&dir, text(&service["id"]), &pid, &state, &capabilities],
                        GAP,
                    ));
                    if verbose {
                        lines.push(format!(
                            "{GAP}version {}{GAP}activeRequests {}{GAP}lastUse {}{GAP}rssBytes {}{GAP}index {}",
                            text(&service["version"]),
                            service["activeRequests"],
                            service["lastUse"],
                            service["rssBytes"],
                            text(&service["index"])
                        ));
                    }
                }
            }
            Stop => {
                let state = if items(&data["stopped"]).is_empty() {
                    msg::STOPPED
                } else {
                    msg::STOPPED_NOW
                };
                lines.push(format!("{state} {}", portable(self.root)));
            }
            Check => {}
            Servers | Doctor | Install | Update | Uninstall | Registry | Setup => {
                bail!(msg::UNKNOWN)
            }
        }
        Ok(())
    }
}

impl Totals {
    fn count<'a>(files: impl IntoIterator<Item = &'a File<'a>>) -> Self {
        let mut checked = HashSet::new();
        let mut unchecked = HashSet::new();
        let mut issues = HashSet::new();
        for file in files {
            let path = file.path.as_str();
            if let Some(entries) = file.data["issues"].as_array() {
                checked.insert(path);
                issues.extend(entries.iter().map(|issue| (path, issue)));
            } else {
                unchecked.insert(path);
            }
        }
        let count = |level: &str| {
            (!checked.is_empty()).then(|| {
                issues
                    .iter()
                    .filter(|(_, issue)| issue["severity"] == level)
                    .count()
            })
        };
        Self {
            checked: checked.len(),
            unchecked: unchecked.len(),
            errors: count(ERROR),
            warnings: count(WARNING),
        }
    }

    fn label(&self) -> Option<String> {
        Some(msg::summary(self.checked, self.errors?, self.warnings?))
    }
}

impl<'a> Summary<'a> {
    fn collect(files: &'a [File<'a>]) -> Self {
        let mut groups = BTreeMap::<_, Vec<_>>::new();
        for file in files {
            let key = (text(&file.data["language"]), text(&file.data["server"]));
            groups.entry(key).or_default().push(file);
        }
        let languages = groups
            .into_iter()
            .map(|((language, server), group)| Group {
                language,
                server,
                totals: Totals::count(group),
            })
            .collect();
        Self {
            totals: Totals::count(files),
            languages,
        }
    }

    fn render(&self, files: &[File], code: u8, lines: &mut Vec<String>) {
        let mut seen = HashSet::new();
        for file in files {
            for issue in items(&file.data["issues"]) {
                if !seen.insert((&file.path, issue)) {
                    continue;
                }
                let location = &issue["location"];
                let message = text(&issue["message"]).replace('\n', " ");
                lines.push(format!(
                    "{}:{}:{}{GAP}{}{GAP}{message}",
                    file.path,
                    location["line"],
                    location["column"],
                    text(&issue["severity"])
                ));
            }
        }
        for group in &self.languages {
            if let Some(counts) = group.totals.label() {
                let mut language = group.language.chars();
                let first = language
                    .next()
                    .map(char::to_uppercase)
                    .into_iter()
                    .flatten()
                    .collect::<String>();
                lines.push(format!(
                    "{first}{}{DIVIDER}{}{GAP}{counts}",
                    language.as_str(),
                    group.server
                ));
            }
        }
        for file in files {
            if let Some(reason) = file.data["reason"].as_str() {
                lines.push(format!(
                    "{} {} {} {reason}",
                    msg::SKIPPED,
                    file.path,
                    text(&file.data["server"])
                ));
            }
        }
        if let Some(counts) = self.totals.label() {
            lines.push(msg::total(&counts));
        }
        if self.totals.unchecked > 0 {
            lines.push(msg::unfinished(self.totals.unchecked));
        }
        if files.is_empty() && code == 0 {
            lines.push(msg::NO_FILES.into());
        }
    }
}

pub fn present(req: &Query, reports: Vec<Report>, cwd: &Path) -> Result<u8> {
    let files = reports
        .iter()
        .filter(|report| report.command == Command::Check)
        .flat_map(|report| {
            items(&report.data["files"]).iter().map(move |data| File {
                path: relative(&report.root.join(text(&data["path"])), cwd),
                data,
            })
        })
        .collect::<Vec<_>>();
    let summary = (req.command == Command::Check).then(|| Summary::collect(&files));
    let diagnostics = match &summary {
        Some(report) if report.totals.unchecked > 0 => FAILURE,
        Some(report) if report.totals.errors.is_some_and(|errors| errors > 0) => ATTENTION,
        _ => 0,
    };
    let code = reports
        .iter()
        .map(|report| match report.status {
            State::Ok => 0,
            State::Ambiguous => ATTENTION,
            State::Empty
                if report.data.is_null()
                    || matches!(report.command, Command::Def | Command::Symbol) =>
            {
                ATTENTION
            }
            State::Empty => 0,
            State::Unsupported | State::Partial | State::NotReady | State::Failed => FAILURE,
        })
        .fold(diagnostics, u8::max);

    if req.json {
        let output = Output {
            command: req.command,
            code,
            results: &reports,
            summary,
        };
        println!("{}", serde_json::to_string(&output)?);
        return Ok(code);
    }
    let mut lines = Vec::new();
    for report in &reports {
        View {
            root: &report.root,
            cwd,
        }
        .render(report, req.verbose, &mut lines)?;
    }
    if let Some(summary) = summary {
        summary.render(&files, code, &mut lines);
    } else if reports.is_empty() {
        lines.push(msg::STOPPED.into());
    }
    if !lines.is_empty() {
        println!("{}", lines.join("\n"));
    }
    for report in &reports {
        for note in &report.notes {
            eprintln!("{}{DIVIDER}{note}", msg::NOTE);
        }
        for problem in &report.problems {
            if !files.iter().any(|file| {
                file.data["reason"] == problem.message && file.data["server"] == problem.server
            }) {
                eprintln!("{}", join(&[&problem.server, &problem.message], DIVIDER));
            }
        }
    }
    Ok(code)
}
