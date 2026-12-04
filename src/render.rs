//! Pass 2: writes every page in rustdoc's DOM so rustdoc's own CSS and JS give
//! themes, settings, sidebar and collapsing for free.
//!
//! Pages: landing, namespace pages, type pages (members inline, each overload its own
//! entry), `all.html`, plus the search index. This module prepares the data; the markup
//! itself is Leptos views in `views`. Rustdoc's own search UI is kept; only its backend is
//! replaced by a small script (`static/unitydoc-search.js`).

use crate::assets::Assets;
use crate::docs::{
    Highlighter, PageContext, blocks_html, children_html, code_text, escape_html, obsolete_message,
    signature_blocks_of, signature_html, signature_text,
};
use crate::examples;
use crate::images::Images;
use crate::kind::{Section, TypeKind};
use crate::model::{
    MemberEntry, Model, NamespaceEntry, TypeEntry, namespace_folder, namespace_url,
    parent_namespace,
};
use crate::source::Source;
use crate::unity_html::{self, children_named, has_class, text_of};
use crate::views::{
    self, Crumb, ItemRow, ListLink, ModuleNav, OverloadEntry, Shell, SidebarList, breadcrumbs,
    description_toggle, item_table, link_list, main_heading, section_header,
};
use leptos::prelude::*;
use rayon::prelude::*;
use scraper::{ElementRef, Html, Selector};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex};

const STYLESHEET: &str = include_str!("../static/unitydoc.css");
const SEARCH_SCRIPT: &str = include_str!("../static/unitydoc-search.js");
const PAGE_SCRIPT: &str = include_str!("../static/unitydoc.js");

/// rustdoc waits for its stringdex library before loading the search script; this stub
/// just runs the queued callbacks.
const STRINGDEX_STUB: &str = "(function(){var queued=window.StringdexOnload||[];window.StringdexOnload={push:function(callback){callback();}};queued.forEach(function(callback){callback();});})();";

pub const SITE_TITLE: &str = "Unity Scripting API";

/// Attribution shown at the bottom of every page (`{root}` is the prefix back to the site root).
const FOOTER_HTML: &str = r#"<p>Content &copy; Unity Technologies, licensed <a href="https://creativecommons.org/licenses/by-nc-nd/4.0/">CC BY-NC-ND 4.0</a>; code snippets under the <a href="{root}UNITY-COMPANION-LICENSE.txt">Unity Companion License v1.4</a>. Unofficial rustdoc-style site, not affiliated with Unity Technologies. Text is shown unchanged; use only while authoring Unity content. See <a href="https://unity.com/legal/docs-terms">Unity Documentation Terms of Use</a>.</p>"#;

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
    sidebar: AnyView,
    main: AnyView,
    module_nav: Option<ModuleNav>,
}

/// What a type page's header says besides its name: metadata lines and the base type.
struct TypeHeader {
    metadata_html: Vec<String>,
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

/// Highlighted HTML for a piece of example code.
fn highlight(code: &str) -> String {
    let mut highlighted = String::new();
    Highlighter::default().feed(code.trim(), &mut highlighted);

    highlighted
}

/// An official example from another page of the same type, shown as written and credited to
/// the page it comes from (it is Unity's text, not generated).
fn official_block(code: &str, source_stem: &str, context: &PageContext) -> String {
    let source_link = context
        .model
        .links
        .get(source_stem)
        .map(|link| (link.class.to_string(), format!("{}{}", context.root, link.url)));

    views::official_example(highlight(code), source_stem.to_string(), source_link)
}

/// The links of the breadcrumb trail for a namespace: the site, then each ancestor.
fn breadcrumb_trail(namespace: &str, root: &str) -> Vec<Crumb> {
    let mut trail = vec![Crumb {
        href: format!("{root}index.html"),
        label: SITE_TITLE.to_string(),
    }];

    if !namespace.is_empty() {
        let mut ancestors = Vec::new();
        let mut current = Some(namespace);

        while let Some(name) = current {
            ancestors.push(name);
            current = parent_namespace(name);
        }
        ancestors.reverse();

        for name in ancestors {
            trail.push(Crumb {
                href: format!("{root}{}", namespace_url(name)),
                label: name.to_string(),
            });
        }
    }

    trail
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
        // `data-search-js` and `data-stringdex-js` in `views::document`, and
        // static/unitydoc-search.js.
        self.write("static.files/unitydoc-search.js", SEARCH_SCRIPT);
        self.write("static.files/unitydoc-stringdex.js", STRINGDEX_STUB);
        self.write("search.index/root.js", &self.search_index());
        self.write("static.files/unitydoc.js", PAGE_SCRIPT);

        self.write("unitydoc.css", STYLESHEET);
        self.write("index.html", &self.landing_page());
        self.write("all.html", &self.all_items_page());

        for namespace in self.model.namespaces.values() {
            self.write(&namespace.url, &self.namespace_page(namespace));
            if !namespace.types.is_empty() {
                self.write(
                    &format!("{}/unitydoc-items.js", namespace_folder(&namespace.name)),
                    &self.namespace_items(namespace),
                );
            }
        }

        self.model.types.par_iter().for_each(|type_entry| match self.type_page(type_entry) {
            Some(html) => self.write(&type_entry.url, &html),
            None => {
                self.failed_pages.fetch_add(1, Ordering::Relaxed);
            }
        });
    }

