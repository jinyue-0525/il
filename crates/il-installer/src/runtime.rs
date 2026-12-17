use crate::{
    messages,
    storage::{
        self, ARCHIVE_SUFFIX, WINDOWS, data_directory, download, extract, lock, packages, platform,
        stage,
    },
};
use anyhow::{Context, Result};
use semver::Version;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
};

#[derive(Clone, Copy)]
pub enum Runtime {
    Node,
    Npm,
    Go,
    Dotnet,
    Rust,
}

const NODE: &str = "node";
const NPM: &str = "npm";
const GO: &str = "go";
const DOTNET: &str = "dotnet";
const RUST: &str = "rust";
const RUSTC: &str = "rustc";
const RUST_SOURCE: &str = "rust-src";
const NPM_CLI: &str = "bin/npm-cli.js";
const NODE_MIN: Version = Version::new(22, 22, 2);
const GO_MIN: Version = Version::new(1, 27, 0);
const DOTNET_SDK: &str = "10.";
const NODE_TARGET: &str = platform("darwin-arm64", "darwin-x64", "win-x64");
const GO_TARGET: &str = platform("darwin-arm64", "darwin-amd64", "windows-amd64");
const DOTNET_TARGET: &str = platform("osx-arm64", "osx-x64", "win-x64");
pub const RUST_TARGET: &str = platform(
    "aarch64-apple-darwin",
    "x86_64-apple-darwin",
    "x86_64-pc-windows-msvc",
);
const RUST_SUFFIX: &str = if WINDOWS { ".tar.gz" } else { ".tar.xz" };
const NODE_SHA: &str = platform(
    "a729e07b7a04780eaf657544ab0a6d6c25a64a06f835cbc4caf50d9fe4126e14",
    "584e8ea7a28ae61bd74d550c23883026b6febf7c0def35588a0ff62128875272",
    "97cde0e6f2bfc44422cdb37ea507ca06f257b8bd70852ee532d44684e46561fc",
);
const NPM_SHA: &str = "f36811c4aae1fde639527368ae44c571d050006a608d67a191f195a801a52637a312d259186254aa3a3799b05335b7390539cf28656d18f0591a1125ba35f973";
const GO_SHA: &str = platform(
    "fc3e42ad253316ca380b8c79650e5949a2070035240bcba14020400eef19d2b0",
    "830cfc7aa9cac957f03908131bee2a0e0e5d5b22f1596e2b5dcdd8740e1ee597",
    "d32fac0b088b92c35df5c230fd5e8a71f3b68c5196c5c53dd349cbcb989e1847",
);
const DOTNET_SHA: &str = platform(
    "4930fde3d05c805ea811953d18fdad639dc5b06d865a24a5cbfa19552ec136b5cd30795d73c9cac5df4ec7e3f8c9236df154d2edb3ee3adbee0156f674cf4543",
    "7bfabbb3225bf94932bbc22e2bd736b4198c4411845de25e0f20c890acc018d3748932e243110a378d328e4fef46869e484d74078b180fbf596f5ded22db77e5",
    "0f6f74b00a3a610520f722ae54ef00fdd5039df797eae23f42ed705a0d7d156759ca4aedbf888f5039d60d75e9a547e330e03e3f73a567a06c519fb09237c282",
);
const RUST_ARCHIVES: &[(&str, &str)] = &[
    (
        RUSTC,
        platform(
            "48a4996564c1abca4cc127fb6c4a074fa3f30a5a4e28541352410507dd994201",
            "443b5a764d1d9ab3ccd3b21d21a9fb24068efa5165eb6e202c6b53277b50db7b",
            "a7b9a26622f73a766420dfda1537b9db46e8bb824f61cad5723e2084353bfc20",
        ),
    ),
    (
        "cargo",
        platform(
            "cac3f5071773bce283547d7077c6503762d416f30eaf6cfdb0fca7664bd1887f",
            "fdca44fb047b4a105cdf507c5698fa880990d7130edeb7ba21dcf017c4c560ba",
            "3c798b63cca76130374776b2d766aa54a12ce76f869b426e0e8eea333babf07c",
        ),
    ),
    (
        "rust-std",
        platform(
            "8095a1b29a4ea8cc9233515a47aacc7708c2ff79a5b9b914242ce4dff1627b84",
            "c3e882195d02fc6af0444a67e2929431f041d867ca1018a853acb61052108c4c",
            "9c84d2c6d08edc061bb86653995dc371d15a2a698b6f7c2b2f05f8e4bc591dbb",
        ),
    ),
    (
        RUST_SOURCE,
        if WINDOWS {
            "6371047fbdd595fa0df700f45b829d2c26e69b35e8556f8fe43b0c5ac6656e92"
        } else {
            "7fa2b6310c255785f6567c5745b38a7c75070703f777d0c8c53a867019b31128"
        },
    ),
];

fn output(command: &Path, args: &[&str]) -> Option<String> {
    let mut cmd = Command::new(command);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(storage::CREATE_NO_WINDOW);
    }
    let result = cmd.args(args).current_dir(data_directory()).output().ok()?;
    result
        .status
        .success()
        .then(|| String::from_utf8_lossy(&result.stdout).trim().to_owned())
}

