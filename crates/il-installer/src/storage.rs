use crate::messages;
use anyhow::{Context, Result, ensure};
use flate2::read::GzDecoder;
use serde::{Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256, Sha512};
use std::{
    env,
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};
use tempfile::{NamedTempFile, tempdir_in};
use tokio::{process::Command, task::spawn_blocking};

pub const WINDOWS: bool = cfg!(windows);
pub const ARM_MAC: bool = cfg!(all(target_os = "macos", target_arch = "aarch64"));
pub const ARCHIVE_SUFFIX: &str = if WINDOWS { ".zip" } else { ".tar.gz" };
const CURL_OPTIONS: &[&str] = &["-qfsSL", "--proto", "=https", "--proto-redir", "=https"];
const SHA512_HEX: usize = 128;
#[cfg(windows)]
pub const CREATE_NO_WINDOW: u32 = 0x08000000;

pub const fn platform<T: Copy>(arm: T, intel: T, windows: T) -> T {
    if WINDOWS {
        windows
    } else if ARM_MAC {
        arm
    } else {
        intel
    }
}

pub fn data_directory() -> PathBuf {
    let home = env::home_dir().unwrap_or_default();
    if WINDOWS {
        env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("AppData/Local"))
            .join("il")
    } else {
        home.join(".local/share/il")
    }
}

pub fn packages() -> PathBuf {
    data_directory().join("packages")
}

pub fn executable(name: &str) -> String {
    format!("{name}{}", env::consts::EXE_SUFFIX)
}

pub fn local(name: &str) -> Option<PathBuf> {
    env::split_paths(&env::var_os("PATH")?)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(executable(name)))
        .find(|file| file.is_file())
}

fn system(name: &str) -> Command {
    let dir = if WINDOWS {
        PathBuf::from(env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()))
            .join("System32")
    } else {
        PathBuf::from("/usr/bin")
    };
    Command::new(dir.join(executable(name)))
}

pub async fn run(command: &mut Command) -> Result<String> {
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    let program = command
        .as_std()
        .get_program()
        .to_string_lossy()
        .into_owned();
    let output = command
        .kill_on_drop(true)
        .output()
        .await
        .with_context(|| program.clone())?;
    let log = if output.stderr.is_empty() {
        &output.stdout
    } else {
        &output.stderr
    };
    ensure!(
        output.status.success(),
        "{} {program} · {}\n{}",
        messages::INSTALL_FAILED,
        output.status,
        String::from_utf8_lossy(log).trim()
    );
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

pub async fn text(url: &str) -> Result<String> {
    run(system("curl").args(CURL_OPTIONS).arg(url)).await
}

pub async fn download(url: &str, file: &Path, checksum: &str) -> Result<()> {
    run(system("curl")
        .args(CURL_OPTIONS)
        .args([url, "-o"])
        .arg(file))
    .await?;
    let path = file.to_owned();
    let sha512 = checksum.len() == SHA512_HEX;
    let digest = spawn_blocking(move || -> Result<String> {
        let mut input = File::open(path)?;
        if sha512 {
            let mut hash = Sha512::new();
            io::copy(&mut input, &mut hash)?;
            Ok(format!("{:x}", hash.finalize()))
        } else {
            let mut hash = Sha256::new();
            io::copy(&mut input, &mut hash)?;
            Ok(format!("{:x}", hash.finalize()))
        }
    })
    .await??;
    ensure!(digest == checksum, "{} {url}", messages::CHECKSUM);
    Ok(())
}

pub async fn extract(archive: &Path, dir: &Path, strip: usize) -> Result<()> {
    let mut tar = system("tar");
    tar.arg("-xf").arg(archive);
    if strip > 0 {
        tar.arg(format!("--strip-components={strip}"));
    }
    run(tar.arg("-C").arg(dir)).await?;
    fs::remove_file(archive)?;
    Ok(())
}

pub async fn gunzip(archive: PathBuf, out: PathBuf) -> Result<()> {
    spawn_blocking(move || {
        io::copy(
            &mut GzDecoder::new(File::open(&archive)?),
            &mut File::create(out)?,
        )?;
        fs::remove_file(archive)
    })
    .await??;
    Ok(())
}

pub fn make_executable(path: &Path) -> Result<()> {
    ensure!(path.is_file(), "{} {}", messages::MISSING, path.display());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

pub fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T> {
    serde_json::from_slice(&fs::read(path)?).with_context(|| path.display().to_string())
}

pub fn write_json(path: &Path, value: impl Serialize) -> Result<()> {
    let mut temp = NamedTempFile::new_in(path.parent().context(messages::INSTALL_FAILED)?)?;
    serde_json::to_writer(&mut temp, &value)?;
    temp.persist(path)?;
    Ok(())
}

pub async fn lock(name: &str) -> Result<File> {
    let dir = packages().join("locks");
    fs::create_dir_all(&dir)?;
    let file = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join(name))?;
    spawn_blocking(move || {
        file.lock()?;
        Ok(file)
    })
    .await?
}

pub async fn stage(dest: &Path, install: impl AsyncFnOnce(&Path) -> Result<()>) -> Result<()> {
    if dest.exists() {
        return Ok(());
    }
    let parent = dest.parent().context(messages::INSTALL_FAILED)?;
    fs::create_dir_all(parent)?;
    let temp = tempdir_in(parent)?;
    install(temp.path()).await?;
    fs::rename(temp.path(), dest)?;
    Ok(())
}