    // ---------- page shell ----------

    fn page(&self, parts: PageParts) -> String {
        views::document(
            &Shell {
                title: parts.title,
                description: parts.description,
                root: parts.root,
                body_class: parts.body_class,
                site_title: SITE_TITLE,
                version: &self.model.version,
                assets: self.assets,
                footer_html: &FOOTER_HTML.replace("{root}", parts.root),
                module_nav: parts.module_nav,
            },
            parts.sidebar,
            parts.main,
        )
    }

    // ---------- landing, namespaces, all items ----------

    fn landing_page(&self) -> String {
        let root = "";
        let version = self.model.version.clone();
        let type_count = self.model.types.len();
        let member_count: usize =
            self.model.types.iter().map(|type_entry| type_entry.members.len()).sum();

        let description_html = format!(
            "<p>Scripting API reference for Unity {}: {} namespaces, {type_count} types and {member_count} members. Browse by namespace below, open the <a href=\"all.html\">list of all items</a>, or search with the search button above (or press <kbd>S</kbd> or <kbd>/</kbd>).</p>",
            escape_html(&version),
            self.model.namespaces.len()
        );

        let mut namespaces: Vec<&NamespaceEntry> = self.model.namespaces.values().collect();
        namespaces.sort_by_key(|namespace| namespace.name.to_lowercase());

        let rows: Vec<ItemRow> = namespaces
            .iter()
            .map(|namespace| self.namespace_row(namespace, root, namespace_label(&namespace.name)))
            .collect();
        let links: Vec<(String, String)> = namespaces
            .iter()
            .map(|namespace| (namespace.url.clone(), namespace_label(&namespace.name).to_string()))
            .collect();

        let title = view! { {SITE_TITLE} " " <span>{version.clone()}</span> }.into_any();
        let main = view! {
            {main_heading(None, title, None)}
            {description_toggle(description_html)}
            {section_header("namespaces".into(), "Namespaces".into())}
            {item_table(rows)}
            <p>
                <a href="all.html">"List of all items"</a>
            </p>
        }
        .into_any();

        self.page(PageParts {
            module_nav: None,
            title: &format!("{SITE_TITLE} {}", self.model.version),
            description: "Unity scripting API reference",
            root,
            body_class: "mod",
            sidebar: views::sidebar(
                "Unity".into(),
                vec![SidebarList {
                    href: "#namespaces".into(),
                    title: "Namespaces".into(),
                    class: "mod".into(),
                    links,
                }],
            ),
            main,
        })
    }

