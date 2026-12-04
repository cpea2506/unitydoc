//! Pass 2: writes every page in rustdoc's DOM so rustdoc's own CSS and JS give
//! themes, settings, sidebar and collapsing for free.
//!
//! Pages: landing, namespace pages, type pages (members inline, each overload its own
//! entry), `all.html`, plus the search index. This module prepares the data; the markup
//! itself is Leptos views in `views`. Rustdoc's own search UI is kept; only its backend is
//! replaced by the WebAssembly in `web/` (see `web_assets`).

mod members;
mod search;

use crate::assets::Assets;
use crate::docs::{PageContext, blocks_html, children_html, escape_html};
use crate::images::Images;
use crate::kind::{Section, TypeKind};
use crate::model::{
    MemberEntry, Model, NamespaceEntry, TypeEntry, namespace_folder, namespace_url,
    parent_namespace,
};
use crate::source::Source;
use crate::unity_html::{self, children_named, has_class, text_of};
use crate::views::{
    self, Crumb, ItemRow, ListLink, ModuleNav, Shell, SidebarList, breadcrumbs, description_toggle,
    item_table, link_list, main_heading, section_header,
};
use crate::web_assets::WebAssets;
use leptos::prelude::*;
use members::ExampleCounts;
use rayon::prelude::*;
use scraper::{ElementRef, Html, Selector};
use search::first_sentence;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex};

const STYLESHEET: &str = include_str!("../../static/unitydoc.css");
/// Where rustdoc's `main.js` looks for the search and index loaders. Both are empty: the search
/// is part of the WebAssembly that every page loads.
const PLACEHOLDER_SCRIPT: &str = include_str!("../../static/unitydoc-placeholder.js");
const PLACEHOLDER_NAME: &str = "unitydoc-placeholder.js";

pub const SITE_TITLE: &str = "Unity Scripting API";

/// Attribution shown at the bottom of every page (`{root}` is the prefix back to the site root).
const FOOTER_HTML: &str = r#"<p>Content &copy; Unity Technologies, licensed <a href="https://creativecommons.org/licenses/by-nc-nd/4.0/">CC BY-NC-ND 4.0</a>; code snippets under the <a href="{root}UNITY-COMPANION-LICENSE.txt">Unity Companion License v1.4</a>. Unofficial rustdoc-style site, not affiliated with Unity Technologies. Text is shown unchanged; use only while authoring Unity content. See <a href="https://unity.com/legal/docs-terms">Unity Documentation Terms of Use</a>.</p>"#;

const GLOBAL_NAMESPACE_LABEL: &str = "(global namespace)";

/// The `p.cl` metadata lines in a page header ("Inherits from: ...").
static META_SELECTOR: LazyLock<Selector> = LazyLock::new(|| Selector::parse("p.cl").unwrap());

/// Counters and collected results, shared by the parallel page writers.
pub struct Site<'a> {
    pub model: &'a Model,
    pub source: &'a Source,
    pub output_dir: PathBuf,
    pub assets: &'a Assets,
    pub images: &'a Images,
    /// The browser code (search, sidebar, copy path) with its hashed file names.
    pub web: WebAssets,
    /// Internal link targets that could not be resolved, with how often they appeared.
    pub unresolved_links: Mutex<HashMap<String, usize>>,
    pub pages_written: AtomicUsize,
    pub bytes_written: AtomicUsize,
    pub failed_pages: AtomicUsize,
    pub failed_members: AtomicUsize,
    /// How many examples of each kind were added to overloads that had none.
    pub example_counts: ExampleCounts,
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
            web: WebAssets::new(),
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

    fn write(&self, url: &str, content: impl AsRef<[u8]>) {
        let content = content.as_ref();
        let path = self.output_dir.join(url);

        if let Some(directory) = path.parent() {
            let _ = std::fs::create_dir_all(directory);
        }

        if std::fs::write(&path, content).is_ok() {
            self.pages_written.fetch_add(1, Ordering::Relaxed);
            self.bytes_written.fetch_add(content.len(), Ordering::Relaxed);
        } else {
            self.failed_pages.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Write everything.
    pub fn render_all(&self) {
        std::fs::create_dir_all(&self.output_dir).ok();

        // rustdoc's own loaders (see the meta tags `data-search-js` and `data-stringdex-js` in
        // `views::document`) get an empty file; the WebAssembly does the work.
        self.write(&format!("static.files/{PLACEHOLDER_NAME}"), PLACEHOLDER_SCRIPT);
        self.write("search.index/root.js", self.search_index());

        for (name, content) in self.web.files() {
            self.write(&format!("static.files/{name}"), content);
        }

        self.write("unitydoc.css", STYLESHEET);
        self.write("index.html", self.landing_page());
        self.write("all.html", self.all_items_page());

        for namespace in self.model.namespaces.values() {
            self.write(&namespace.url, self.namespace_page(namespace));
            if !namespace.types.is_empty() {
                self.write(
                    &format!("{}/unitydoc-items.js", namespace_folder(&namespace.name)),
                    self.namespace_items(namespace),
                );
            }
        }

        self.model.types.par_iter().for_each(|type_entry| match self.type_page(type_entry) {
            Some(html) => self.write(&type_entry.url, html),
            None => {
                self.failed_pages.fetch_add(1, Ordering::Relaxed);
            }
        });
    }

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
                web_script: &self.web.script_name,
                footer_html: &FOOTER_HTML.replace("{root}", parts.root),
                module_nav: parts.module_nav,
            },
            parts.sidebar,
            parts.main,
        )
    }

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
    fn breadcrumb_trail_walks_up_the_namespaces() {
        let trail = breadcrumb_trail("A.B", "../../");
        let labels: Vec<&str> = trail.iter().map(|crumb| crumb.label.as_str()).collect();

        assert_eq!(labels, [SITE_TITLE, "A", "A.B"]);
        assert_eq!(trail[1].href, "../../A/index.html");
    }
}
