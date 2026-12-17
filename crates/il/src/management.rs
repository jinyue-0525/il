use crate::{
    cli::{BUILD, Command, FAILURE, Query, VERSION},
    code::Config,
    daemon, messages as msg,
    workspace::{Workspace, home, write_atomic},
};
use anyhow::{Context, Result, bail, ensure};
use il_installer::{self as install, IDEA, data_directory};
use serde_json::{Value, json};
#[cfg(windows)]
use std::process::Stdio;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command as Process,
};

const SKILL: &str = include_str!("../../../skills/il/SKILL.md");
const FILE: &str = "SKILL.md";
const SOURCE: &str = "source";
const RELEASE: &str = "release";
const BREW: &str = "brew";
const NPM: &str = "npm";
const FORMULA: &str = "jinyue-0525/tap/il";
const PACKAGE: &str = "@jinyue-0525/il";
const ORIGIN: &str = "installation.json";
const CLI: &str = "cli";
const OCCUPIED: &str = msg::OCCUPIED;

fn skills() -> Result<[PathBuf; 2]> {
    let user = home()?;
    Ok([
        env::var_os("CODEX_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| user.join(".codex")),
        user.join(".claude"),
    ]
    .map(|p| p.join("skills/il")))
}
fn method(exe: &Path) -> Result<String> {
    let origin = data_directory().join(ORIGIN);
    if origin.is_file() {
        let saved: Value = serde_json::from_slice(&fs::read(origin)?)?;
        if saved["path"] == json!(exe) {
            return Ok(saved["method"]
                .as_str()
                .context(msg::UNKNOWN_SOURCE)?
                .into());
        }
    }
    if exe.starts_with(data_directory().join(CLI)) {
        return Ok(RELEASE.into());
    }
    Ok(SOURCE.into())
}
fn run_command(program: &str, args: &[&str], cwd: &Path) -> Result<()> {
    let result = Process::new(program).args(args).current_dir(cwd).output()?;
    use std::io::Write;
    std::io::stderr().write_all(&result.stdout)?;
    std::io::stderr().write_all(&result.stderr)?;
    ensure!(result.status.success(), "{program} {}", result.status);
    Ok(())
}
#[cfg(windows)]
fn update_path(exe: &Path, installing: bool) -> Result<()> {
    let script = r#"$ErrorActionPreference='Stop'; $entries=@([Environment]::GetEnvironmentVariable('Path','User') -split ';' | Where-Object { $_ -and $_ -ne $env:IL_BIN }); if ($env:IL_ADD -eq 'true') { $entries=@($env:IL_BIN)+$entries }; [Environment]::SetEnvironmentVariable('Path',($entries -join ';'),'User')"#;
    let status = Process::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("IL_BIN", exe.parent().context(msg::NO_HOME)?)
        .env("IL_ADD", installing.to_string())
        .status()?;
    ensure!(status.success(), "{status}");
    Ok(())
}
#[cfg(unix)]
fn update_path(exe: &Path, installing: bool) -> Result<()> {
    use std::os::unix::fs::symlink;
    let user = home()?;
    let bin = user.join(".local/bin");
    let path = bin.join("il");
    fs::create_dir_all(&bin)?;
    if path.is_symlink() {
        let previous = fs::read_link(&path)?;
        let marker = data_directory().join("installed-version");
        let old_source = marker.is_file()
            && fs::read_to_string(marker)?
                .rsplit_once('@')
                .is_some_and(|(root, _)| previous.starts_with(root));
        let receipt = data_directory().join(ORIGIN);
        let old_native = receipt.is_file()
            && serde_json::from_slice::<Value>(&fs::read(receipt)?)?["path"] == json!(previous);
        ensure!(
            previous == exe || old_source || old_native,
            "{OCCUPIED} {}",
            path.display()
        );
        if previous == exe && installing {
            return Ok(());
        }
        fs::remove_file(&path)?;
    }
    if installing {
        symlink(exe, path)?;
        if !env::split_paths(&env::var_os("PATH").unwrap_or_default()).any(|p| p == bin) {
            use std::io::Write;
            let shell = env::var("SHELL").unwrap_or_default();
            let profile = user.join(if shell.ends_with("zsh") {
                ".zshrc"
            } else if shell.ends_with("bash") {
                ".bash_profile"
            } else {
                ".profile"
            });
            let export = r#"export PATH="$HOME/.local/bin:$PATH""#;
            if !profile.exists() || !fs::read_to_string(&profile)?.lines().any(|s| s == export) {
                writeln!(
                    fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(profile)?,
                    "\n{export}"
                )?;
            }
        }
    }
    Ok(())
}
fn remove_skill_link(path: &Path) -> Result<()> {
    #[cfg(windows)]
    fs::remove_dir(path)?;
    #[cfg(unix)]
    fs::remove_file(path)?;
    Ok(())
}
fn setup(exe: &Path, method: &str) -> Result<()> {
    let store = data_directory();
    fs::create_dir_all(&store)?;
    let dest = store.join("skill");
    fs::create_dir_all(&dest)?;
    write_atomic(&dest.join(FILE), SKILL.as_bytes())?;
    for path in skills()? {
        fs::create_dir_all(path.parent().context(msg::NO_HOME)?)?;
        if let Ok(old) = fs::read_link(&path) {
            if dunce::simplified(&old) == dest {
                continue;
            }
            let marker = store.join("installed-version");
            ensure!(
                marker.exists()
                    && fs::read_to_string(marker)?
                        .rsplit_once('@')
                        .is_some_and(|(root, _)| old.starts_with(root)),
                "{OCCUPIED} {}",
                path.display()
            );
            remove_skill_link(&path)?;
        }
        #[cfg(windows)]
        if path.is_dir() && fs::read_dir(&path)?.next().is_none() {
            fs::remove_dir(&path)?;
        }
        ensure!(!path.exists(), "{OCCUPIED} {}", path.display());
        #[cfg(unix)]
        std::os::unix::fs::symlink(&dest, path)?;
        #[cfg(windows)]
        junction::create(&dest, path)?;
    }
    if method == RELEASE {
        ensure!(
            exe.parent() == Some(dunce::canonicalize(store.join(CLI))?.as_path())
                && store.join(CLI).join(".il-release").is_file(),
            "{}",
            msg::UNKNOWN_SOURCE
        );
    }
    if matches!(method, SOURCE | RELEASE) {
        update_path(exe, true)?
    }
    write_atomic(
        &store.join(ORIGIN),
        &serde_json::to_vec(&json!({"method":method,"path":exe,"buildId":BUILD}))?,
    )?;
    Ok(())
}

fn npm_prefix(exe: &Path) -> Result<&str> {
    let base = exe
        .ancestors()
        .find(|p| p.ends_with("node_modules"))
        .and_then(Path::parent)
        .context(msg::UNKNOWN_SOURCE)?;
    let prefix = if cfg!(windows) {
        base
    } else {
        base.parent().context(msg::UNKNOWN_SOURCE)?
    };
    prefix.to_str().context(msg::NO_HOME)
}
fn update(exe: &Path, method: &str) -> Result<()> {
    let dir = data_directory();
    match method {
        SOURCE => {
            let root = exe
                .ancestors()
                .find(|p| p.join("Cargo.toml").exists())
                .context(msg::UNKNOWN_SOURCE)?;
            run_command("git", &["pull", "--ff-only"], root)?;
            run_command(
                "cargo",
                &["build", "--locked", "--release", "-p", "il"],
                root,
            )?;
            run_command(exe.to_str().context(msg::NO_HOME)?, &["setup"], root)
        }
        BREW => run_command("brew", &["upgrade", FORMULA], &dir),
        NPM => {
            let package = env::var_os("IL_RELEASE_DIR")
                .map(|dir| PathBuf::from(dir).join("il.tgz").display().to_string())
                .unwrap_or_else(|| format!("{PACKAGE}@>=0.2.0"));
            run_command(
                if cfg!(windows) { "npm.cmd" } else { "npm" },
                &["install", "-g", "--prefix", npm_prefix(exe)?, &package],
                &dir,
            )
        }
        RELEASE => {
            #[cfg(unix)]
            {
                run_command(
                    "/bin/bash",
                    &["-c", include_str!("../../../install.sh")],
                    &dir,
                )
            }
            #[cfg(windows)]
            {
                run_command(
                    "powershell.exe",
                    &[
                        "-NoProfile",
                        "-NonInteractive",
                        "-Command",
                        include_str!("../../../install.ps1"),
                    ],
                    &dir,
                )
            }
        }
        _ => bail!(msg::UNKNOWN_SOURCE),
    }
}
#[cfg(windows)]
fn retire_executable(exe: &Path, dir: &Path, shim: Option<&Path>) -> Result<()> {
    const DELETE_AFTER_EXIT: &str = r#"
        Wait-Process -Id $env:IL_PID -ErrorAction SilentlyContinue
        Remove-Item -LiteralPath $env:IL_EXE -Force
        if ($env:IL_SHIM -and -not (Test-Path -LiteralPath $env:IL_PROGRAM)) {
            Remove-Item -LiteralPath $env:IL_SHIM -Force
        }
    "#;
    let previous = dir.join(format!("il.previous-{}.exe", std::process::id()));
    fs::rename(exe, &previous)?;
    Process::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            DELETE_AFTER_EXIT,
        ])
        .env("IL_PID", std::process::id().to_string())
        .env("IL_EXE", previous)
        .env("IL_PROGRAM", exe)
        .env("IL_SHIM", shim.unwrap_or_else(|| Path::new("")))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(())
}
async fn uninstall(exe: &Path, method: &str) -> Result<()> {
    let dir = data_directory();
    let origin = dir.join(ORIGIN);
    ensure!(
        origin.is_file()
            && serde_json::from_slice::<Value>(&fs::read(origin)?)?["path"] == json!(exe),
        "{}",
        msg::UNKNOWN_SOURCE
    );
    daemon::all(true, None).await?;
    for path in skills()? {
        if fs::read_link(&path).is_ok_and(|s| dunce::simplified(&s) == dir.join("skill")) {
            remove_skill_link(&path)?;
        }
    }
    if matches!(method, RELEASE | SOURCE) {
        update_path(exe, false)?
    }
    for id in [install::JAVA, install::KOTLIN] {
        install::remove_package(id).await?
    }
    for path in [
        dir.join("skill"),
        install::packages(),
        install::managed_jdk(),
    ] {
        if path.is_dir() {
            fs::remove_dir_all(path)?
        }
    }
    for path in [dir.join(ORIGIN), install::lombok()] {
        if path.is_file() {
            fs::remove_file(path)?
        }
    }
    match method {
        BREW => run_command("brew", &["uninstall", FORMULA], &dir)?,
        NPM => {
            #[cfg(windows)]
            let (shim, launcher) = {
                let dir = Path::new(npm_prefix(exe)?);
                let shim = dir.join("il.cmd");
                let launcher = fs::read(&shim)?;
                retire_executable(exe, dir, Some(&shim))?;
                (shim, launcher)
            };
            run_command(
                if cfg!(windows) { "npm.cmd" } else { "npm" },
                &["uninstall", "-g", "--prefix", npm_prefix(exe)?, PACKAGE],
                &dir,
            )?;
            // cmd.exe reopens its own batch file to finish the call. Retire the shim after the native client exits.
            #[cfg(windows)]
            if !exe.exists() {
                write_atomic(&shim, &launcher)?
            }
        }
        RELEASE => {
            let marker = dir.join(CLI).join(".il-main");
            if marker.is_file() {
                fs::remove_file(marker)?
            }
            #[cfg(unix)]
            fs::remove_file(exe)?;
            #[cfg(windows)]
            retire_executable(exe, &dir.join(CLI), None)?;
        }
        _ => {}
    }
    Ok(())
}
pub async fn run(req: &Query) -> Result<u8> {
    let exe = dunce::canonicalize(env::current_exe()?)?;
    let channel = method(&exe)?;
    let method = if req.command == Command::Setup {
        req.server.as_deref().unwrap_or(SOURCE)
    } else {
        &channel
    };
    let mut output = json!({"command":req.command,"method":method,"version":VERSION,"code":0});
    let mut lines = vec![];
    let mut code = 0;
    match req.command {
        Command::Setup => {
            setup(&exe, method)?;
            lines.push(format!("{} il {VERSION}", msg::INSTALLED))
        }
        Command::Registry => {
            ensure!(
                req.target.as_deref() == Some("update"),
                "{}",
                msg::HELP_REGISTRY
            );
            let packages = install::update_registry().await?;
            lines.push(format!("{} {}", msg::UPDATED, packages.join(" ")));
            output["packages"] = json!(packages);
        }
        Command::Uninstall if req.target.is_none() => {
            uninstall(&exe, method).await?;
            lines.push(format!("{} il {VERSION}", msg::REMOVED))
        }
        Command::Update if req.target.is_none() => {
            update(&exe, method)?;
            lines.push(format!("{} il", msg::UPDATED))
        }
        Command::Install | Command::Uninstall | Command::Update => {
            let id = req.input()?;
            if id == IDEA && req.command == Command::Install {
                let info = install::install_idea(req.accept_eula.as_deref()).await?;
                output["details"] = json!(info);
                lines.push(info);
            } else {
                let config = Config::read()?;
                let server = config
                    .server(id)
                    .with_context(|| format!("{} {id}", msg::DISABLED))?;
                let package = server.package.as_deref().context(msg::NOT_MANAGED)?;
                let version = server.version.as_deref();
                let (action, label) = match req.command {
                    Command::Uninstall => {
                        ensure!(
                            !daemon::all(false, None)
                                .await?
                                .iter()
                                .flat_map(|r| r.data["services"].as_array().into_iter().flatten())
                                .any(|s| s["id"] == id),
                            "{} {id}",
                            msg::RUNNING
                        );
                        install::remove_package(package).await?;
                        (msg::REMOVED, id.into())
                    }
                    Command::Update => (
                        msg::UPDATED,
                        format!(
                            "{id}@{}",
                            install::update_package(package, version).await?.version
                        ),
                    ),
                    _ => (
                        msg::INSTALLED,
                        format!(
                            "{id}@{}",
                            install::ensure_package(package, version, true)
                                .await?
                                .version
                        ),
                    ),
                };
                lines.push(format!("{action} {label}"));
                output["packages"] = json!([label]);
            }
        }
        Command::Doctor | Command::Servers => {
            let config = Config::read()?;
            let mut checks = vec![];
            let mut servers = vec![];
            let live = daemon::all(false, None).await?;
            let cwd = dunce::canonicalize(env::current_dir()?)?;
            let mut ids = vec![];
            if req.command == Command::Doctor {
                lines.push(format!("{} il {VERSION} · {method}", msg::DOCTOR));
                let git = Process::new("git").arg("--version").output();
                checks.push(json!({"name":env::consts::OS,"detail":env::consts::ARCH,"ok":true}));
                checks.push(json!({"name":"Git","detail":git.as_ref().map(|r|String::from_utf8_lossy(&r.stdout).trim().to_owned()).unwrap_or_default(),"ok":git.is_ok_and(|r|r.status.success())}));
                for path in skills()? {
                    checks
                        .push(json!({"name":"Skill","detail":path,"ok":path.join(FILE).is_file()}))
                }
                if cwd != home()? && cwd.parent().is_some() {
                    let mut query = req.clone();
                    query.command = Command::Languages;
                    for report in daemon::query(&Workspace::discover(&cwd)?, &cwd, &query).await? {
                        for p in report.data["projects"].as_array().into_iter().flatten() {
                            ids.push(p["server"].clone())
                        }
                    }
                }
            }
            for s in config
                .servers
                .iter()
                .filter(|s| req.command == Command::Servers || ids.iter().any(|id| id == &s.id))
            {
                let installed = if let Some(package) = &s.package {
                    install::get_package(package, s.version.as_deref())?
                } else {
                    None
                };
                let local = s.package.is_none();
                let path = installed
                    .as_ref()
                    .map(|p| p.path.clone())
                    .unwrap_or_else(|| PathBuf::from(&s.command[0]));
                let version = installed
                    .as_ref()
                    .map(|p| p.version.as_str())
                    .unwrap_or(msg::LOCAL);
                if req.command == Command::Doctor {
                    let ok = if local {
                        path.is_file()
                            || env::split_paths(&env::var_os("PATH").unwrap_or_default())
                                .any(|p| p.join(&path).is_file())
                    } else {
                        installed.is_some() || s.automatic()
                    };
                    let detail = if installed.is_some() || local {
                        format!("{} {}", version, path.display())
                    } else if s.automatic() {
                        msg::AUTOMATIC.into()
                    } else {
                        msg::MANUAL.into()
                    };
                    checks.push(json!({"name":s.id,"detail":detail,"ok":ok}));
                } else if installed.is_some() || local {
                    let pids = live
                        .iter()
                        .flat_map(|r| r.data["services"].as_array().into_iter().flatten())
                        .filter(|row| row["id"] == s.id)
                        .filter_map(|row| row["pid"].as_u64())
                        .collect::<Vec<_>>();
                    let status = if pids.is_empty() {
                        msg::STOPPED.into()
                    } else {
                        format!(
                            "PID {}",
                            pids.iter()
                                .map(u64::to_string)
                                .collect::<Vec<_>>()
                                .join(",")
                        )
                    };
                    lines.push(format!("{} {version} {status}", s.id));
                    servers.push(json!({"id":s.id,"path":path,"version":version,"pids":pids}));
                }
            }
            if req.command == Command::Doctor {
                for check in &checks {
                    let mark = if check["ok"] == true {
                        "✓"
                    } else {
                        code = FAILURE;
                        "✗"
                    };
                    lines.push(format!(
                        "{mark} {} {}",
                        check["name"].as_str().unwrap_or_default(),
                        check["detail"].as_str().unwrap_or_default()
                    ));
                }
                output["checks"] = json!(checks);
            } else {
                output["servers"] = json!(servers);
                if lines.is_empty() {
                    lines.push(msg::NO_SERVICE.into())
                }
            }
        }
        _ => bail!(msg::UNKNOWN),
    }
    if req.json {
        output["code"] = json!(code);
        println!("{output}")
    } else {
        println!("{}", lines.join("\n"))
    }
    Ok(code)
}
