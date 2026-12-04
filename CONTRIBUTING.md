# Contributing

Thanks for helping. Before opening a pull request, run:

```sh
rustup target add wasm32-unknown-unknown
cargo xtask web
cargo test --workspace
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy --package unitydoc-web --target wasm32-unknown-unknown -- -D warnings
```

`cargo xtask web` compiles the browser code in `web/` to WebAssembly into `web/dist/`; the generator embeds it, so run it first and again after changing `web/`. The Checks workflow runs the same commands on Linux and Windows. `cargo test` includes an end-to-end test (`tests/smoke.rs`) that builds the small fixture in `tests/fixtures/docs` in strict mode, so it needs the `rust-docs` component (`rustup component add rust-docs`).

## Note: content comes from Unity

unitydoc adds no hand-written prose. If a description or example is wrong, it is wrong in Unity's documentation. Changes here should be about how things are rendered. Never commit Unity's documentation (it is CC BY-NC-ND 4.0): `tests/fixtures/docs` is self-authored and only mimics the layout of the real pages, and the unit tests use inline HTML.

## Examples

An overload with no example of its own gets, in this order:

1. An official example from elsewhere in the same type that calls exactly this overload (shown as written, credited to its page).
2. An official example of a sibling overload, or from the type, with only the call's arguments changed to fit this signature.
3. One generated from the declaration (literals by type, `GetComponent<T>()` for components, `if (TryX(..., out T x))` for `Try*` methods).

Each is labeled on the page. All of this lives in `src/examples/` and never runs any code.

## Layout

| Path                                  | Role                                                                        |
| ------------------------------------- | --------------------------------------------------------------------------- |
| `src/main.rs`                         | entry point: configuration, pipeline, report, strict mode                   |
| `src/source.rs`, `src/toc.rs`         | locate the unzipped docs; `docdata/toc.json` → namespaces and types         |
| `src/unity_html.rs`, `src/kind.rs`    | read type and member pages; type kinds and member sections                  |
| `src/model.rs`                        | pass 1: namespace tree, anchors, page-stem → URL link table, type lookups   |
| `src/docs.rs`                         | page HTML → sanitized HTML, C# highlighting, declaration layout             |
| `src/images.rs`                       | find, hash, copy and rewrite images                                         |
| `src/assets.rs`                       | copies rustdoc's `static.files` from the toolchain                          |
| `src/render/`                         | pass 2: pages (`mod.rs`), overload entries and examples (`members.rs`), search index (`search.rs`) |
| `src/views.rs`                        | page markup as Leptos views rendered to static HTML, in rustdoc's DOM      |
| `src/examples/`                       | declarations, literals, generation, adaptation and reuse of examples        |
| `src/linkcheck.rs`                    | local link checker (report only; an error in strict mode)                   |
| `src/web_assets.rs`                   | embeds the built browser code and publishes it under hashed file names      |
| `web/`                                | browser code in Leptos, compiled to WebAssembly: search, namespace sidebar, copy path |
| `xtask/`                              | `cargo xtask web`: builds, optimizes and validates the WebAssembly          |
| `static/`                             | stylesheet and the empty loader files rustdoc's `main.js` expects          |
| `tests/`                              | `smoke.rs` end-to-end test and the self-authored fixture docs               |
| `LICENSE`, `THIRD-PARTY-NOTICES.md`, `UNITY-COMPANION-LICENSE.txt` | licenses that travel with every generated site |
| `.github/workflows/checks.yml`        | format, lint, test                                                          |