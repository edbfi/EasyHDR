//! Build script for `EasyHDR`
//!
//! This build script performs three main tasks:
//! 1. Compiles Slint UI files (`ui/main.slint`) into Rust code
//! 2. Embeds the commit SHA for runtime access
//! 3. On Windows, embeds application resources (icon, version info, manifest) into the executable
//!
//! The Windows resources include:
//! - Application icon (`assets/icon.ico`)
//! - Version information from `Cargo.toml`
//! - Product metadata (name, description, copyright)
//! - Windows manifest for DPI awareness and compatibility

use std::path::Path;
use std::process::Command;

fn main() {
    // Compile Slint UI files, with the same widgets on every platform. Tests find elements through
    // the debug information.
    let ui_config = slint_build::CompilerConfiguration::new()
        .with_style("fluent".to_string())
        .with_debug_info(true);
    slint_build::compile_with_config("ui/main.slint", ui_config)
        .expect("Failed to compile Slint UI files. Check ui/main.slint for syntax errors.");

    // Shown as the build ID, next to the version that Cargo provides itself
    let git_commit = git(&["rev-parse", "--short=7", "HEAD"]);
    println!(
        "cargo:rustc-env=GIT_COMMIT_SHA={}",
        git_commit.as_deref().unwrap_or("unknown")
    );
    // The log of HEAD grows with every commit and checkout, unlike HEAD itself, which only names the
    // branch. Git knows where it is, also in a linked worktree.
    if let Some(log) = git(&["rev-parse", "--git-path", "logs/HEAD"])
        && Path::new(&log).exists()
    {
        println!("cargo:rerun-if-changed={log}");
    }

    // Embed Windows resources (icon, version info)
    #[cfg(windows)]
    {
        let mut res = winres::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        // ProductName: Full descriptive name shown in file properties
        res.set(
            "ProductName",
            "EasyHDR - Automatic HDR management for Windows",
        );
        // FileDescription: Brief name shown in Windows Task Manager
        res.set("FileDescription", "EasyHDR");
        res.set("CompanyName", "engels74");
        res.set("LegalCopyright", "Copyright © 2025 engels74");
        res.set("OriginalFilename", "easyhdr.exe");
        res.set("FileVersion", env!("CARGO_PKG_VERSION"));
        res.set("ProductVersion", env!("CARGO_PKG_VERSION"));
        res.compile()
            .expect("Failed to compile Windows resources. Check that assets/icon.ico exists.");
    }
}

/// The output of a Git command, or `None` if it fails, for example outside of a repository
fn git(arguments: &[&str]) -> Option<String> {
    let output = Command::new("git").args(arguments).output().ok()?;
    let text = output.status.success().then_some(output.stdout)?;
    Some(String::from_utf8(text).ok()?.trim().to_string())
}
