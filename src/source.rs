//! Locates and validates the unzipped Unity offline docs.
//!
//! Input: `UNITYDOC_ROOT`, either the `Documentation` folder, its `en` child,
//! or the `ScriptReference` folder itself. Nothing is fetched from the network.

use anyhow::{Result, bail};
use std::path::{Path, PathBuf};

/// Paths into one Unity docs download.
pub struct Source {
    /// `.../Documentation/en/ScriptReference`
    pub script_reference: PathBuf,
}

impl Source {
    /// Resolve the docs root from a user-supplied path.
    pub fn locate(root: &Path) -> Result<Source> {
        let candidates =
            [root.to_path_buf(), root.join("en"), root.join("Documentation").join("en")];
        for en in candidates {
            if en.join("ScriptReference").join("docdata").join("toc.json").is_file() {
                return Ok(Source {
                    script_reference: en.join("ScriptReference"),
                });
            }
        }
        bail!(
            "no ScriptReference/docdata/toc.json under {} (set UNITYDOC_ROOT to the unzipped Documentation folder)",
            root.display()
        )
    }

    pub fn toc_json(&self) -> PathBuf {
        self.script_reference.join("docdata").join("toc.json")
    }
}