    fn namespace_page(&self, namespace: &NamespaceEntry) -> String {
        let root = root_for(&namespace.url);
        let label = namespace_label(&namespace.name);

        let trail = breadcrumb_trail(parent_namespace(&namespace.name).unwrap_or(""), &root);
        let title = view! { "Namespace " <span>{label.to_string()}</span> }.into_any();
        let mut main: Vec<AnyView> = vec![main_heading(Some(breadcrumbs(trail)), title, None)];
        let mut lists: Vec<SidebarList> = Vec::new();

        if !namespace.children.is_empty() {
            let (table, list) = self.child_namespaces(namespace, &root);
            main.push(section_header("namespaces".into(), "Namespaces".into()));
            main.push(table);
            lists.push(list);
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

            lists.push(SidebarList {
                href: format!("#{}", kind.section_id()),
                title: kind.plural().to_string(),
                class: kind.rustdoc_class().to_string(),
                links: types
                    .iter()
                    .map(|type_entry| {
                        (format!("{root}{}", type_entry.url), type_entry.name.clone())
                    })
                    .collect(),
            });

            main.push(section_header(kind.section_id().into(), kind.plural().into()));
            main.push(item_table(
                types
                    .into_iter()
                    .map(|type_entry| ItemRow {
                        class: kind.rustdoc_class().to_string(),
                        href: format!("{root}{}", type_entry.url),
                        name: type_entry.name.clone(),
                        description: first_sentence(&type_entry.summary),
                    })
                    .collect(),
            ));
        }

        self.page(PageParts {
            module_nav: None,
            title: &format!("{label} - {SITE_TITLE}"),
            description: "",
            root: &root,
            body_class: "mod",
            sidebar: views::sidebar(label.to_string(), lists),
            main: view! { {main} }.into_any(),
        })
    }

    /// The "Namespaces" table of a namespace page and its sidebar list.
    fn child_namespaces(&self, namespace: &NamespaceEntry, root: &str) -> (AnyView, SidebarList) {
        let mut rows = Vec::new();
        let mut links = Vec::new();

        for child_name in &namespace.children {
            let Some(child) = self.model.namespaces.get(child_name) else {
                continue;
            };
            let short_name =
                child_name.strip_prefix(&format!("{}.", namespace.name)).unwrap_or(child_name);

            rows.push(self.namespace_row(child, root, short_name));
            links.push((format!("{root}{}", child.url), short_name.to_string()));
        }

        let list = SidebarList {
            href: "#namespaces".into(),
            title: "Namespaces".into(),
            class: "mod".into(),
            links,
        };

        (item_table(rows), list)
    }

    /// One row of a namespace table: link plus a count summary (Unity has no
    /// namespace descriptions, so only counts are shown, never invented prose).
    fn namespace_row(&self, namespace: &NamespaceEntry, root: &str, label: &str) -> ItemRow {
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

        ItemRow {
            class: "mod".into(),
            href: format!("{root}{}", namespace.url),
            name: label.to_string(),
            description: counts.join(", "),
        }
    }

