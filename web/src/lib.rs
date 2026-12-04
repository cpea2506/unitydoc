//! unitydoc's browser code, compiled to WebAssembly.
//!
//! The pages are plain HTML made by the site generator, with rustdoc's own script on top. This
//! code adds three things to them: the search (`search.rs` and `search_ui.rs`), the list of
//! types in the namespace sidebar, and the "copy path" button (`page.rs`).

mod dom;
mod json;
mod page;
mod search;
mod search_ui;

use wasm_bindgen::prelude::wasm_bindgen;

/// Runs when the WebAssembly has loaded.
#[wasm_bindgen(start)]
fn start() {
    page::start();
    search_ui::install();
}
