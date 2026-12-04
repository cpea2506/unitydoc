# unitydoc

Unity Scripting API documentation in the style of the Rust standard library.

<img width="2559" height="1295" alt="image" src="https://github.com/user-attachments/assets/783031dc-9a5e-40b9-83c5-9db92a3e5088" />

unitydoc reads Unity's offline documentation (the `ScriptReference` folder of the download) and generates a static site that looks and works like [doc.rust-lang.org/std](https://doc.rust-lang.org/std/index.html).

## Features

- **rustdoc's frontend**: themes, settings, keyboard shortcuts, search and sidebar, copied from the Rust toolchain at build time.
- **Unity's content**: descriptions, remarks, parameters and examples come from the pages, shown unchanged. unitydoc adds no hand-written prose.
- **Overloads as separate entries**: each overload has its own declaration, parameters, description and example. Long declarations break one parameter per line.
- **An example for every overload it can**: Unity's own when it has one. Otherwise an official example from elsewhere in the same type that calls exactly that overload, or a sibling's example with the arguments adapted, or one generated from the declaration. Anything not written by Unity as it stands is labeled on the page.
- **Images**: the images the pages use are copied once, by content, and shown inline.
- **Search**: rustdoc's own search UI (Search button, `S` or `/`) over every namespace, type and member, with dotted paths (`transform.translate`) and kind filters (`method:`, `class:`).
- **Namespace sidebar**: type pages list the other types of their namespace, loaded from one shared file per namespace. Search, the sidebar and the copy-path button are Rust compiled to WebAssembly, so the site has no hand-written JavaScript of its own.
- **Obsolete notices**: Unity's obsolete message is shown under the declaration, not inside the code.
- **One Unity version at a time**: whatever version the docs it reads are (for example `6000.6`).

## Configuration

unitydoc takes no arguments. It needs a Rust toolchain with the `rust-docs` component (`rustup component add rust-docs`) and the unzipped offline documentation. Set these environment variables:

| Variable          | Default      | Description                                                            |
| ----------------- | ------------ | ---------------------------------------------------------------------- |
| `UNITYDOC_ROOT`   | required     | The unzipped offline docs (the folder holding `Documentation` or `en`) |
| `UNITYDOC_OUT`    | `target/doc` | Output folder                                                          |
| `UNITYDOC_STRICT` | off          | Fail on broken links, missing pages or missing images                  |

## Contributing

Changes here should be about how things are rendered. Content errors belong to Unity. See [CONTRIBUTING.md](CONTRIBUTING.md) for the checks to run and a map of the source code. It is modeled on [csdoc](https://github.com/cpea2506/csdoc).

## License

unitydoc's code is MIT. Generated sites include Unity's documentation (CC BY-NC-ND 4.0, snippets under the Unity Companion License), rustdoc's frontend (MIT OR Apache-2.0) and its fonts (SIL OFL 1.1). See [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).