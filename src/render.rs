//! Pass 2: writes every page in rustdoc's DOM so rustdoc's own CSS and JS give
//! themes, settings, sidebar and collapsing for free.
//!
//! Pages: landing, namespace pages, type pages (members inline, each overload its own
//! entry), `all.html`, plus the search index. Rustdoc's own search UI is kept; only its
//! backend is replaced by a small script (`static/unitydoc-search.js`).

use crate::assets::Assets;
use crate::docs::{
    Highlighter, PageContext, blocks_html, children_html, code_text, escape_html,
    signature_blocks_of, signature_html, signature_text,
};
use crate::examples;
use crate::images::Images;
use crate::kind::{Section, TypeKind};
use crate::model::{
    MemberEntry, Model, NamespaceEntry, TypeEntry, namespace_url, parent_namespace,
};
use crate::source::Source;
use crate::unity_html::{self, children_named, has_class, text_of};
use rayon::prelude::*;
use scraper::{ElementRef, Html, Selector};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex};

const STYLESHEET: &str = include_str!("../static/unitydoc.css");
const SEARCH_SCRIPT: &str = include_str!("../static/unitydoc-search.js");

/// rustdoc waits for its stringdex library before loading the search script; this stub
/// just runs the queued callbacks.
const STRINGDEX_STUB: &str = "(function(){var queued=window.StringdexOnload||[];window.StringdexOnload={push:function(callback){callback();}};queued.forEach(function(callback){callback();});})();";

pub const SITE_TITLE: &str = "Unity Scripting API";

/// Attribution shown at the bottom of every page.
const FOOTER: &str = r#"<footer class="unitydoc-footer"><p>Content &copy; Unity Technologies, licensed <a href="https://creativecommons.org/licenses/by-nc-nd/4.0/">CC BY-NC-ND 4.0</a>; code snippets under the <a href="{root}UNITY-COMPANION-LICENSE.txt">Unity Companion License v1.4</a>. Unofficial rustdoc-style site, not affiliated with Unity Technologies. Text is shown unchanged; use only while authoring Unity content. See <a href="https://unity.com/legal/docs-terms">Unity Documentation Terms of Use</a>.</p></footer>"#;

const GLOBAL_NAMESPACE_LABEL: &str = "(global namespace)";

/// An example Unity wrote itself (JS examples are ignored).
static EXAMPLE_SELECTOR: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse("pre.codeExampleCS").unwrap());

/// The `p.cl` metadata lines in a page header ("Inherits from: ...").
static META_SELECTOR: LazyLock<Selector> = LazyLock::new(|| Selector::parse("p.cl").unwrap());

/// Counters and collected results, shared by the parallel page writers.
pub struct Site<'a> {
    pub model: &'a Model,
    pub source: &'a Source,
    pub output_dir: PathBuf,
    pub assets: &'a Assets,
    pub images: &'a Images,
    /// Internal link targets that could not be resolved, with how often they appeared.
    pub unresolved_links: Mutex<HashMap<String, usize>>,
    pub pages_written: AtomicUsize,
    pub bytes_written: AtomicUsize,
    pub failed_pages: AtomicUsize,
    pub failed_members: AtomicUsize,
    /// How many examples of each kind were added to overloads that had none.
    pub example_counts: ExampleCounts,
}

/// Where an example shown under an overload came from.
#[derive(Clone, Copy)]
enum ExampleKind {
    /// Unity's own example from elsewhere in the type, shown as written.
    Official,
    /// A sibling's or the type's official example with the call arguments changed.
    Adapted,
    /// Built from the declaration alone.
    Generated,
}

/// Counts of the examples added, for the build report.
#[derive(Default)]
pub struct ExampleCounts {
    pub official: AtomicUsize,
    pub adapted: AtomicUsize,
    pub generated: AtomicUsize,
}

impl ExampleCounts {
    fn record(&self, kind: ExampleKind) {
        let counter = match kind {
            ExampleKind::Official => &self.official,
            ExampleKind::Adapted => &self.adapted,
            ExampleKind::Generated => &self.generated,
        };
        counter.fetch_add(1, Ordering::Relaxed);
    }
}

/// The parts that differ between pages; `Site::page` wraps them in the shared shell.
struct PageParts<'p> {
    title: &'p str,
    description: &'p str,
    /// Relative prefix from the page back to the site root (`../../`).
    root: &'p str,
    body_class: &'p str,
    sidebar_html: &'p str,
    main_html: &'p str,
}

/// What a type page's header says besides its name: metadata lines and the base type.
struct TypeHeader {
    metadata_html: String,
    base_type_html: String,
}

/// One example shown under an overload.
struct ShownExample {
    block_html: String,
    kind: ExampleKind,
}

/// What the overload entries of one member share.
struct MemberScope<'s, 'c> {
    type_entry: &'s TypeEntry,
    member: &'s MemberEntry,
    context: &'s PageContext<'c>,
    example_pool: &'s [examples::PoolEntry],
    infos: &'s [OverloadInfo],
}