impl Runtime {
    fn release(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Node => (
                NODE,
                "24.24.0",
                if WINDOWS { "node.exe" } else { "bin/node" },
            ),
            Self::Npm => (NPM, "11.11.0", NPM_CLI),
            Self::Go => (GO, "1.27.5", if WINDOWS { "bin/go.exe" } else { "bin/go" }),
            Self::Dotnet => (
                DOTNET,
                "10.0.405",
                if WINDOWS { "dotnet.exe" } else { "dotnet" },
            ),
            Self::Rust => (
                RUST,
                "1.100.1",
                if WINDOWS {
                    "bin/rustc.exe"
                } else {
                    "bin/rustc"
                },
            ),
        }
    }

    fn local(self) -> Option<PathBuf> {
        match self {
            Self::Node => {
                static NODE_PATH: OnceLock<Option<PathBuf>> = OnceLock::new();
                NODE_PATH
                    .get_or_init(|| {
                        let legacy = data_directory().join(NODE).join(self.release().2);
                        [
                            env::var_os("IL_NODE").map(PathBuf::from),
                            Some(legacy),
                            storage::local(NODE),
                        ]
                        .into_iter()
                        .flatten()
                        .filter(|path| path.is_absolute() && path.is_file())
                        .find(|path| {
                            output(path, &["--version"]).is_some_and(|v| {
                                Version::parse(v.trim_start_matches('v'))
                                    .is_ok_and(|v| v >= NODE_MIN)
                            })
                        })
                    })
                    .clone()
            }
            Self::Npm => None,
            Self::Go => {
                let go = storage::local(GO)?;
                output(&go, &["version"])?
                    .split_whitespace()
                    .nth(2)?
                    .strip_prefix(GO)
                    .and_then(|v| Version::parse(v).ok())
                    .filter(|v| *v >= GO_MIN)
                    .map(|_| go)
            }
            Self::Dotnet => {
                let dotnet = storage::local(DOTNET)?;
                output(&dotnet, &["--list-sdks"])?
                    .lines()
                    .any(|v| v.starts_with(DOTNET_SDK))
                    .then_some(())?;
                if WINDOWS {
                    Some(dotnet)
                } else {
                    fs::canonicalize(dotnet).ok()
                }
            }
            Self::Rust => {
                let rustc = storage::local(RUSTC)?;
                storage::local("cargo")?;
                let sysroot = output(&rustc, &["--print", "sysroot"])?;
                Path::new(&sysroot)
                    .join("lib/rustlib/src/rust/library")
                    .is_dir()
                    .then_some(rustc)
            }
        }
    }

    fn home(self) -> PathBuf {
        let (name, version, _) = self.release();
        packages().join("runtime").join(name).join(version)
    }

    pub fn find(self) -> Option<PathBuf> {
        let bin = self.home().join(self.release().2);
        if bin.is_file() {
            Some(bin)
        } else {
            self.local()
        }
    }

    pub async fn ensure(self) -> Result<PathBuf> {
        if let Some(path) = self.find() {
            return Ok(path);
        }
        let (name, version, bin) = self.release();
        let _guard = lock(name).await?;
        let home = self.home();
        stage(&home, async |dir| {
            let file = dir.join("runtime.archive");
            match self {
                Self::Node => {
                    let url = format!("https://nodejs.org/dist/v{version}/node-v{version}-{NODE_TARGET}{ARCHIVE_SUFFIX}");
                    download(&url, &file, NODE_SHA).await?;
                    extract(&file, dir, 1).await?;
                }
                Self::Npm => {
                    download(&format!("https://registry.npmjs.org/npm/-/npm-{version}.tgz"), &file, NPM_SHA).await?;
                    extract(&file, dir, 1).await?;
                }
                Self::Go => {
                    download(&format!("https://go.dev/dl/go{version}.{GO_TARGET}{ARCHIVE_SUFFIX}"), &file, GO_SHA).await?;
                    extract(&file, dir, 1).await?;
                }
                Self::Dotnet => {
                    let url = format!("https://builds.dotnet.microsoft.com/dotnet/Sdk/{version}/dotnet-sdk-{version}-{DOTNET_TARGET}{ARCHIVE_SUFFIX}");
                    download(&url, &file, DOTNET_SHA).await?;
                    extract(&file, dir, 0).await?;
                }
                Self::Rust => {
                    for &(part, hash) in RUST_ARCHIVES {
                        let suffix = if part == RUST_SOURCE { String::new() } else { format!("-{RUST_TARGET}") };
                        let url = format!("https://static.rust-lang.org/dist/2026-11-27/{part}-{version}{suffix}{RUST_SUFFIX}");
                        download(&url, &file, hash).await?;
                        extract(&file, dir, 2).await?;
                    }
                }
            }
            anyhow::ensure!(dir.join(bin).is_file(), "{} {bin}", messages::MISSING);
            Ok(())
        })
        .await?;
        Ok(home.join(bin))
    }
}

pub async fn npm(node: &Path) -> Result<PathBuf> {
    let dir = node.parent().context(messages::MISSING)?;
    let root = if WINDOWS {
        dir
    } else {
        dir.parent().context(messages::MISSING)?
    };
    let bundled = root
        .join(if WINDOWS {
            "node_modules/npm"
        } else {
            "lib/node_modules/npm"
        })
        .join(NPM_CLI);
    if bundled.is_file() {
        Ok(bundled)
    } else {
        Runtime::Npm.ensure().await
    }
}
