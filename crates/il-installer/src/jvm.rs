use crate::{
    InstalledPackage, messages,
    runtime::RUST_TARGET,
    storage::{
        self, ARCHIVE_SUFFIX, ARM_MAC, WINDOWS, data_directory, download, executable, extract,
        gunzip, lock, make_executable, platform, run, stage,
    },
};
use anyhow::{Result, bail, ensure};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    env, fs,
    path::{Path, PathBuf},
    sync::OnceLock,
};
use tokio::process::Command;

pub const JAVA: &str = "jdtls";
pub const KOTLIN: &str = "kotlin-analyzer";
pub const IDEA: &str = "jetbrains";
pub const JAVA_VERSION: &str = "1.64.0";
pub const KOTLIN_VERSION: &str = "1.3.0";
pub const IDEA_VERSION: &str = "271.2085.0";
pub const LOMBOK_VERSION: &str = "1.18.44";
const JDT_BUILD: &str = "202612071418";
const JDK_VERSION: &str = "25.0.5.1";
const JDK_BUILD: &str = "2";
const JDK_MINIMUM: u32 = 25;
const JDK_OVERRIDE: &str = "IL_JDT_JAVA_HOME";
const AGREEMENT: &str = "EULA.txt";
const EULA_PREFIX: usize = 16;
const JDK_SHA: &str = platform(
    "248353ea41be39d5d2c1c67c7ce0ae4d1668966aacd0c5308464bc1be42f677b",
    "b4b96fb7b9babd1b4faab1238e1835d0d7dd77b0690d220643c749a9ac00db36",
    "849d380ab0a64d9098e7d3a2de28beb73841c3b255c8284f019ccd8748c5eb5b",
);
const JDT_SHA: &str = "3621cbc4649c676873676bfde8bcf07bf3ed08da19e04bd98ab8aff5debdf6fd";
const LOMBOK_SHA: &str = "c6e91bfdc358bb1efb25ee185e95aaf9b600043e5f81d03bd76aefc01035bf86";
const KOTLIN_SHA: &str = platform(
    "18c09201db8f47b4b10e958b3413c9c6427de8f4cadb180d08ee85e1988c2e35",
    "922f07ef0ade7350c72104493e863f640b451edfe957411ce3ac3bf184b7fd95",
    "24e1b8c6e3d72223f27d919f82954ffabda108906c442bf45636dd9b2c6e0c30",
);
const IDEA_SHA: &str = platform(
    "0b8022627f20cdbe52508afbd5dcb3a6e18afc170fb84d8f70d92ad87b815a78",
    "860e9ab04b99640790112a96de7f7df024b28bf3d6b573e5102a1a627b8e4a8e",
    "9ab4ecd982a8abdfaa1fff1bcdd4246db2d071653168c78555a5869271ee3f9f",
);

pub fn lombok() -> PathBuf {
    data_directory().join(format!("lombok-{LOMBOK_VERSION}.jar"))
}
pub fn idea_bundle() -> PathBuf {
    let dir = data_directory().join(IDEA_VERSION);
    if WINDOWS {
        dir
    } else {
        dir.join("intellij-server-2027.1")
    }
}
pub fn idea_receipt() -> PathBuf {
    data_directory().join(IDEA_VERSION).join("accepted-eula")
}
pub fn managed_jdk() -> PathBuf {
    data_directory().join(format!("temurin-{JDK_VERSION}-{JDK_BUILD}"))
}
fn compatible(home: &Path) -> bool {
    home.join("bin").join(executable("java")).is_file()
        && fs::read_to_string(home.join("release")).is_ok_and(|release| {
            release
                .lines()
                .filter_map(|line| line.strip_prefix("JAVA_VERSION=\""))
                .any(|v| {
                    v.split(['.', '"'])
                        .next()
                        .and_then(|n| n.parse::<u32>().ok())
                        .is_some_and(|n| n >= JDK_MINIMUM)
                })
        })
}
pub fn runtime_jdk() -> PathBuf {
    static JDK: OnceLock<PathBuf> = OnceLock::new();
    JDK.get_or_init(|| {
        if let Some(home) = env::var_os(JDK_OVERRIDE) {
            return home.into();
        }
        let managed = if WINDOWS {
            managed_jdk()
        } else {
            managed_jdk().join("Contents/Home")
        };
        if compatible(&managed) {
            return managed;
        }
        let system = if WINDOWS {
            storage::local("javac").and_then(|p| p.parent()?.parent().map(Path::to_owned))
        } else {
            std::process::Command::new("/usr/libexec/java_home")
                .args(["-v", "25+"])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()))
        };
        [
            env::var_os("JAVA_HOME").map(PathBuf::from),
            env::var_os("JAVA_HOME_25_X64").map(PathBuf::from),
            system,
        ]
        .into_iter()
        .flatten()
        .find(|home| compatible(home))
        .unwrap_or(managed)
    })
    .clone()
}
fn eula_hash() -> Result<String> {
    let hash = format!(
        "{:x}",
        Sha256::digest(fs::read(idea_bundle().join(AGREEMENT))?)
    );
    Ok(hash[..EULA_PREFIX].to_owned())
}
pub async fn install_idea(accepted: Option<&str>) -> Result<String> {
    let _guard = lock(IDEA).await?;
    let dir = data_directory().join(IDEA_VERSION);
    stage(&dir, async |temp| {
        let suffix = if ARM_MAC { "-aarch64" } else { "" };
        let ext = if WINDOWS { ".win.zip" } else { ".sit" };
        let url = format!("https://download.jetbrains.com/language-server/intellij-server/{IDEA_VERSION}/intellij-server-{IDEA_VERSION}{suffix}{ext}");
        let file = temp.join(format!("server{ext}"));
        download(&url, &file, IDEA_SHA).await?;
        if WINDOWS { extract(&file, temp, 0).await? } else {
            run(Command::new("/usr/bin/ditto").args(["-x", "-k"]).arg(&file).arg(temp)).await?;
            fs::remove_file(&file)?;
        }
        Ok(())
    })
    .await?;
    let hash = eula_hash()?;
    if let Some(value) = accepted {
        ensure!(value == hash, messages::EULA_MISMATCH);
        fs::write(idea_receipt(), format!("{hash}\n"))?;
    }
    let launcher = idea_bundle()
        .join("bin")
        .join(executable("intellij-server"));
    Ok(messages::license(
        &launcher,
        &idea_bundle().join(AGREEMENT),
        &hash,
        accepted.is_some(),
    ))
}

