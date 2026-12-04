//! Build tasks for the repository.
//!
//! `cargo xtask web` compiles the browser code in `web/` to WebAssembly and writes the files
//! the site generator embeds into `web/dist/`:
//!
//! - `unitydoc_web.js`: the JavaScript glue made by wasm-bindgen, plus a small start-up script
//!   that loads the WebAssembly file (see `BOOTSTRAP`);
//! - `unitydoc_web_bg.wasm`: the compiled code;
//! - `unitydoc_web_bytes.js`: the same WebAssembly as base64, for pages opened from disk
//!   (`file://`), where browsers refuse to fetch a `.wasm` file.
//!
//! wasm-bindgen is used as a library (`wasm-bindgen-cli-support`), and so is binaryen's
//! `wasm-opt` (the `wasm-opt` crate, which compiles binaryen from source), so no command line
//! tool has to be installed or kept at a matching version, and every machine gets the same
//! output.
//!
//! `cargo xtask web --keep-names` keeps the function names in the WebAssembly, to find out
//! which code makes the file big.

use anyhow::{Context, Result, bail};
use base64::Engine as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use wasm_opt::Feature;

/// The WebAssembly features the Rust compiler uses for `wasm32-unknown-unknown` (they are
/// listed in the `target_features` section of its output).
///
/// binaryen is only allowed these. With every feature switched on it wrote an encoding for a
/// proposal (`compact-imports`) that browsers cannot load yet.
const FEATURES: [Feature; 8] = [
    Feature::BulkMemory,
    Feature::BulkMemoryOpt,
    Feature::CallIndirectOverlong,
    Feature::Multivalue,
    Feature::MutableGlobals,
    Feature::ReferenceTypes,
    Feature::SignExt,
    Feature::TruncSat,
];

const PACKAGE: &str = "unitydoc-web";
const WASM_NAME: &str = "unitydoc_web";

/// Runs after the glue code has been defined. It loads the WebAssembly next to this script,
/// and only once, however many times the script is included.
///
/// The names in quotes are replaced with the real (hashed) file names when the site is written.
const BOOTSTRAP: &str = r#"
(function () {
  "use strict";

  if (window.unitydocWebStarted) {
    return;
  }

  window.unitydocWebStarted = true;

  const script = document.currentScript;
  const base = script.src.slice(0, script.src.lastIndexOf("/") + 1);

  if (location.protocol !== "file:") {
    wasm_bindgen({ module_or_path: base + "unitydoc_web_bg.wasm" });
    return;
  }

  // Browsers do not let a page opened from disk fetch a .wasm file, so it comes as base64
  // in a script instead.
  const bytes = document.createElement("script");
  bytes.src = base + "unitydoc_web_bytes.js";
  bytes.onload = () => {
    const binary = atob(window.unitydocWebBytes);
    const module_or_path = Uint8Array.from(binary, (ch) => ch.charCodeAt(0));
    wasm_bindgen({ module_or_path });
  };
  document.head.appendChild(bytes);
})();
"#;

fn main() -> Result<()> {
    let mut arguments = std::env::args().skip(1);

    if arguments.next().as_deref() == Some("web") {
        return build_web(arguments.any(|argument| argument == "--keep-names"));
    }

    eprintln!("usage: cargo xtask web [--keep-names]");
    std::process::exit(2);
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives one level below the workspace root")
        .to_path_buf()
}

fn build_web(keep_names: bool) -> Result<()> {
    let root = workspace_root();
    let target_dir =
        std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), PathBuf::from);
    let dist = root.join("web/dist");

    compile(&root)?;

    let compiled =
        target_dir.join("wasm32-unknown-unknown/wasm-release").join(format!("{WASM_NAME}.wasm"));

    std::fs::create_dir_all(&dist)?;
    generate_glue(&compiled, &dist, keep_names)?;

    let wasm_path = dist.join(format!("{WASM_NAME}_bg.wasm"));
    optimize(&wasm_path, keep_names)?;

    let glue_path = dist.join(format!("{WASM_NAME}.js"));
    let glue = std::fs::read_to_string(&glue_path)?;
    std::fs::write(&glue_path, format!("{glue}\n{BOOTSTRAP}"))?;

    let wasm = std::fs::read(&wasm_path)?;
    let encoded = base64::engine::general_purpose::STANDARD.encode(&wasm);
    std::fs::write(
        dist.join(format!("{WASM_NAME}_bytes.js")),
        format!("window.unitydocWebBytes = \"{encoded}\";\n"),
    )?;

    report(&dist)
}