/// What an overload shows: its first declaration and Unity's own example code, so an
/// overload without an example can borrow the logic of a sibling's.
struct OverloadInfo {
    signature: Option<String>,
    example_codes: Vec<String>,
}

/// `../` repeated once per folder in a root-relative URL.
pub fn root_for(url: &str) -> String {
    "../".repeat(url.matches('/').count())
}

fn original_url(version: &str, stem: &str) -> String {
    format!("https://docs.unity3d.com/{version}/Documentation/ScriptReference/{stem}.html")
}

fn namespace_label(namespace: &str) -> &str {
    if namespace.is_empty() {
        GLOBAL_NAMESPACE_LABEL
    } else {
        namespace
    }
}

/// A generated example in rustdoc's code-block markup, labeled below the code like csdoc so
/// it is never mistaken for Unity's docs. The `using` lines stay visible so the namespaces
/// of the types used are clear.
fn generated_block(code: &str, note: &str) -> String {
    let mut highlighted = String::new();
    Highlighter::default().feed(code.trim(), &mut highlighted);

    format!(
        "<div class=\"example-wrap\"><pre class=\"rust\" data-generated=\"\"><code>{highlighted}</code></pre></div><p class=\"unitydoc-generated-note\">{note}</p>"
    )
}

/// An official example from another page of the same type, shown as written and credited to
/// the page it comes from (it is Unity's text, not generated).
fn official_block(code: &str, source_stem: &str, context: &PageContext) -> String {
    let mut highlighted = String::new();
    Highlighter::default().feed(code.trim(), &mut highlighted);

    let source_link = match context.model.links.get(source_stem) {
        Some(link) => format!(
            "<a class=\"{}\" href=\"{}{}\">{}</a>",
            link.class,
            context.root,
            link.url,
            escape_html(source_stem)
        ),
        None => escape_html(source_stem),
    };

    format!(
        "<div class=\"example-wrap\"><pre class=\"rust\"><code>{highlighted}</code></pre></div><p class=\"unitydoc-generated-note\">Example from Unity's documentation of {source_link}, which calls this overload.</p>"
    )
}

