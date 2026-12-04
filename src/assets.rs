//! Finds rustdoc's frontend files in the installed Rust toolchain and copies
//! them to the output. File names contain content hashes, so they are found by
//! prefix and extension, never hard-coded.
//!
//! Needs the `rust-docs` rustup component (`rustup component add rust-docs`).

use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use std::process::Command;

pub struct Assets {
    pub directory: PathBuf,
    pub normalize_css: String,
    pub rustdoc_css: String,
    pub noscript_css: String,
    pub storage_js: String,
    pub main_js: String,
    pub settings_js: String,
    pub favicon_svg: String,
    pub favicon_png: String,
}

fn find(directory: &Path, prefix: &str, extension: &str) -> Result<String> {
    for entry in std::fs::read_dir(directory)?.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with(prefix) && name.ends_with(extension) {
            return Ok(name);
        }
    }
    bail!("no {prefix}*{extension} in {}", directory.display())
}

impl Assets {
    /// Locate `<sysroot>/share/doc/rust/html/static.files` of the active toolchain.
    pub fn load() -> Result<Assets> {
        let output =
            Command::new("rustc").args(["--print", "sysroot"]).output().context("running rustc")?;
        let sysroot = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let directory = PathBuf::from(sysroot).join("share/doc/rust/html/static.files");
        if !directory.is_dir() {
            bail!(
                "rustdoc static files not found at {} (run `rustup component add rust-docs`)",
                directory.display()
            );
        }
        Ok(Assets {
            normalize_css: find(&directory, "normalize-", ".css")?,
            rustdoc_css: find(&directory, "rustdoc-", ".css")?,
            noscript_css: find(&directory, "noscript-", ".css")?,
            storage_js: find(&directory, "storage-", ".js")?,
            main_js: find(&directory, "main-", ".js")?,
            settings_js: find(&directory, "settings-", ".js")?,
            favicon_svg: find(&directory, "favicon-", ".svg")?,
            favicon_png: find(&directory, "favicon-32x32-", ".png")?,
            directory,
        })
    }

    /// Copy the whole static folder to `<out>/static.files`.
    pub fn copy_to(&self, out: &Path) -> Result<usize> {
        let target = out.join("static.files");
        std::fs::create_dir_all(&target)?;
        let mut count = 0;
        for entry in std::fs::read_dir(&self.directory)?.flatten() {
            std::fs::copy(entry.path(), target.join(entry.file_name()))?;
            count += 1;
        }
        Ok(count)
    }
}