/// `cargo build` for the browser, with the size-first profile from the root `Cargo.toml`.
fn compile(root: &Path) -> Result<()> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let status = Command::new(cargo)
        .current_dir(root)
        .env("RUSTFLAGS", path_remapping(root)?)
        .args(["build", "--package", PACKAGE])
        .args(["--target", "wasm32-unknown-unknown", "--profile", "wasm-release"])
        .status()
        .context("running cargo")?;

    if !status.success() {
        bail!(
            "building {PACKAGE} failed. If the target is missing, run: \
             rustup target add wasm32-unknown-unknown"
        );
    }

    Ok(())
}

/// Compiler flags that replace the machine's own directories in the output with fixed names.
///
/// Panic messages in the standard library and in dependencies contain the path of their source
/// file. Without this the published file would hold the builder's home directory (and so their
/// user name), and a build on one machine would differ from a build on another. This replaces
/// any `RUSTFLAGS` set in the environment, which is fine here: nothing else is needed for this
/// one crate.
fn path_remapping(root: &Path) -> Result<String> {
    let cargo_home = std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|home| home.join(".cargo")))
        .context("could not find the Cargo home directory")?;
    let sysroot = Command::new("rustc")
        .args(["--print", "sysroot"])
        .output()
        .context("running rustc")?
        .stdout;
    let sysroot = String::from_utf8(sysroot)?;

    Ok(format!(
        "--remap-path-prefix={}=/unitydoc --remap-path-prefix={}=/cargo --remap-path-prefix={}=/rust",
        root.display(),
        cargo_home.display(),
        sysroot.trim(),
    ))
}

/// The JavaScript glue and the processed `.wasm`, written to `dist`.
fn generate_glue(compiled: &Path, dist: &Path, keep_names: bool) -> Result<()> {
    let mut bindgen = wasm_bindgen_cli_support::Bindgen::new();

    bindgen
        .input_path(compiled)
        .out_name(WASM_NAME)
        .typescript(false)
        .remove_name_section(!keep_names)
        .remove_producers_section(true);
    // A plain script (not an ES module), so it also works when a page is opened from disk.
    bindgen.no_modules(true)?;
    bindgen.generate(dist)?;

    Ok(())
}

/// Make the file as small as binaryen can (`wasm-opt -Oz`).
fn optimize(wasm_path: &Path, keep_names: bool) -> Result<()> {
    let before = std::fs::metadata(wasm_path)?.len();
    let optimized = wasm_path.with_extension("opt.wasm");
    let mut options = wasm_opt::OptimizationOptions::new_optimize_for_size_aggressively();

    options.mvp_features_only();

    for feature in FEATURES {
        options.enable_feature(feature);
    }

    options.debug_info(keep_names);
    options.run(wasm_path, &optimized).context("running wasm-opt")?;
    std::fs::rename(&optimized, wasm_path)?;

    let after = std::fs::metadata(wasm_path)?.len();

    println!("wasm-opt: {before} -> {after} bytes");

    check_loadable(wasm_path)
}

/// Check the file against the original WebAssembly plus exactly the features in `FEATURES`. A
/// file that fails this would break the search and the sidebar for every visitor.
fn check_loadable(wasm_path: &Path) -> Result<()> {
    use wasmparser::WasmFeatures as Allowed;

    let allowed = Allowed::WASM1
        | Allowed::BULK_MEMORY
        | Allowed::BULK_MEMORY_OPT
        | Allowed::CALL_INDIRECT_OVERLONG
        | Allowed::MULTI_VALUE
        | Allowed::REFERENCE_TYPES
        | Allowed::SATURATING_FLOAT_TO_INT
        | Allowed::SIGN_EXTENSION;
    let bytes = std::fs::read(wasm_path)?;

    wasmparser::Validator::new_with_features(allowed)
        .validate_all(&bytes)
        .map(|_| ())
        .context("the optimized WebAssembly is not valid standard WebAssembly")
}

/// Print each output file's size, raw and gzip-compressed (what a browser downloads).
fn report(dist: &Path) -> Result<()> {
    println!("web/dist:");

    for name in
        [format!("{WASM_NAME}.js"), format!("{WASM_NAME}_bg.wasm"), format!("{WASM_NAME}_bytes.js")]
    {
        let path = dist.join(&name);
        let raw = std::fs::metadata(&path)?.len();
        let gzip = Command::new("gzip")
            .args(["-9", "-c"])
            .arg(&path)
            .output()
            .map_or(0, |output| output.stdout.len());

        println!("  {name:<24} {raw:>9} bytes   {gzip:>9} bytes gzip");
    }

    Ok(())
}