impl<'a> Site<'a> {
    pub fn new(
        model: &'a Model,
        source: &'a Source,
        output_dir: &Path,
        assets: &'a Assets,
        images: &'a Images,
    ) -> Site<'a> {
        Site {
            model,
            source,
            output_dir: output_dir.to_path_buf(),
            assets,
            images,
            unresolved_links: Mutex::new(HashMap::new()),
            pages_written: AtomicUsize::new(0),
            bytes_written: AtomicUsize::new(0),
            failed_pages: AtomicUsize::new(0),
            failed_members: AtomicUsize::new(0),
            example_counts: ExampleCounts::default(),
        }
    }

    fn page_context<'b>(&'b self, root: &'b str) -> PageContext<'b> {
        PageContext {
            model: self.model,
            root,
            images: self.images,
            version: &self.model.version,
            unresolved: &self.unresolved_links,
        }
    }

    fn write(&self, url: &str, html: &str) {
        let path = self.output_dir.join(url);

        if let Some(directory) = path.parent() {
            let _ = std::fs::create_dir_all(directory);
        }

        if std::fs::write(&path, html).is_ok() {
            self.pages_written.fetch_add(1, Ordering::Relaxed);
            self.bytes_written.fetch_add(html.len(), Ordering::Relaxed);
        } else {
            self.failed_pages.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Write everything.
    pub fn render_all(&self) {
        std::fs::create_dir_all(&self.output_dir).ok();

        // rustdoc loads these three through its own search loader; see the meta tags
        // `data-search-js` and `data-stringdex-js` in `page`, and static/unitydoc-search.js.
        self.write("static.files/unitydoc-search.js", SEARCH_SCRIPT);
        self.write("static.files/unitydoc-stringdex.js", STRINGDEX_STUB);
        self.write("search.index/root.js", "");

        self.write("unitydoc.css", STYLESHEET);
        self.write("search-index.js", &self.search_index());
        self.write("index.html", &self.landing_page());
        self.write("all.html", &self.all_items_page());

        for namespace in self.model.namespaces.values() {
            self.write(&namespace.url, &self.namespace_page(namespace));
        }

        self.model.types.par_iter().for_each(|type_entry| match self.type_page(type_entry) {
            Some(html) => self.write(&type_entry.url, &html),
            None => {
                self.failed_pages.fetch_add(1, Ordering::Relaxed);
            }
        });
    }

    // ---------- page shell ----------

    fn page(&self, parts: &PageParts) -> String {
        let assets = self.assets;
        let version = escape_html(&self.model.version);
        let root = parts.root;
        let short_title = escape_html(parts.title.split(" - ").next().unwrap_or(parts.title));

        format!(
            r##"<!DOCTYPE html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1.0"><meta name="generator" content="unitydoc (rustdoc frontend)"><meta name="description" content="{description}"><title>{title}</title><link rel="stylesheet" href="{root}static.files/{normalize_css}"><link rel="stylesheet" href="{root}static.files/{rustdoc_css}"><link rel="stylesheet" href="{root}unitydoc.css"><meta name="rustdoc-vars" data-root-path="{root}" data-static-root-path="{root}static.files/" data-current-crate="unity" data-themes="" data-resource-suffix="" data-rustdoc-version="unitydoc" data-channel="stable" data-search-js="unitydoc-search.js" data-stringdex-js="unitydoc-stringdex.js" data-settings-js="{settings_js}"><script src="{root}static.files/{storage_js}"></script><script defer src="{root}static.files/{main_js}"></script><link rel="icon" type="image/svg+xml" href="{root}static.files/{favicon_svg}"><link rel="alternate icon" type="image/png" href="{root}static.files/{favicon_png}"></head><body class="rustdoc {body_class}" data-root="{root}"><a class="skip-main-content" href="#main-content">Skip to main content</a><rustdoc-topbar><h2><a href="#">{short_title}</a></h2></rustdoc-topbar><nav class="sidebar"><div class="sidebar-crate"><h2><a href="{root}index.html">{site_title}</a><span class="version">{version}</span></h2></div><div class="sidebar-elems"><section id="rustdoc-toc">{sidebar_html}</section></div></nav><div class="sidebar-resizer" title="Drag to resize sidebar"></div><main><div class="width-limiter"><section id="main-content" class="content" tabindex="-1">{main_html}{footer}</section></div></main></body></html>"##,
            description = escape_html(parts.description),
            title = escape_html(parts.title),
            body_class = parts.body_class,
            sidebar_html = parts.sidebar_html,
            main_html = parts.main_html,
            site_title = SITE_TITLE,
            normalize_css = assets.normalize_css,
            rustdoc_css = assets.rustdoc_css,
            settings_js = assets.settings_js,
            storage_js = assets.storage_js,
            main_js = assets.main_js,
            favicon_svg = assets.favicon_svg,
            favicon_png = assets.favicon_png,
            footer = FOOTER.replace("{root}", root),
        )
    }

    fn breadcrumbs(namespace: &str, root: &str) -> String {
        let mut parts = vec![format!("<a href=\"{root}index.html\">{SITE_TITLE}</a>")];

        if !namespace.is_empty() {
            let mut ancestors = Vec::new();
            let mut current = Some(namespace);

            while let Some(name) = current {
                ancestors.push(name);
                current = parent_namespace(name);
            }
            ancestors.reverse();

            for name in ancestors {
                parts.push(format!(
                    "<a href=\"{root}{}\">{}</a>",
                    namespace_url(name),
                    escape_html(name)
                ));
            }
        }

        format!("<div class=\"rustdoc-breadcrumbs\">{}</div>", parts.join("::<wbr>"))
    }

    // ---------- landing, namespaces, all items ----------

    fn landing_page(&self) -> String {
        let root = "";
        let version = escape_html(&self.model.version);
        let type_count = self.model.types.len();
        let member_count: usize =
            self.model.types.iter().map(|type_entry| type_entry.members.len()).sum();

        let mut main_html = format!(
            "<div class=\"main-heading\"><h1>{SITE_TITLE} <span>{version}</span></h1><rustdoc-toolbar></rustdoc-toolbar></div>"
        );
        let _ = write!(
            main_html,
            "<details class=\"toggle top-doc\" open><summary class=\"hideme\"><span>Expand description</span></summary><div class=\"docblock\"><p>Scripting API reference for Unity {version}: {} namespaces, {type_count} types and {member_count} members. Browse by namespace below, open the <a href=\"all.html\">list of all items</a>, or search with the search button above (or press <kbd>S</kbd> or <kbd>/</kbd>).</p></div></details>",
            self.model.namespaces.len()
        );
        main_html.push_str("<h2 id=\"namespaces\" class=\"section-header\">Namespaces<a href=\"#namespaces\" class=\"anchor\">§</a></h2><dl class=\"item-table\">");

        let mut namespaces: Vec<&NamespaceEntry> = self.model.namespaces.values().collect();
        namespaces.sort_by_key(|namespace| namespace.name.to_lowercase());

        let mut sidebar_html = String::from(
            "<h2 class=\"location\"><a href=\"#\">Unity</a></h2><h3><a href=\"#namespaces\">Namespaces</a></h3><ul class=\"block mod\">",
        );
        for namespace in namespaces {
            let label = namespace_label(&namespace.name);
            main_html.push_str(&self.namespace_row(namespace, root, label));
            let _ = write!(
                sidebar_html,
                "<li><a href=\"{}\">{}</a></li>",
                namespace.url,
                escape_html(label)
            );
        }
        sidebar_html.push_str("</ul>");
        main_html.push_str("</dl><p><a href=\"all.html\">List of all items</a></p>");

        self.page(&PageParts {
            title: &format!("{SITE_TITLE} {}", self.model.version),
            description: "Unity scripting API reference",
            root,
            body_class: "mod",
            sidebar_html: &sidebar_html,
            main_html: &main_html,
        })
    }

    fn namespace_page(&self, namespace: &NamespaceEntry) -> String {
        let root = root_for(&namespace.url);
        let label = namespace_label(&namespace.name);

        let mut main_html = format!(
            "<div class=\"main-heading\">{}<h1>Namespace <span>{}</span></h1><rustdoc-toolbar></rustdoc-toolbar></div>",
            Self::breadcrumbs(parent_namespace(&namespace.name).unwrap_or(""), &root),
            escape_html(label)
        );
        let mut sidebar_html = String::new();

        if !namespace.children.is_empty() {
            let (children_table, children_sidebar) = self.child_namespaces(namespace, &root);
            main_html.push_str(&children_table);
            sidebar_html.push_str(&children_sidebar);
        }

        for kind in TypeKind::ALL {
            let mut types: Vec<&TypeEntry> = namespace
                .types
                .iter()
                .map(|index| &self.model.types[*index])
                .filter(|type_entry| type_entry.kind == kind)
                .collect();
            if types.is_empty() {
                continue;
            }
            types.sort_by_key(|type_entry| type_entry.name.to_lowercase());

            let section_id = kind.section_id();
            let _ = write!(
                main_html,
                "<h2 id=\"{section_id}\" class=\"section-header\">{}<a href=\"#{section_id}\" class=\"anchor\">§</a></h2><dl class=\"item-table\">",
                kind.plural()
            );
            let _ = write!(
                sidebar_html,
                "<h3><a href=\"#{section_id}\">{}</a></h3><ul class=\"block {}\">",
                kind.plural(),
                kind.rustdoc_class()
            );

            for type_entry in &types {
                let _ = write!(
                    sidebar_html,
                    "<li><a href=\"{root}{}\">{}</a></li>",
                    type_entry.url,
                    escape_html(&type_entry.name)
                );
            }
            sidebar_html.push_str("</ul>");

            for type_entry in types {
                let _ = write!(
                    main_html,
                    "<dt><a class=\"{}\" href=\"{root}{}\">{}</a></dt><dd>{}</dd>",
                    kind.rustdoc_class(),
                    type_entry.url,
                    escape_html(&type_entry.name),
                    escape_html(&first_sentence(&type_entry.summary))
                );
            }
            main_html.push_str("</dl>");
        }

        let sidebar_html = format!(
            "<h2 class=\"location\"><a href=\"#\">{}</a></h2>{sidebar_html}",
            escape_html(label)
        );

        self.page(&PageParts {
            title: &format!("{label} - {SITE_TITLE}"),
            description: "",
            root: &root,
            body_class: "mod",
            sidebar_html: &sidebar_html,
            main_html: &main_html,
        })
    }

    /// The "Namespaces" table of a namespace page and its sidebar list.
    fn child_namespaces(&self, namespace: &NamespaceEntry, root: &str) -> (String, String) {
        let mut table = String::from(
            "<h2 id=\"namespaces\" class=\"section-header\">Namespaces<a href=\"#namespaces\" class=\"anchor\">§</a></h2><dl class=\"item-table\">",
        );
        let mut sidebar_items = String::new();

        for child_name in &namespace.children {
            let Some(child) = self.model.namespaces.get(child_name) else {
                continue;
            };
            let short_name =
                child_name.strip_prefix(&format!("{}.", namespace.name)).unwrap_or(child_name);

            table.push_str(&self.namespace_row(child, root, short_name));
            let _ = write!(
                sidebar_items,
                "<li><a href=\"{root}{}\">{}</a></li>",
                child.url,
                escape_html(short_name)
            );
        }
        table.push_str("</dl>");

        let sidebar = format!(
            "<h3><a href=\"#namespaces\">Namespaces</a></h3><ul class=\"block mod\">{sidebar_items}</ul>"
        );

        (table, sidebar)
    }

    /// One row of a namespace table: link plus a count summary (Unity has no
    /// namespace descriptions, so only counts are shown, never invented prose).
    fn namespace_row(&self, namespace: &NamespaceEntry, root: &str, label: &str) -> String {
        let mut counts = Vec::new();

        for kind in TypeKind::ALL {
            let count = namespace
                .types
                .iter()
                .filter(|index| self.model.types[**index].kind == kind)
                .count();

            if count == 1 {
                counts.push(format!("1 {}", kind.title().to_lowercase()));
            } else if count > 1 {
                counts.push(format!("{count} {}", kind.plural().to_lowercase()));
            }
        }

        format!(
            "<dt><a class=\"mod\" href=\"{root}{}\">{}</a></dt><dd>{}</dd>",
            namespace.url,
            escape_html(label),
            counts.join(", ")
        )
    }

    fn all_items_page(&self) -> String {
        let root = "";
        let mut main_html = String::from(
            "<div class=\"main-heading\"><h1>List of all items</h1><rustdoc-toolbar></rustdoc-toolbar></div>",
        );

        for kind in TypeKind::ALL {
            let mut types: Vec<&TypeEntry> =
                self.model.types.iter().filter(|type_entry| type_entry.kind == kind).collect();
            types.sort_by_key(|type_entry| {
                (type_entry.namespace.to_lowercase(), type_entry.name.to_lowercase())
            });

            let _ = write!(
                main_html,
                "<h3 id=\"{}\">{}</h3><ul class=\"all-items\">",
                kind.section_id(),
                kind.plural()
            );
            for type_entry in types {
                let qualified_name = if type_entry.namespace.is_empty() {
                    type_entry.name.clone()
                } else {
                    format!("{}.{}", type_entry.namespace, type_entry.name)
                };
                let _ = write!(
                    main_html,
                    "<li><a class=\"{}\" href=\"{}\">{}</a></li>",
                    kind.rustdoc_class(),
                    type_entry.url,
                    escape_html(&qualified_name)
                );
            }
            main_html.push_str("</ul>");
        }

        self.page(&PageParts {
            title: &format!("All items - {SITE_TITLE}"),
            description: "",
            root,
            body_class: "mod",
            sidebar_html: "<h2 class=\"location\"><a href=\"#\">All items</a></h2>",
            main_html: &main_html,
        })
    }

    // ---------- type pages ----------

    fn type_page(&self, type_entry: &TypeEntry) -> Option<String> {
        let root = root_for(&type_entry.url);
        let page_bytes =
            std::fs::read(self.source.script_reference.join(format!("{}.html", type_entry.stem)))
                .ok()?;
        let page_html = String::from_utf8_lossy(&page_bytes).to_string();
        let document = Html::parse_document(&page_html);
        let page_content = unity_html::content_root(&document)?;
        let context = self.page_context(&root);

        let header = Self::type_header(page_content, &context);
        let declaration = Self::type_declaration(type_entry, &header.base_type_html);
        let top_docs_html = blocks_html(&Self::top_doc_blocks(page_content), &context);
        let example_pool = self.example_pool(type_entry, page_content);

        let mut main_html = format!(
            "<div class=\"main-heading\">{}<h1>{} <span class=\"{}\">{}</span></h1><rustdoc-toolbar></rustdoc-toolbar><span class=\"sub-heading\"><a class=\"src\" href=\"{}\">View original</a></span></div>",
            Self::breadcrumbs(&type_entry.namespace, &root),
            type_entry.kind.title(),
            type_entry.kind.rustdoc_class(),
            escape_html(&type_entry.name),
            original_url(&self.model.version, &type_entry.stem)
        );
        let _ = write!(
            main_html,
            "<pre class=\"rust item-decl\"><code>{declaration}</code></pre>{}",
            header.metadata_html
        );
        let _ = write!(
            main_html,
            "<details class=\"toggle top-doc\" open><summary class=\"hideme\"><span>Expand description</span></summary><div class=\"docblock\">{top_docs_html}</div></details>"
        );

        let mut sidebar_html = format!(
            "<h2 class=\"location\"><a href=\"#\">{}</a></h2>",
            escape_html(&type_entry.name)
        );

        for section in Section::ALL {
            let members: Vec<&MemberEntry> =
                type_entry.members.iter().filter(|member| member.section == section).collect();
            if members.is_empty() {
                continue;
            }

            let _ = write!(
                main_html,
                "<h2 id=\"{id}\" class=\"section-header\">{title}<a href=\"#{id}\" class=\"anchor\">§</a></h2><div class=\"impl-items\">",
                id = section.id(),
                title = section.title()
            );
            let _ = write!(
                sidebar_html,
                "<h3><a href=\"#{}\">{}</a></h3><ul class=\"block {}\">",
                section.id(),
                section.title(),
                section.css_class()
            );

            for member in members {
                main_html.push_str(&self.member_html(type_entry, member, &context, &example_pool));
                let _ = write!(
                    sidebar_html,
                    "<li><a href=\"#{}\">{}</a></li>",
                    member.anchor,
                    escape_html(&member.name)
                );
            }

            main_html.push_str("</div>");
            sidebar_html.push_str("</ul>");
        }

        Some(self.page(&PageParts {
            title: &format!(
                "{} in {} - {SITE_TITLE}",
                type_entry.name,
                namespace_label(&type_entry.namespace)
            ),
            description: &first_sentence(&type_entry.summary),
            root: &root,
            body_class: type_entry.kind.slug(),
            sidebar_html: &sidebar_html,
            main_html: &main_html,
        }))
    }

    /// Metadata lines under the title ("Inherits from: ...") and the base type's link.
    fn type_header(page_content: ElementRef, context: &PageContext) -> TypeHeader {
        let mut header = TypeHeader {
            metadata_html: String::new(),
            base_type_html: String::new(),
        };
        let Some(header_block) = unity_html::header_block(page_content) else {
            return header;
        };

        for line in header_block.select(&META_SELECTOR) {
            let text = text_of(line);
            let is_kind_label = text == "/"
                || text.starts_with("class in")
                || text.starts_with("struct in")
                || text.starts_with("interface in")
                || text == "enumeration"
                || text.starts_with("enumeration in");
            if is_kind_label {
                continue;
            }

            let mut line_html = String::new();
            children_html(line, context, &mut line_html);
            let line_html = line_html.replace(':', ": ");

            if text.starts_with("Inherits from") {
                header.base_type_html = line_html.replace("Inherits from: ", "").trim().to_string();
            }
            let _ = write!(header.metadata_html, "<p class=\"unity-meta\">{line_html}</p>");
        }

        header
    }

    /// The declaration line: kind, name and, when documented, the base type.
    fn type_declaration(type_entry: &TypeEntry, base_type_html: &str) -> String {
        let keyword = match type_entry.kind {
            TypeKind::Class => "class",
            TypeKind::Struct => "struct",
            TypeKind::Interface => "interface",
            TypeKind::Enum => "enum",
        };
        let base_clause = if base_type_html.is_empty() {
            String::new()
        } else {
            format!(" : {base_type_html}")
        };

        format!("public {keyword} {}{base_clause}", escape_html(&type_entry.name))
    }

    /// Subsections before the first member table: the type's own description and remarks.
    fn top_doc_blocks(page_content: ElementRef) -> Vec<ElementRef> {
        let mut blocks = Vec::new();

        for subsection in page_content.children().filter_map(ElementRef::wrap).skip(1) {
            if !has_class(subsection, "subsection") {
                continue;
            }

            let heading = children_named(subsection, "h3").first().map(|heading| text_of(*heading));
            let has_member_table =
                children_named(subsection, "table").iter().any(|table| has_class(*table, "list"));

            if has_member_table && heading.as_deref() != Some("Description") {
                break;
            }
            if heading.as_deref() == Some("Inherited Members") {
                break;
            }
            blocks.push(subsection);
        }

        blocks
    }

    /// Official examples from this type's own page and all its member pages: context that an
    /// overload without an example can reuse or adapt (see `examples::context_donors`).
    fn example_pool(
        &self,
        type_entry: &TypeEntry,
        page_content: ElementRef,
    ) -> Vec<examples::PoolEntry> {
        let mut pool: Vec<examples::PoolEntry> = page_content
            .select(&EXAMPLE_SELECTOR)
            .map(code_text)
            .filter(|code| !code.is_empty())
            .map(|code| examples::PoolEntry {
                code,
                source: type_entry.stem.clone(),
            })
            .collect();

        let mut seen_stems = HashSet::new();
        for member in &type_entry.members {
            if !seen_stems.insert(member.stem.as_str()) {
                continue;
            }
            let Ok(page_bytes) =
                std::fs::read(self.source.script_reference.join(format!("{}.html", member.stem)))
            else {
                continue;
            };

            let page_html = String::from_utf8_lossy(&page_bytes);
            pool.extend(examples::extract_example_codes(&page_html).into_iter().map(|code| {
                examples::PoolEntry {
                    code,
                    source: member.stem.clone(),
                }
            }));
        }

        pool
    }

    // ---------- members ----------

    /// One member: an entry per overload, each with its declarations, docs and example.
    fn member_html(
        &self,
        type_entry: &TypeEntry,
        member: &MemberEntry,
        context: &PageContext,
        example_pool: &[examples::PoolEntry],
    ) -> String {
        let page_bytes =
            std::fs::read(self.source.script_reference.join(format!("{}.html", member.stem))).ok();
        let page_html = page_bytes.map(|bytes| String::from_utf8_lossy(&bytes).to_string());
        let document = page_html.as_deref().map(Html::parse_document);
        let page_content = document.as_ref().and_then(unity_html::content_root);

        let Some(page_content) = page_content else {
            self.failed_members.fetch_add(1, Ordering::Relaxed);
            return Self::member_without_page(member);
        };

        let overloads = unity_html::overloads(page_content);
        let infos = Self::overload_infos(&overloads);
        let scope = MemberScope {
            type_entry,
            member,
            context,
            example_pool,
            infos: &infos,
        };
        let overload_count = overloads.len().max(1);

        (0..overload_count)
            .map(|index| {
                let blocks: &[ElementRef] = overloads.get(index).map_or(&[], Vec::as_slice);

                self.overload_entry(&scope, blocks, (index, overload_count))
            })
            .collect()
    }
    /// Fallback entry for a member whose own page could not be read: just its table row.
    fn member_without_page(member: &MemberEntry) -> String {
        format!(
            "<details class=\"toggle method-toggle\" open><summary><section id=\"{anchor}\" class=\"{css}\"><h4 class=\"code-header\"><a href=\"#{anchor}\" class=\"fn\">{name}</a></h4></section></summary><div class=\"docblock\"><p>{description}</p></div></details>",
            anchor = member.anchor,
            css = member.section.css_class(),
            name = escape_html(&member.name),
            description = escape_html(&member.description)
        )
    }

    fn overload_infos(overloads: &[Vec<ElementRef>]) -> Vec<OverloadInfo> {
        overloads
            .iter()
            .map(|blocks| OverloadInfo {
                signature: blocks
                    .iter()
                    .flat_map(|block| signature_blocks_of(*block))
                    .map(signature_text)
                    .find(|text| !text.is_empty()),
                example_codes: blocks
                    .iter()
                    .flat_map(|block| block.select(&EXAMPLE_SELECTOR))
                    .map(code_text)
                    .collect(),
            })
            .collect()
    }

    /// One overload as a collapsible entry. Entries stay direct children of `.impl-items` so
    /// rustdoc's indent and arrow rules (`.impl-items > details.toggle > summary::before`)
    /// apply unchanged.
    fn overload_entry(
        &self,
        scope: &MemberScope,
        blocks: &[ElementRef],
        position: (usize, usize),
    ) -> String {
        let (index, overload_count) = position;
        let member = scope.member;

        let mut declarations = Vec::new();
        let mut first_signature = None;
        for block in blocks {
            for signature_block in signature_blocks_of(*block) {
                let html = signature_html(signature_block, scope.context);
                if !html.is_empty() {
                    declarations.push(html);
                    first_signature.get_or_insert_with(|| signature_text(signature_block));
                }
            }
        }

        let mut docs_html = blocks_html(blocks, scope.context);
        let has_own_example =
            blocks.iter().any(|block| block.select(&EXAMPLE_SELECTOR).next().is_some());
        if !has_own_example
            && let Some(signature) = &first_signature
            && let Some(shown) = self.example_for(scope, index, signature)
        {
            docs_html.push_str(&shown.block_html);
            self.example_counts.record(shown.kind);
        }

        let id = if index == 0 {
            member.anchor.clone()
        } else {
            format!("{}-overload-{index}", member.anchor)
        };
        let header = if declarations.is_empty() {
            format!("<a href=\"#{id}\" class=\"fn\">{}</a>", escape_html(&member.name))
        } else {
            declarations.join("<br>")
        };
        let original_link = if index == 0 {
            format!(
                "<a class=\"src rightside\" href=\"{}\">Original</a>",
                original_url(&self.model.version, &member.stem)
            )
        } else {
            String::new()
        };
        let overload_label = if overload_count > 1 {
            format!(
                "<span class=\"overload-label\">Overload {} of {overload_count}</span>",
                index + 1
            )
        } else {
            String::new()
        };
        let extra_classes = match (overload_count > 1, index) {
            (false, _) => "",
            (true, 0) => " overload",
            (true, _) => " overload overload-next",
        };
        let section_class = if member.section == Section::Variants {
            "variant"
        } else {
            member.section.css_class()
        };

        format!(
            "<details class=\"toggle method-toggle{extra_classes}\" open><summary><section id=\"{id}\" class=\"{section_class}\">{original_link}<a href=\"#{id}\" class=\"anchor\">§</a>{overload_label}<h4 class=\"code-header\">{header}</h4></section></summary><div class=\"docblock\">{docs_html}</div></details>"
        )
    }

    /// The example for an overload that has none of its own, in this order:
    /// 1. an official example elsewhere in the type that calls exactly this overload;
    /// 2. the same logic as a sibling overload's example, with this overload's arguments;
    /// 3. one built from the declaration alone.
    fn example_for(
        &self,
        scope: &MemberScope,
        index: usize,
        signature: &str,
    ) -> Option<ShownExample> {
        let type_entry = scope.type_entry;
        let section = scope.member.section;
        let sibling_signatures: Vec<String> =
            scope.infos.iter().filter_map(|info| info.signature.clone()).collect();

        if let Some(entry) = examples::exact_example(
            &sibling_signatures,
            signature,
            type_entry,
            &scope.member.stem,
            scope.example_pool,
        ) {
            return Some(ShownExample {
                block_html: official_block(&entry.code, &entry.source, scope.context),
                kind: ExampleKind::Official,
            });
        }

        let donors = Self::example_donors(
            type_entry,
            scope.infos,
            index,
            signature,
            &sibling_signatures,
            scope.example_pool,
        );
        if let Some(code) =
            examples::adapt_example(self.model, type_entry, section, signature, &donors)
        {
            return Some(ShownExample {
                block_html: generated_block(
                    &code,
                    "Example adapted by unitydoc from another overload's example; only the arguments were changed to fit this signature.",
                ),
                kind: ExampleKind::Adapted,
            });
        }

        examples::member_example(self.model, type_entry, section, signature).map(|code| {
            ShownExample {
                block_html: generated_block(
                    &code,
                    "Example generated by unitydoc from the declaration; no official example exists.",
                ),
                kind: ExampleKind::Generated,
            }
        })
    }
    /// Official examples to adapt, as `(signature, example code)` pairs: sibling overloads'
    /// own examples (nearest first), then examples from elsewhere in the type.
    fn example_donors(
        type_entry: &TypeEntry,
        infos: &[OverloadInfo],
        index: usize,
        signature: &str,
        sibling_signatures: &[String],
        example_pool: &[examples::PoolEntry],
    ) -> Vec<(String, Vec<String>)> {
        let mut siblings: Vec<(usize, (String, Vec<String>))> = infos
            .iter()
            .enumerate()
            .filter(|(other, info)| {
                *other != index && info.signature.is_some() && !info.example_codes.is_empty()
            })
            .map(|(other, info)| {
                (
                    other.abs_diff(index),
                    (info.signature.clone().unwrap_or_default(), info.example_codes.clone()),
                )
            })
            .collect();
        siblings.sort_by_key(|(distance, _)| *distance);

        let mut donors: Vec<(String, Vec<String>)> =
            siblings.into_iter().map(|(_, donor)| donor).collect();
        donors.extend(examples::context_donors(
            sibling_signatures,
            signature,
            type_entry,
            example_pool,
        ));

        donors
    }

    // ---------- search index ----------

    fn search_index(&self) -> String {
        let mut index = SearchIndex::default();

        for namespace in self.model.namespaces.values() {
            index.add(
                0,
                &namespace.name,
                namespace.name.rsplit('.').next().unwrap_or(""),
                &namespace.url,
                "",
            );
        }

        for type_entry in &self.model.types {
            index.add(
                type_entry.kind.search_code(),
                &type_entry.namespace,
                &type_entry.name,
                &type_entry.url,
                &type_entry.summary,
            );

            for member in &type_entry.members {
                index.add(
                    member.section.search_code(),
                    &type_entry.namespace,
                    &format!("{}.{}", type_entry.name, member.name),
                    &format!("{}#{}", type_entry.url, member.anchor),
                    &member.description,
                );
            }
        }

        index.finish()
    }
}

/// Compact search rows `[kind, namespaceIndex, name, url, description]`; namespaces stored once.
#[derive(Default)]
struct SearchIndex {
    namespaces: Vec<String>,
    namespace_indexes: HashMap<String, usize>,
    rows: String,
}

impl SearchIndex {
    fn add(&mut self, kind: u8, namespace: &str, name: &str, url: &str, description: &str) {
        let namespace_index = if let Some(index) = self.namespace_indexes.get(namespace) {
            *index
        } else {
            self.namespaces.push(namespace.to_string());
            let index = self.namespaces.len() - 1;
            self.namespace_indexes.insert(namespace.to_string(), index);
            index
        };

        if !self.rows.is_empty() {
            self.rows.push(',');
        }
        let _ = write!(
            self.rows,
            "[{kind},{namespace_index},{},{},{}]",
            json_string(name),
            json_string(url),
            json_string(&first_sentence(description))
        );
    }

    fn finish(self) -> String {
        let namespaces: Vec<String> =
            self.namespaces.iter().map(|namespace| json_string(namespace)).collect();

        format!(
            "window.UNITYDOC_INDEX={{\"ns\":[{}],\"rows\":[{}]}};",
            namespaces.join(","),
            self.rows
        )
    }
}

/// First sentence of plain text, capped for tables and search.
pub fn first_sentence(text: &str) -> String {
    const MAX_CHARACTERS: usize = 200;

    let text = text.trim();
    let end = text
        .char_indices()
        .find(|(position, character)| {
            *character == '.' && text[*position + 1..].starts_with(char::is_whitespace)
        })
        .map_or(text.len(), |(position, _)| position + 1);
    let sentence = &text[..end];

    if sentence.chars().count() > MAX_CHARACTERS {
        let cut: String = sentence.chars().take(MAX_CHARACTERS).collect();
        format!("{cut}…")
    } else {
        sentence.to_string()
    }
}

/// JSON string literal.
fn json_string(text: &str) -> String {
    let mut literal = String::with_capacity(text.len() + 2);
    literal.push('"');

    for character in text.chars() {
        match character {
            '"' => literal.push_str("\\\""),
            '\\' => literal.push_str("\\\\"),
            '\n' => literal.push_str("\\n"),
            '\r' => {}
            '\t' => literal.push(' '),
            '<' => literal.push_str("\\u003c"),
            control if (control as u32) < 0x20 => {}
            other => literal.push(other),
        }
    }

    literal.push('"');
    literal
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_prefix() {
        assert_eq!(root_for("index.html"), "");
        assert_eq!(root_for("UnityEngine/index.html"), "../");
        assert_eq!(root_for("UnityEngine/UI/class.X.html"), "../../");
    }

    #[test]
    fn sentences() {
        assert_eq!(first_sentence("One two. Three."), "One two.");
        assert_eq!(first_sentence("No stop"), "No stop");
        assert_eq!(first_sentence("v1.5 is fine. Next"), "v1.5 is fine.");
    }

    #[test]
    fn json_escapes() {
        assert_eq!(json_string("a\"b</"), "\"a\\\"b\\u003c/\"");
    }
}
