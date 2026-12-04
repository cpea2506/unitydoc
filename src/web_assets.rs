//! The browser code (search, namespace sidebar, copy-path button), built by `cargo xtask web`.
//!
//! The files in `web/dist/` are embedded in the program and published with a hash of their
//! content in their names. A browser that kept an old script next to a new `.wasm` file would
//! break completely, and hashed names rule that out.

use crate::images::fnv1a_hash;

/// Eight hex digits that change whenever the bytes change.
fn hash_bytes(bytes: &[u8]) -> String {
    format!("{:08x}", fnv1a_hash(bytes) >> 32)
}

const SCRIPT: &str = include_str!("../web/dist/unitydoc_web.js");
const WASM: &[u8] = include_bytes!("../web/dist/unitydoc_web_bg.wasm");
const WASM_AS_TEXT: &str = include_str!("../web/dist/unitydoc_web_bytes.js");

/// The names the script itself uses for the other two files (see `BOOTSTRAP` in
/// `xtask/src/main.rs`).
const PLAIN_WASM_NAME: &str = "unitydoc_web_bg.wasm";
const PLAIN_AS_TEXT_NAME: &str = "unitydoc_web_bytes.js";

pub struct WebAssets {
    /// The script that every page includes.
    pub script_name: String,
    wasm_name: String,
    as_text_name: String,
    script: String,
}

impl WebAssets {
    pub fn new() -> Self {
        let mut content = SCRIPT.as_bytes().to_vec();
        content.extend_from_slice(WASM);

        let hash = hash_bytes(&content);
        let wasm_name = format!("unitydoc-web-{hash}.wasm");
        let as_text_name = format!("unitydoc-web-{hash}-bytes.js");
        let script = point_to_files(SCRIPT, &wasm_name, &as_text_name);

        WebAssets {
            script_name: format!("unitydoc-web-{hash}.js"),
            wasm_name,
            as_text_name,
            script,
        }
    }

    /// Every file to publish, in `static.files/`: its name and content.
    pub fn files(&self) -> [(&str, &[u8]); 3] {
        [
            (&self.script_name, self.script.as_bytes()),
            (&self.wasm_name, WASM),
            (&self.as_text_name, WASM_AS_TEXT.as_bytes()),
        ]
    }
}

/// The script with the hashed names in place of the plain ones. They only appear as quoted
/// text in its start-up code.
fn point_to_files(script: &str, wasm_name: &str, as_text_name: &str) -> String {
    script
        .replace(&format!("\"{PLAIN_WASM_NAME}\""), &format!("\"{wasm_name}\""))
        .replace(&format!("\"{PLAIN_AS_TEXT_NAME}\""), &format!("\"{as_text_name}\""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_start_up_code_points_to_the_hashed_files() {
        let assets = WebAssets::new();
        let script = String::from_utf8(assets.files()[0].1.to_vec()).unwrap();

        assert!(script.contains(&format!("\"{}\"", assets.wasm_name)));
        assert!(script.contains(&format!("\"{}\"", assets.as_text_name)));
        assert!(!script.contains(&format!("\"{PLAIN_WASM_NAME}\"")));
        assert!(!script.contains(&format!("\"{PLAIN_AS_TEXT_NAME}\"")));
    }

    #[test]
    fn names_change_when_the_content_changes() {
        let first = hash_bytes(b"one");

        assert_eq!(first, hash_bytes(b"one"));
        assert_ne!(first, hash_bytes(b"two"));
    }

    #[test]
    fn only_the_quoted_names_are_replaced() {
        let script = "a(\"unitydoc_web_bg.wasm\"); b(unitydoc_web_bg.wasm);";

        assert_eq!(
            point_to_files(script, "x.wasm", "y.js"),
            "a(\"x.wasm\"); b(unitydoc_web_bg.wasm);"
        );
    }
}
