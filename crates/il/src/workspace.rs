use crate::messages as msg;
use anyhow::{Context, Result, anyhow};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub const GIT: &str = ".git";
pub const CONFIG: &str = "IL_CONFIG";
pub const INDEX: &str = "engines";
pub const ACTIVE: &str = "active";
pub const LOCK: &str = "lock";
pub const ALIAS: &str = "il://";
const DIGITS: usize = 16;
pub fn hash(input: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(input))[..DIGITS].into()
}
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
pub fn home() -> Result<PathBuf> {
    env::home_dir().context(msg::NO_HOME)
}
pub fn cache() -> Result<PathBuf> {
    if cfg!(windows) {
        Ok(il_installer::data_directory().join("cache"))
    } else {
        Ok(home()?.join("Library/Caches/il"))
    }
}
pub fn portable(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}
pub fn uri(path: &Path) -> Result<String> {
    url::Url::from_file_path(path)
        .map(String::from)
        .map_err(|_| anyhow!("{} {}", msg::BAD_POSITION, path.display()))
}
pub fn file(uri: &str) -> Option<PathBuf> {
    url::Url::parse(uri).ok()?.to_file_path().ok()
}
pub fn config_path() -> Result<PathBuf> {
    if let Some(path) = env::var_os(CONFIG) {
        return Ok(dunce::canonicalize(path)?);
    }
    Ok(home()?.join(".config/il/config.json"))
}
#[derive(Debug)]
pub struct Workspace {
    pub root: PathBuf,
    pub config_id: String,
    pub dir: PathBuf,
    pub key: String,
}
impl Workspace {
    pub fn discover(cwd: &Path) -> Result<Self> {
        let root = if let Some(root) = cwd.ancestors().find(|dir| dir.join(GIT).exists()) {
            root
        } else {
            crate::code::nearest(cwd)?.unwrap_or(cwd)
        };
        Self::at(root.to_path_buf())
    }
    pub fn at(root: PathBuf) -> Result<Self> {
        let config = config_path()?;
        let config_id = if config.is_file() {
            let meta = config.metadata()?;
            hash(format!(
                "{}:{}:{}",
                config.display(),
                meta.len(),
                meta.modified()?.duration_since(UNIX_EPOCH)?.as_nanos()
            ))
        } else {
            hash("")
        };
        let mut name = portable(&root);
        if cfg!(windows) {
            name.make_ascii_lowercase()
        }
        let key = hash(format!("{name}\0{config_id}"));
        Ok(Self {
            root,
            config_id,
            key,
            dir: cache()?,
        })
    }
    pub fn entry(&self) -> PathBuf {
        self.dir.join(&self.key).with_extension(ACTIVE)
    }
    pub fn ensure_dir(&self) -> Result<()> {
        fs::create_dir_all(&self.dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&self.dir, fs::Permissions::from_mode(0o700))?;
        }
        Ok(())
    }
}
pub fn exclusive(path: &Path) -> Result<fs::File> {
    let lease = fs::File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)?;
    lease.lock()?;
    Ok(lease)
}
pub fn write_atomic(path: &Path, data: &[u8]) -> Result<()> {
    use std::io::Write;
    let mut file = tempfile::NamedTempFile::new_in(path.parent().context(msg::NO_HOME)?)?;
    file.write_all(data)?;
    file.persist(path)?;
    Ok(())
}