pub fn package(id: &str, requested: Option<&str>) -> Result<InstalledPackage> {
    let (version, bin) = match id {
        JAVA => (
            JAVA_VERSION,
            if WINDOWS {
                "bin/jdtls.bat"
            } else {
                "bin/jdtls"
            }
            .to_owned(),
        ),
        KOTLIN => (KOTLIN_VERSION, executable(KOTLIN)),
        IDEA => (IDEA_VERSION, executable("bin/intellij-server")),
        _ => bail!("{} {id}", messages::UNKNOWN),
    };
    ensure!(
        requested.is_none_or(|v| v == version),
        "{} {version}",
        messages::PINNED
    );
    let path = if id == IDEA {
        idea_bundle()
    } else {
        data_directory().join(format!("{id}-{version}"))
    };
    let command = vec![path.join(bin).display().to_string()];
    Ok(InstalledPackage {
        id: id.to_owned(),
        version: version.to_owned(),
        path,
        command,
        env: HashMap::new(),
    })
}

pub fn installed(pkg: &InstalledPackage) -> Result<bool> {
    if !Path::new(&pkg.command[0]).is_file() {
        return Ok(false);
    }
    if pkg.id == IDEA {
        ensure!(
            idea_receipt().exists() && fs::read_to_string(idea_receipt())?.trim() == eula_hash()?,
            messages::CONSENT
        );
        return Ok(true);
    }
    Ok(compatible(&runtime_jdk()) && (pkg.id != JAVA || lombok().is_file()))
}

pub async fn ensure(pkg: &InstalledPackage) -> Result<()> {
    ensure!(pkg.id != IDEA, messages::IDEA_MANUAL);
    if !compatible(&runtime_jdk()) {
        ensure!(env::var_os(JDK_OVERRIDE).is_none(), messages::JDK_INVALID);
        let _guard = lock("temurin").await?;
        stage(&managed_jdk(), async |dir| {
            let cpu = if ARM_MAC { "aarch64" } else { "x64" };
            let os = if WINDOWS { "windows" } else { "mac" };
            let url = format!("https://github.com/adoptium/temurin25-binaries/releases/download/jdk-{JDK_VERSION}%2B{JDK_BUILD}/OpenJDK25U-jdk_{cpu}_{os}_hotspot_{JDK_VERSION}_{JDK_BUILD}{ARCHIVE_SUFFIX}");
            let file = dir.join("jdk.archive");
            download(&url, &file, JDK_SHA).await?;
            extract(&file, dir, 1).await
        })
        .await?;
    }
    let _guard = lock(&pkg.id).await?;
    if pkg.id == JAVA && !lombok().is_file() {
        let url = format!(
            "https://repo.maven.apache.org/maven2/org/projectlombok/lombok/{LOMBOK_VERSION}/lombok-{LOMBOK_VERSION}.jar"
        );
        let temp = lombok().with_extension("jar.part");
        download(&url, &temp, LOMBOK_SHA).await?;
        fs::rename(temp, lombok())?;
    }
    stage(&pkg.path, async |dir| {
        if pkg.id == JAVA {
            let file = dir.join("jdtls.tar.gz");
            let url = format!("https://download.eclipse.org/jdtls/milestones/{JAVA_VERSION}/jdt-language-server-{JAVA_VERSION}-{JDT_BUILD}.tar.gz");
            download(&url, &file, JDT_SHA).await?;
            extract(&file, dir, 0).await
        } else {
            let file = dir.join("analyzer.gz");
            let binary = dir.join(executable(KOTLIN));
            let url = format!("https://github.com/bash-spbu/kotlin-analyzer/releases/download/v{KOTLIN_VERSION}/kotlin-analyzer-{RUST_TARGET}.gz");
            download(&url, &file, KOTLIN_SHA).await?;
            gunzip(file, binary.clone()).await?;
            make_executable(&binary)
        }
    })
    .await?;
    ensure!(installed(pkg)?, "{} {}", messages::MISSING, pkg.id);
    Ok(())
}
