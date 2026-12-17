use crate::{
    cli::{self, BUILD, Command, ENGINE, PROTOCOL, Query, Report, VERSION},
    code::Code,
    messages as msg,
    workspace::{LOCK, Workspace, cache, exclusive, now, write_atomic},
};
use anyhow::{Context, Result, bail, ensure};
use futures::future::join_all;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader},
    sync::{mpsc, watch},
    task::JoinSet,
};

#[cfg(windows)]
use tokio::net::windows::named_pipe::{
    ClientOptions, NamedPipeClient as Client, NamedPipeServer, ServerOptions,
};
#[cfg(unix)]
use tokio::net::{UnixListener as Listener, UnixStream as Client};

const LIVE: &str = "live";
const SOCKET: &str = "ipc";
const LEGACY: &str = "sock";
const IDLE_TICK: Duration = Duration::from_secs(1);
/// Clients that read the address before it was withdrawn connect within this time.
const FAREWELL: Duration = Duration::from_millis(100);
const COMMANDS: [Command; 12] = [
    Command::Symbol,
    Command::Refs,
    Command::Impl,
    Command::Def,
    Command::Source,
    Command::Check,
    Command::Callers,
    Command::Callees,
    Command::Start,
    Command::Stop,
    Command::Status,
    Command::Languages,
];

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
struct Entry {
    root: PathBuf,
    config_id: String,
    protocol_version: u32,
    daemon_version: String,
    build_id: String,
    engine: String,
    built: u64,
    started: u64,
    pid: u32,
    socket: PathBuf,
    commands: Vec<Command>,
}
impl Entry {
    fn new(w: &Workspace) -> Result<Self> {
        let pid = std::process::id();
        let started = now();
        let name = format!("il-{}-{pid}-{started}", w.key);
        let socket = if cfg!(windows) {
            PathBuf::from(format!(r"\\.\pipe\{name}"))
        } else {
            w.dir.join(format!("{pid}-{started}.{SOCKET}"))
        };
        Ok(Self {
            root: w.root.clone(),
            config_id: w.config_id.clone(),
            protocol_version: PROTOCOL,
            daemon_version: VERSION.into(),
            build_id: BUILD.into(),
            engine: ENGINE.into(),
            built: env!("IL_TIMESTAMP").parse()?,
            started,
            pid,
            socket,
            commands: COMMANDS.into(),
        })
    }
    fn live(&self) -> Result<PathBuf> {
        Ok(cache()?.join(format!("{}-{}.{}", self.pid, self.started, LIVE)))
    }
    fn retire(&self) -> Result<()> {
        let live = self.live()?;
        // Only remove files derived from this generation. A concurrent handover owns a different address.
        let files = [live.clone(), live.with_extension(SOCKET)];
        for path in files {
            match fs::remove_file(path) {
                Ok(()) => {}
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }
    fn usable(&self, command: Command) -> bool {
        self.protocol_version == PROTOCOL
            && self.engine == ENGINE
            && self.commands.contains(&command)
    }
    fn read(path: &Path) -> Result<Option<Self>> {
        match fs::read(path) {
            Ok(data) => Ok(Some(serde_json::from_slice(&data)?)),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Request {
    root: PathBuf,
    config_id: String,
    protocol_version: u32,
    engine: String,
    cli_version: String,
    build_id: String,
    cwd: PathBuf,
    action: Action,
}
#[derive(Serialize, Deserialize)]
enum Action {
    Execute(Query),
    Drain,
    Inspect,
    Stop,
}
#[derive(Serialize, Deserialize)]
enum Reply {
    Data(Vec<Report>),
    Progress(String),
    Rejected,
    Error(String),
    Drained,
}

pub type Progress = mpsc::UnboundedSender<String>;
#[cfg(unix)]
async fn connect(path: &Path) -> io::Result<Client> {
    Client::connect(path).await
}
#[cfg(windows)]
async fn connect(path: &Path) -> io::Result<Client> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::{Foundation::ERROR_PIPE_BUSY, System::Pipes::WaitNamedPipeW};
    const WAIT_MS: u32 = 5000;
    loop {
        match ClientOptions::new().open(path) {
            Err(err) if err.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {
                let name = path
                    .as_os_str()
                    .encode_wide()
                    .chain([0])
                    .collect::<Vec<_>>();
                tokio::task::spawn_blocking(move || {
                    // WaitNamedPipeW borrows this NUL-terminated buffer only for the call.
                    if unsafe { WaitNamedPipeW(name.as_ptr(), WAIT_MS) } == 0 {
                        Err(io::Error::last_os_error())
                    } else {
                        Ok(())
                    }
                })
                .await??;
            }
            result => return result,
        }
    }
}

fn stale(e: &io::Error) -> bool {
    matches!(e.kind(), ErrorKind::ConnectionRefused | ErrorKind::NotFound)
}
async fn write<T: Serialize>(stream: &mut (impl AsyncWrite + Unpin), value: &T) -> Result<()> {
    let mut body = serde_json::to_vec(value)?;
    body.push(b'\n');
    stream.write_all(&body).await?;
    Ok(())
}

async fn exchange(entry: &Entry, cwd: &Path, action: Action) -> Result<Option<Reply>> {
    let mut stream = match connect(&entry.socket).await {
        Ok(s) => s,
        Err(e) if stale(&e) => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let request = Request {
        root: entry.root.clone(),
        config_id: entry.config_id.clone(),
        protocol_version: PROTOCOL,
        engine: ENGINE.into(),
        cli_version: VERSION.into(),
        build_id: BUILD.into(),
        cwd: cwd.into(),
        action,
    };
    write(&mut stream, &request).await?;
    let mut lines = BufReader::new(stream).lines();
    while let Some(line) = lines.next_line().await? {
        match serde_json::from_str(&line)? {
            Reply::Progress(message) => eprintln!("{message}"),
            Reply::Error(error) => bail!(error),
            reply => return Ok(Some(reply)),
        }
    }
    bail!(msg::TRANSPORT)
}

async fn launch(w: &Workspace) -> Result<Entry> {
    let mut cmd = tokio::process::Command::new(env::current_exe()?);
    cmd.arg(cli::DAEMON)
        .current_dir(&w.root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(unix)]
    cmd.process_group(0);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd.spawn()?;
    let pipe = child.stdout.take().context(msg::NO_DAEMON)?;
    let response = BufReader::new(pipe)
        .lines()
        .next_line()
        .await?
        .context(msg::NO_DAEMON)?;
    let result: std::result::Result<Entry, String> = serde_json::from_str(&response)?;
    let entry = result.map_err(anyhow::Error::msg)?;
    ensure!(
        entry.root == w.root && entry.config_id == w.config_id && entry.build_id == BUILD,
        "{}",
        msg::INCOMPATIBLE
    );
    Ok(entry)
}

async fn handover(w: &Workspace, command: Command) -> Result<Entry> {
    w.ensure_dir()?;
    let path = w.entry();
    let lock = path.with_extension(LOCK);
    let _lease = tokio::task::spawn_blocking(move || exclusive(&lock)).await??;
    let previous = Entry::read(&path)?;
    if let Some(entry) = &previous {
        match connect(&entry.socket).await {
            Ok(_) if entry.usable(command) => return Ok(entry.clone()),
            Ok(_) => {
                let local = semver::Version::parse(VERSION)?;
                let remote = semver::Version::parse(&entry.daemon_version)?;
                ensure!(
                    local > remote
                        || local == remote && env!("IL_TIMESTAMP").parse::<u64>()? > entry.built,
                    "{} · {} {}",
                    msg::INCOMPATIBLE,
                    remote,
                    entry.build_id
                );
            }
            Err(e) if stale(&e) => entry.retire()?,
            Err(e) => return Err(e.into()),
        }
    }
    let entry = launch(w).await?;
    if let Some(old) = previous {
        let response = exchange(&old, &w.root, Action::Drain).await?;
        ensure!(
            matches!(response, None | Some(Reply::Drained)),
            "{}",
            msg::INCOMPATIBLE
        );
    }
    write_atomic(&path, &serde_json::to_vec(&entry)?)?;
    Ok(entry)
}

async fn one(w: &Workspace, cwd: &Path, req: &Query) -> Result<Vec<Report>> {
    let path = w.entry();
    let control = matches!(req.command, Command::Status | Command::Stop);
    if let Some(entry) = Entry::read(&path)? {
        ensure!(
            entry.root == w.root && entry.config_id == w.config_id,
            "{}",
            msg::WRONG_WORKSPACE
        );
        let action = match req.command {
            Command::Status => Action::Inspect,
            Command::Stop if req.server.is_none() => Action::Stop,
            _ => Action::Execute(req.clone()),
        };
        if (control || entry.usable(req.command))
            && let Some(Reply::Data(data)) = exchange(&entry, cwd, action).await?
        {
            return Ok(data);
        }
    }
    if control {
        return Ok(vec![]);
    }
    let entry = handover(w, req.command).await?;
    match exchange(&entry, cwd, Action::Execute(req.clone())).await? {
        Some(Reply::Data(data)) => Ok(data),
        _ => bail!(msg::INCOMPATIBLE),
    }
}

pub async fn all(stop: bool, selection: Option<&Query>) -> Result<Vec<Report>> {
    let dir = cache()?;
    if !dir.exists() {
        return Ok(vec![]);
    }
    let paths = fs::read_dir(dir)?
        .map(|e| e.map(|entry| entry.path()))
        .collect::<io::Result<Vec<_>>>()?;
    let tasks = paths.iter().map(|path| async move {
        let extension = path.extension().and_then(|s| s.to_str());
        if extension == Some(LEGACY) && !stop {
            return legacy(path).await;
        }
        if extension != Some(LIVE) {
            return Ok(vec![]);
        }
        let Some(entry) = Entry::read(path)? else {
            return Ok(vec![]);
        };
        let action = match selection {
            Some(request) if stop && request.server.is_some() => Action::Execute(request.clone()),
            _ if stop => Action::Stop,
            _ => Action::Inspect,
        };
        match exchange(&entry, &entry.root, action).await? {
            Some(Reply::Data(data)) => Ok(data),
            None => {
                entry.retire()?;
                Ok(vec![])
            }
            _ => bail!(msg::INCOMPATIBLE),
        }
    });
    Ok(join_all(tasks)
        .await
        .into_iter()
        .collect::<Result<Vec<_>>>()?
        .into_iter()
        .flatten()
        .collect())
}

async fn legacy(path: &Path) -> Result<Vec<Report>> {
    use tokio::io::AsyncReadExt;
    let socket = if cfg!(windows) {
        PathBuf::from(format!(
            r"\\.\pipe\il-{}",
            path.file_stem().context(msg::NO_DAEMON)?.to_string_lossy()
        ))
    } else {
        path.into()
    };
    let mut stream = match connect(&socket).await {
        Ok(s) => s,
        Err(e) if stale(&e) => return Ok(vec![]),
        Err(e) => return Err(e.into()),
    };
    let body = r#"{"command":"status","input":{}}"#;
    stream
        .write_all(
            format!(
                "POST / HTTP/1.0\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .as_bytes(),
        )
        .await?;
    let mut response = String::new();
    stream.read_to_string(&mut response).await?;
    let (_, data) = response.split_once("\r\n\r\n").context(msg::TRANSPORT)?;
    let value: Value = serde_json::from_str(data)?;
    let mut report = Report::new(
        Command::Status,
        PathBuf::from(value["root"].as_str().context(msg::WRONG_WORKSPACE)?),
    );
    report.data = value["data"].clone();
    report.data["legacy"] = json!(path.file_stem().and_then(|v| v.to_str()));
    report.notes.push(msg::LEGACY.into());
    Ok(vec![report])
}

pub async fn query(w: &Workspace, cwd: &Path, req: &Query) -> Result<Vec<Report>> {
    let mut reports = if req.all && matches!(req.command, Command::Status | Command::Stop) {
        all(req.command == Command::Stop, Some(req)).await?
    } else {
        one(w, cwd, req).await?
    };
    if req.command == Command::Status {
        if let Some(id) = &req.server {
            for report in &mut reports {
                if let Some(items) = report.data["services"].as_array_mut() {
                    items.retain(|s| s["id"] == *id)
                }
            }
        }
        if req.json || req.verbose {
            memory(&mut reports)?;
        }
    }
    Ok(reports)
}

fn memory(reports: &mut [Report]) -> Result<()> {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
    let mut entries = vec![];
    for report in reports {
        let Some(data) = report.data.as_object_mut() else {
            continue;
        };
        for (key, value) in data.iter_mut() {
            match key.as_str() {
                "daemon" => entries.push(value),
                "services" => {
                    if let Some(servers) = value.as_array_mut() {
                        entries.extend(servers)
                    }
                }
                _ => {}
            }
        }
    }
    let pids = entries
        .iter()
        .filter_map(|e| e["pid"].as_u64().map(|p| Pid::from_u32(p as u32)))
        .collect::<Vec<_>>();
    let mut system = System::new()?;
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&pids),
        true,
        ProcessRefreshKind::nothing().with_memory(),
    );
    for info in entries {
        if let Some(pid) = info["pid"].as_u64()
            && let Some(process) = system.process(Pid::from_u32(pid as u32))
        {
            info["rssBytes"] = json!(process.memory());
        }
    }
    Ok(())
}

struct Runtime {
    active: PathBuf,
    entry: Entry,
    code: Code,
    drain: watch::Sender<bool>,
}
impl Runtime {
    /// Removes the address unless a newer daemon has replaced it.
    async fn withdraw(&self) -> Result<()> {
        let (active, socket) = (self.active.clone(), self.entry.socket.clone());
        tokio::task::spawn_blocking(move || {
            let _lease = exclusive(&active.with_extension(LOCK))?;
            if Entry::read(&active)?.is_some_and(|e| e.socket == socket) {
                fs::remove_file(active)?
            }
            Ok(())
        })
        .await?
    }
    /// A refused client starts a new daemon, so the address must be gone before work is refused.
    async fn close(&self) -> Result<Vec<String>> {
        self.withdraw().await?;
        self.drain.send_replace(true);
        self.code.stop(None).await
    }
    async fn handle(&self, request: Request, progress: Progress) -> Result<Reply> {
        let e = &self.entry;
        ensure!(
            e.root == request.root && e.config_id == request.config_id,
            "{}",
            msg::WRONG_WORKSPACE
        );
        match request.action {
            Action::Drain => {
                self.drain.send_replace(true);
                Ok(Reply::Drained)
            }
            Action::Inspect => {
                let mut report = Report::new(Command::Status, e.root.clone());
                report.data = json!({"services":self.code.status().await,"daemon":e,"cliVersion":request.cli_version,"cliBuildId":request.build_id,
        "uptimeMs":now()-e.started,"activeRequests":self.code.busy(),"lastUse":self.code.last_use(),
        "state":if *self.drain.borrow(){"draining"}else{"ready"},"compatible":request.engine==e.engine&&request.protocol_version==e.protocol_version});
                Ok(Reply::Data(vec![report]))
            }
            Action::Stop => {
                let mut report = Report::new(Command::Stop, e.root.clone());
                report.data = json!({"stopped":self.close().await?});
                Ok(Reply::Data(vec![report]))
            }
            Action::Execute(req) => {
                if *self.drain.borrow()
                    || request.protocol_version != e.protocol_version
                    || request.engine != e.engine
                    || !e.commands.contains(&req.command)
                {
                    return Ok(Reply::Rejected);
                }
                Ok(Reply::Data(
                    self.code.execute(&request.cwd, &req, progress).await?,
                ))
            }
        }
    }
    async fn connection(&self, stream: impl AsyncRead + AsyncWrite + Unpin) -> Result<()> {
        let (read, mut send) = tokio::io::split(stream);
        let mut lines = BufReader::new(read).lines();
        let Some(line) = lines.next_line().await? else {
            return Ok(());
        };
        let request = serde_json::from_str(&line)?;
        let (progress, mut messages) = mpsc::unbounded_channel();
        let work = self.handle(request, progress);
        tokio::pin!(work);
        loop {
            tokio::select! {
             result=&mut work=>{
               let reply=result.unwrap_or_else(|err|Reply::Error(format!("{err:#}")));
               return write(&mut send,&reply).await;
             }
             Some(message)=messages.recv()=>write(&mut send,&Reply::Progress(message)).await?,
             _=lines.next_line()=>return Ok(())
            }
        }
    }
}

#[cfg(windows)]
struct Listener {
    pipe: NamedPipeServer,
    path: PathBuf,
}
#[cfg(windows)]
impl Listener {
    fn bind(path: &Path) -> io::Result<Self> {
        Ok(Self {
            pipe: ServerOptions::new()
                .first_pipe_instance(true)
                .create(path)?,
            path: path.into(),
        })
    }
    async fn accept(&mut self) -> io::Result<(NamedPipeServer, ())> {
        self.pipe.connect().await?;
        let next = ServerOptions::new().create(&self.path)?;
        Ok((std::mem::replace(&mut self.pipe, next), ()))
    }
}

pub async fn serve() -> Result<u8> {
    let w = Workspace::at(dunce::canonicalize(env::current_dir()?)?)?;
    let start = || -> Result<_> {
        let entry = Entry::new(&w)?;
        let listener = Listener::bind(&entry.socket)?;
        let code = Code::new(&w)?;
        write_atomic(&entry.live()?, &serde_json::to_vec(&entry)?)?;
        Ok((entry, listener, code))
    };
    let prepared = start();
    println!(
        "{}",
        serde_json::to_string(
            &prepared
                .as_ref()
                .map(|x| &x.0)
                .map_err(|e| format!("{e:#}"))
        )?
    );
    #[cfg_attr(unix, allow(unused_mut))]
    let (entry, mut listener, code) = prepared?;
    let (drain, mut state) = watch::channel(false);
    let rt = Arc::new(Runtime {
        active: w.entry(),
        entry,
        code,
        drain,
    });
    let mut tasks = JoinSet::new();
    let mut timer = tokio::time::interval(IDLE_TICK);
    loop {
        let draining = *state.borrow();
        if draining && tasks.is_empty() {
            break;
        }
        tokio::select! {
            result = listener.accept() => {
                let (stream, _) = result?;
                let runtime = rt.clone();
                tasks.spawn(async move { runtime.connection(stream).await });
            }
            _ = state.changed(), if !draining => {}
            _ = timer.tick(), if !draining => {
                let runtime = rt.clone();
                let idle = tasks.is_empty() && rt.code.idle();
                tasks.spawn(async move {
                    if idle {
                        runtime.close().await?;
                    } else {
                        runtime.code.reap().await;
                    }
                    Ok(())
                });
            }
            _ = tasks.join_next(), if !tasks.is_empty() => {}
        }
    }
    rt.code.stop(None).await?;
    rt.withdraw().await?;
    rt.entry.retire()?;
    while let Ok(accepted) = tokio::time::timeout(FAREWELL, listener.accept()).await {
        rt.connection(accepted?.0).await?;
    }
    Ok(0)
}