    fn all_items_page(&self) -> String {
        let root = "";
        let mut main: Vec<AnyView> = vec![main_heading(None, "List of all items".into_any(), None)];

        for kind in TypeKind::ALL {
            let mut types: Vec<&TypeEntry> =
                self.model.types.iter().filter(|type_entry| type_entry.kind == kind).collect();
            types.sort_by_key(|type_entry| {
                (type_entry.namespace.to_lowercase(), type_entry.name.to_lowercase())
            });

            let links = types
                .into_iter()
                .map(|type_entry| ListLink {
                    class: kind.rustdoc_class().to_string(),
                    href: type_entry.url.clone(),
                    label: if type_entry.namespace.is_empty() {
                        type_entry.name.clone()
                    } else {
                        format!("{}.{}", type_entry.namespace, type_entry.name)
                    },
                })
                .collect();

            main.push(link_list(kind.section_id().into(), kind.plural().into(), links));
        }

        self.page(PageParts {
            module_nav: None,
            title: &format!("All items - {SITE_TITLE}"),
            description: "",
            root,
            body_class: "mod",
            sidebar: views::sidebar("All items".into(), Vec::new()),
            main: view! { {main} }.into_any(),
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

        let title = view! {
            {type_entry.kind.title()} " "
            <span class=type_entry.kind.rustdoc_class()>{type_entry.name.clone()}</span>
        }
        .into_any();
        let trail = breadcrumb_trail(&type_entry.namespace, &root);
        let mut main: Vec<AnyView> = vec![
            main_heading(
                Some(breadcrumbs(trail)),
                title,
                Some(original_url(&self.model.version, &type_entry.stem)),
            ),
            views::declaration(declaration, header.metadata_html),
            description_toggle(top_docs_html),
        ];
        let mut lists: Vec<SidebarList> = Vec::new();

        for section in Section::ALL {
            let members: Vec<&MemberEntry> =
                type_entry.members.iter().filter(|member| member.section == section).collect();
            if members.is_empty() {
                continue;
            }

            let mut entries_html = String::new();
            for member in &members {
                entries_html.push_str(&self.member_html(
                    type_entry,
                    member,
                    &context,
                    &example_pool,
                ));
            }

            main.push(views::impl_items(section.id().into(), section.title().into(), entries_html));
            lists.push(SidebarList {
                href: format!("#{}", section.id()),
                title: section.title().to_string(),
                class: section.css_class().to_string(),
                links: members
                    .iter()
                    .map(|member| (format!("#{}", member.anchor), member.name.clone()))
                    .collect(),
            });
        }

        Some(self.page(PageParts {
            module_nav: Some(ModuleNav {
                items_src: "unitydoc-items.js".to_string(),
                current: type_entry.url.rsplit('/').next().unwrap_or_default().to_string(),
                namespace: namespace_label(&type_entry.namespace).to_string(),
            }),
            title: &format!(
                "{} in {} - {SITE_TITLE}",
                type_entry.name,
                namespace_label(&type_entry.namespace)
            ),
            description: &first_sentence(&type_entry.summary),
            root: &root,
            body_class: type_entry.kind.slug(),
            sidebar: views::sidebar(type_entry.name.clone(), lists),
            main: view! { {main} }.into_any(),
        }))
    }

    /// Metadata lines under the title ("Inherits from: ...") and the base type's link.
    fn type_header(page_content: ElementRef, context: &PageContext) -> TypeHeader {
        let mut header = TypeHeader {
            metadata_html: Vec::new(),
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
            header.metadata_html.push(line_html);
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

            return views::member_without_page(
                member.anchor.clone(),
                member.section.css_class().to_string(),
                member.name.clone(),
                member.description.clone(),
            );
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

    /// One overload as a collapsible entry.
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
        let mut obsolete = None;
        for block in blocks {
            for signature_block in signature_blocks_of(*block) {
                if obsolete.is_none() {
                    obsolete = obsolete_message(signature_block);
                }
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
        let header_html = if declarations.is_empty() {
            let mut link = String::new();
            let _ =
                write!(link, "<a href=\"#{id}\" class=\"fn\">{}</a>", escape_html(&member.name));
            link
        } else {
            declarations.join("<br>")
        };

        views::overload_entry(OverloadEntry {
            id,
            section_class: if member.section == Section::Variants {
                "variant".to_string()
            } else {
                member.section.css_class().to_string()
            },
            extra_classes: match (overload_count > 1, index) {
                (false, _) => "",
                (true, 0) => " overload",
                (true, _) => " overload overload-next",
            }
            .to_string(),
            original_href: (index == 0).then(|| original_url(&self.model.version, &member.stem)),
            label: (overload_count > 1)
                .then(|| format!("Overload {} of {overload_count}", index + 1)),
            header_html,
            docs_html,
            obsolete,
        })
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
                block_html: views::generated_example(
                    highlight(&code),
                    "Example adapted by unitydoc from another overload's example; only the arguments were changed to fit this signature.".to_string(),
                ),
                kind: ExampleKind::Adapted,
            });
        }

        examples::member_example(self.model, type_entry, section, signature).map(|code| {
            ShownExample {
                block_html: views::generated_example(
                    highlight(&code),
                    "Example generated by unitydoc from the declaration; no official example exists.".to_string(),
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

    /// `search.index/root.js`: rustdoc's `main.js` defines `window.rr_` and loads this file
    /// when search starts; it hands the index to `static/unitydoc-search.js`.
    /// Format: `{ns:[…], t:[[kind, nsIndex, name, url, description]],
    /// m:[[kind, typeIndex, name, anchor, description]]}`.
    fn search_index(&self) -> String {
        let mut index = SearchIndex::default();

        for namespace in self.model.namespaces.values() {
            index.register_namespace(&namespace.name);
        }
        for namespace in self.model.namespaces.values() {
            if !namespace.name.is_empty() {
                index.add_type(0, &namespace.name, &namespace.name, &namespace.url, "");
            }
        }

        for type_entry in &self.model.types {
            let type_index = index.add_type(
                type_entry.kind.search_code(),
                &type_entry.namespace,
                &type_entry.name,
                &type_entry.url,
                &type_entry.summary,
            );

            let mut seen = HashSet::new();
            for member in &type_entry.members {
                let code = member.section.search_code();
                if seen.insert((code, member.name.as_str())) {
                    index.add_member(
                        code,
                        type_index,
                        &member.name,
                        &member.anchor,
                        &member.description,
                    );
                }
            }
        }

        index.finish()
    }

    /// `unitydoc-items.js` of a namespace: its types by kind, `[name, file]`, for the sidebar
    /// of its type pages (see `static/unitydoc.js`).
    fn namespace_items(&self, namespace: &NamespaceEntry) -> String {
        let mut kinds = Vec::new();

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

            let entries: Vec<String> = types
                .iter()
                .map(|type_entry| {
                    format!(
                        "[{},{}]",
                        json_string(&type_entry.name),
                        json_string(type_entry.url.rsplit('/').next().unwrap_or_default())
                    )
                })
                .collect();
            kinds.push(format!("{}:[{}]", json_string(kind.slug()), entries.join(",")));
        }

        format!("window.UNITYDOC_ITEMS={{{}}};\n", kinds.join(","))
    }
}

/// The search index being built: namespaces stored once, types and members as compact rows.
#[derive(Default)]
struct SearchIndex {
    namespaces: Vec<String>,
    namespace_indexes: HashMap<String, usize>,
    type_rows: Vec<String>,
    member_rows: Vec<String>,
}

impl SearchIndex {
    /// The index of a namespace name, adding it on first use.
    fn register_namespace(&mut self, namespace: &str) -> usize {
        if let Some(index) = self.namespace_indexes.get(namespace) {
            return *index;
        }

        self.namespaces.push(namespace.to_string());
        let index = self.namespaces.len() - 1;
        self.namespace_indexes.insert(namespace.to_string(), index);

        index
    }

    /// Add a type (or a namespace, with kind 0) and return its row index.
    fn add_type(
        &mut self,
        kind: u8,
        namespace: &str,
        name: &str,
        url: &str,
        description: &str,
    ) -> usize {
        let namespace_index = self.register_namespace(namespace);
        self.type_rows.push(format!(
            "[{kind},{namespace_index},{},{},{}]",
            json_string(name),
            json_string(url),
            json_string(&first_sentence(description))
        ));

        self.type_rows.len() - 1
    }

    fn add_member(
        &mut self,
        kind: u8,
        type_index: usize,
        name: &str,
        anchor: &str,
        description: &str,
    ) {
        self.member_rows.push(format!(
            "[{kind},{type_index},{},{},{}]",
            json_string(name),
            json_string(anchor),
            json_string(&first_sentence(description))
        ));
    }

    fn finish(self) -> String {
        let namespaces: Vec<String> =
            self.namespaces.iter().map(|namespace| json_string(namespace)).collect();

        format!(
            "(window.rr_ || function (data) {{ window.searchIndex = data; }})({{\"ns\":[{}],\"t\":[{}],\"m\":[{}]}});\n",
            namespaces.join(","),
            self.type_rows.join(","),
            self.member_rows.join(",")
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

    #[test]
    fn breadcrumb_trail_walks_up_the_namespaces() {
        let trail = breadcrumb_trail("A.B", "../../");
        let labels: Vec<&str> = trail.iter().map(|crumb| crumb.label.as_str()).collect();

        assert_eq!(labels, [SITE_TITLE, "A", "A.B"]);
        assert_eq!(trail[1].href, "../../A/index.html");
    }
}
