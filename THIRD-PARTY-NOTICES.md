# Third-party notices

unitydoc's source code is MIT licensed (see `LICENSE`). The sites it generates also
contain material from the sources below, under their own licenses. This file and
`LICENSE` are published with the generated site.

unitydoc is an unofficial tool. It is not affiliated with or endorsed by
Unity Technologies. "Unity" and the Unity logo are trademarks of Unity Technologies;
unitydoc uses no Unity logos or branding.

## Unity documentation

- **Source:** Unity's offline documentation download (the Scripting API, `Documentation/en/ScriptReference`), read from a folder you provide. It is not part of this repository.
- **Copyright:** © Unity Technologies
- **Documentation text and images:** [Creative Commons Attribution-NonCommercial-NoDerivatives 4.0 International (CC BY-NC-ND 4.0)](https://creativecommons.org/licenses/by-nc-nd/4.0/). Terms: <https://unity.com/legal/docs-terms>
- **Code snippets:** the [Unity Companion License v1.4](https://unity.com/legal/licenses/unity-companion-license), included as `UNITY-COMPANION-LICENSE.txt`. It allows use in connection with authoring content under a valid Unity Engine License, and never for competitive analysis or to develop a competing product or service.

**Changes made:** the pages are converted to rustdoc-style HTML pages, signatures are
re-laid out, overloads are shown as separate entries, and overloads without an example
get one that unitydoc builds from the signature or adapts from another overload's
example. Those are always labeled as such on the page. Unity's text is never reworded.

## rustdoc frontend

- **What:** rustdoc's stylesheets and scripts (`rustdoc-*.css`, `main-*.js`, `settings-*.js`, `storage-*.js`, ...), copied from the installed Rust toolchain's `rust-docs` component at build time and published in the site's `static.files/`.
- **Copyright:** The Rust Project Developers
- **License:** MIT OR Apache-2.0. The toolchain's license texts (`LICENSE-MIT-*.txt`, `LICENSE-APACHE-*.txt`, `COPYRIGHT-*.txt`) are copied into `static.files/` next to the files.

## Fonts

Copied from the same toolchain into `static.files/` and licensed under the
[SIL Open Font License 1.1](https://openfontlicense.org). Each font's license
text is published next to it (`*-LICENSE-*.txt`).

| Font                 | Copyright                                  |
| -------------------- | ------------------------------------------ |
| Fira Sans, Fira Mono | The Mozilla Foundation and Telefonica S.A. |
| Source Serif 4       | Adobe                                      |
| Source Code Pro      | Adobe Systems Incorporated                 |
| NanumBarunGothic     | NAVER Corporation                          |
