//! Builds pgvector for the bundled PostgreSQL (see `scripts/build-pgvector.sh`) and leaves
//! the library (`vector.so` on Linux, `vector.dylib` on macOS), `vector.control`, `vector.sql`
//! and `vector.pgversion` in `OUT_DIR` for `src/pgvector.rs` to embed. On platforms other than
//! Linux `x86_64` and macOS `aarch64` the files are empty and the agent reports that there is
//! no pgvector there.

use std::error::Error;
use std::path::PathBuf;
use std::process::Command;

fn main() -> Result<(), Box<dyn Error>> {
    let out = PathBuf::from(std::env::var("OUT_DIR")?).join("pgvector");
    let script = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR")?)
        .join("..")
        .join("scripts")
        .join("build-pgvector.sh");
    println!("cargo:rerun-if-changed={}", script.display());
    println!("cargo:rerun-if-env-changed=POSTGRESQL_VERSION");

    let target_os = std::env::var("CARGO_CFG_TARGET_OS")?;
    let target_arch = std::env::var("CARGO_CFG_TARGET_ARCH")?;
    if target_os == "macos" {
        build_memory_helper(&target_arch)?;
    }
    // The name `src/pgvector.rs` embeds, and the PostgreSQL archive the script builds against.
    let library = if target_os == "macos" {
        "vector.dylib"
    } else {
        "vector.so"
    };
    let postgresql_target = match (target_os.as_str(), target_arch.as_str()) {
        ("linux", "x86_64") => Some("x86_64-unknown-linux-gnu"),
        ("macos", "aarch64") => Some("aarch64-apple-darwin"),
        _ => None,
    };
    if let Some(postgresql_target) = postgresql_target {
        // Cargo's build variables (`DEBUG`, `OPT_LEVEL`, ...) would reach `make` and change
        // the compiler flags, so the script gets a clean environment.
        let mut command = Command::new("bash");
        command
            .arg(&script)
            .arg(&out)
            .arg(postgresql_target)
            .env_clear();
        // `DEVELOPER_DIR` picks the Xcode that `xcrun` uses on macOS.
        for var in [
            "PATH",
            "HOME",
            "TMPDIR",
            "POSTGRESQL_VERSION",
            "DEVELOPER_DIR",
        ] {
            if let Some(value) = std::env::var_os(var) {
                command.env(var, value);
            }
        }
        let status = command.status()?;
        if !status.success() {
            return Err(format!("{} failed: {status}", script.display()).into());
        }
    } else {
        std::fs::create_dir_all(&out)?;
        for name in [library, "vector.control", "vector.sql", "vector.pgversion"] {
            std::fs::write(out.join(name), b"")?;
        }
    }
    Ok(())
}

/// `LocalAuthentication` takes the name and icon from the requesting app.
/// Use the same helper bundle beside the agent in development and in Forge.
fn build_memory_helper(arch: &str) -> Result<(), Box<dyn Error>> {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR")?);
    let source = manifest.join("native/Memory.swift");
    let credentials = source.with_file_name("Credential.swift");
    let info = source.with_file_name("Info.plist");
    let icon = manifest.join("../app/assets/icon.icns");
    for input in [&source, &credentials, &info, &icon] {
        println!("cargo:rerun-if-changed={}", input.display());
    }
    let out = PathBuf::from(std::env::var("OUT_DIR")?);
    let profile = out
        .ancestors()
        .nth(3)
        .ok_or("missing Cargo profile directory")?;
    let arch = if arch == "aarch64" { "arm64" } else { arch };
    let helper = out.join("construct-memory");
    let status = Command::new("xcrun")
        .args(["swiftc", "-O", "-target"])
        .arg(format!("{arch}-apple-macosx12.0"))
        .arg("-module-cache-path")
        .arg(out.join("swift-cache"))
        .arg(source)
        .arg(credentials)
        .arg("-o")
        .arg(&helper)
        .status()?;
    if !status.success() {
        return Err("could not build the memory helper".into());
    }
    let bundle = profile.join("Construct.app");
    let contents = bundle.join("Contents");
    std::fs::create_dir_all(contents.join("MacOS"))?;
    std::fs::create_dir_all(contents.join("Resources"))?;
    std::fs::copy(info, contents.join("Info.plist"))?;
    std::fs::copy(icon, contents.join("Resources/icon.icns"))?;
    std::fs::rename(helper, contents.join("MacOS/Construct"))?;
    // Preserve the helper's Keychain identity across local builds. Forge
    // re-signs this bundle with the release identity when packaging.
    let status = Command::new("codesign")
        .args(["--force", "--sign", "-", "--requirements"])
        .arg(r#"=designated => identifier "cf.construct.memory""#)
        .arg(bundle)
        .status()?;
    if !status.success() {
        return Err("could not sign the memory helper".into());
    }
    Ok(())
}
