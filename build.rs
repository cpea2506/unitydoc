//! Checks that the browser code has been built before the site generator is compiled, because
//! the generator embeds it. Without this check a missing file would only show up as a
//! confusing "couldn't read ..." error.

const FILES: [&str; 3] =
    ["web/dist/unitydoc_web.js", "web/dist/unitydoc_web_bg.wasm", "web/dist/unitydoc_web_bytes.js"];

fn main() {
    for file in FILES {
        println!("cargo::rerun-if-changed={file}");

        if !std::path::Path::new(file).exists() {
            println!(
                "cargo::error={file} is missing. Build the browser code first with: \
                 cargo xtask web (needs the wasm32 target: rustup target add wasm32-unknown-unknown)"
            );
        }
    }
}
