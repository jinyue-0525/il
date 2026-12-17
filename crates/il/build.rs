use sha2::{Digest, Sha256};
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::SystemTime,
};

fn inputs(path: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for item in fs::read_dir(path)? {
        let file = item?.path();
        if file.is_dir() {
            inputs(&file, files)?;
        } else if file
            .extension()
            .is_some_and(|e| e == "rs" || e == "toml" || e == "json")
        {
            files.push(file);
        }
    }
    Ok(())
}

fn main() -> io::Result<()> {
    let root = Path::new("../..");
    let mut files = vec![
        root.join("Cargo.toml"),
        root.join("Cargo.lock"),
        root.join("install.sh"),
        root.join("install.ps1"),
        root.join("skills/il/SKILL.md"),
    ];
    println!("cargo:rerun-if-changed=../../crates");
    inputs(&root.join("crates"), &mut files)?;
    files.sort();
    let mut build = Sha256::new();
    let mut daemon = Sha256::new();
    let target = std::env::var("TARGET").map_err(io::Error::other)?;
    build.update(target);
    build.update(std::env::var("PROFILE").map_err(io::Error::other)?);
    for file in files {
        println!("cargo:rerun-if-changed={}", file.display());
        let content = fs::read(&file)?;
        let key = file.to_string_lossy().replace('\\', "/");
        build.update(&key);
        build.update(Sha256::digest(&content));
        if ![
            "render.rs",
            "management.rs",
            "SKILL.md",
            "install.sh",
            "install.ps1",
        ]
        .iter()
        .any(|name| key.ends_with(name))
        {
            daemon.update(&key);
            daemon.update(Sha256::digest(content));
        }
    }
    let timestamp = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_millis();
    println!("cargo:rustc-env=IL_BUILD={:x}", build.finalize());
    println!("cargo:rustc-env=IL_ENGINE={:x}", daemon.finalize());
    println!("cargo:rustc-env=IL_TIMESTAMP={timestamp}");
    Ok(())
}
