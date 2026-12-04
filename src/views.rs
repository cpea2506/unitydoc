//! Page markup as Leptos views, rendered to static HTML at build time (no hydration).
//!
//! The markup follows rustdoc's DOM so rustdoc's own CSS and JS apply unchanged. Text from
//! Unity, already sanitized by `docs`, is inserted with `inner_html`; everything else goes
//! through Leptos, which escapes it.

use crate::assets::Assets;
use leptos::prelude::*;
use leptos::tachys::view::RenderHtml;

/// One step of the breadcrumb trail above a title.
pub struct Crumb {
    pub href: String,
    pub label: String,
}

/// One row of an item table: a link and a one-line description.
pub struct ItemRow {
    pub class: String,
    pub href: String,
    pub name: String,
    pub description: String,
}

/// One link of a plain list.
pub struct ListLink {
    pub class: String,
    pub href: String,
    pub label: String,
}

/// A titled list of links in the sidebar.
pub struct SidebarList {
    /// Where the title links to (`#methods`).
    pub href: String,
    pub title: String,
    /// rustdoc list class that colors the links (`struct`, `method`, ...).
    pub class: String,
    /// `(href, label)` pairs.
    pub links: Vec<(String, String)>,
}

/// What one overload entry shows.
pub struct OverloadEntry {
    pub id: String,
    pub section_class: String,
    pub extra_classes: String,
    pub original_href: Option<String>,
    pub label: Option<String>,
    pub header_html: String,
    pub docs_html: String,
    /// Unity's obsolete notice, shown under the declaration (empty when it gave no message).
    pub obsolete: Option<String>,
}

/// The sidebar block that lists the other items of a type's namespace; the list itself is
/// loaded from one file per namespace.
pub struct ModuleNav {
    /// Items file, relative to the page.
    pub items_src: String,
    /// File name of the current page, to mark it in the list.
    pub current: String,
    pub namespace: String,
}

/// The parts of a page that do not change with its content.
pub struct Shell<'a> {
    pub title: &'a str,
    pub description: &'a str,
    /// Relative prefix from the page back to the site root (`../../`).
    pub root: &'a str,
    pub body_class: &'a str,
    pub site_title: &'a str,
    pub version: &'a str,
    pub assets: &'a Assets,
    /// File name (in `static.files/`) of the browser code.
    pub web_script: &'a str,
    /// Attribution markup shown at the bottom of every page.
    pub footer_html: &'a str,
    pub module_nav: Option<ModuleNav>,
}

/// Render a view to an HTML string. Leptos separates neighboring text nodes with `<!>` so a
/// browser app could hydrate them; a static page has no use for those markers.
pub fn render(view: impl RenderHtml) -> String {
    view.to_html().replace("<!>", "")
}

/// The whole document: head with rustdoc's assets, sidebar, main column and footer.
pub fn document(shell: &Shell, sidebar: AnyView, main: AnyView) -> String {
    let assets = shell.assets;
    let root = shell.root;
    let short_title = shell.title.split(" - ").next().unwrap_or(shell.title).to_string();
    let static_file = |name: &str| format!("{root}static.files/{name}");

    let module_nav = shell.module_nav.as_ref().map(|nav| {
        view! {
            <div
                id="rustdoc-modnav"
                data-unitydoc-items=nav.items_src.clone()
                data-current=nav.current.clone()
            >
                <h2>
                    <a href="index.html">{format!("In {}", nav.namespace)}</a>
                </h2>
            </div>
        }
    });

    let document = view! {
        <html lang="en">
            <head>
                <meta charset="utf-8" />
                <meta name="viewport" content="width=device-width, initial-scale=1.0" />
                <meta name="generator" content="unitydoc (rustdoc frontend)" />
                <meta name="description" content=shell.description.to_string() />
                <title>{shell.title.to_string()}</title>
                <link rel="stylesheet" href=static_file(&assets.normalize_css) />
                <link rel="stylesheet" href=static_file(&assets.rustdoc_css) />
                <link rel="stylesheet" href=format!("{root}unitydoc.css") />
                <meta
                    name="rustdoc-vars"
                    data-root-path=root.to_string()
                    data-static-root-path=static_file("")
                    data-current-crate="unity"
                    data-themes=""
                    data-resource-suffix=""
                    data-rustdoc-version="unitydoc"
                    data-channel="stable"
                    data-search-js="unitydoc-placeholder.js"
                    data-stringdex-js="unitydoc-placeholder.js"
                    data-settings-js=assets.settings_js.clone()
                />
                <script src=static_file(&assets.storage_js)></script>
                <script defer src=static_file(&assets.main_js)></script>
                <script defer src=static_file(shell.web_script)></script>
                <noscript>
                    <link rel="stylesheet" href=static_file(&assets.noscript_css) />
                </noscript>
                <link rel="icon" type="image/svg+xml" href=static_file(&assets.favicon_svg) />
                <link rel="alternate icon" type="image/png" href=static_file(&assets.favicon_png) />
            </head>
            <body class=format!("rustdoc {}", shell.body_class) data-root=root.to_string()>
                <a class="skip-main-content" href="#main-content">
                    "Skip to main content"
                </a>
                <rustdoc-topbar>
                    <h2>
                        <a href="#">{short_title}</a>
                    </h2>
                </rustdoc-topbar>
                <nav class="sidebar">
                    <div class="sidebar-crate">
                        <h2>
                            <a href=format!("{root}index.html")>{shell.site_title.to_string()}</a>
                            <span class="version">{shell.version.to_string()}</span>
                        </h2>
                    </div>
                    <div class="sidebar-elems">
                        <section id="rustdoc-toc">{sidebar}</section>
                        {module_nav}
                    </div>
                </nav>
                <div class="sidebar-resizer" title="Drag to resize sidebar"></div>
                <main>
                    <div class="width-limiter">
                        <section id="main-content" class="content" tabindex="-1">
                            {main}
                            <footer class="unitydoc-footer" inner_html=shell.footer_html.to_string()></footer>
                        </section>
                    </div>
                </main>
            </body>
        </html>
    };

    format!("<!DOCTYPE html>{}", render(document))
}

/// The trail of links above a title, separated by `::`.
pub fn breadcrumbs(crumbs: Vec<Crumb>) -> AnyView {
    let last = crumbs.len().saturating_sub(1);
    let links = crumbs
        .into_iter()
        .enumerate()
        .map(|(position, crumb)| {
            view! {
                <a href=crumb.href>{crumb.label}</a>
                {(position != last).then(|| view! { "::" <wbr /> })}
            }
        })
        .collect_view();

    view! { <div class="rustdoc-breadcrumbs">{links}</div> }.into_any()
}

/// The heading block: breadcrumbs, title, rustdoc's toolbar and an optional link to the
/// original page.
pub fn main_heading(
    breadcrumbs: Option<AnyView>,
    title: AnyView,
    original_href: Option<String>,
) -> AnyView {
    // Pages with a trail have an item path to copy.
    let copy_button = breadcrumbs.is_some().then(|| {
        view! {
            {"\u{a0}"}
            <button id="copy-path" title="Copy item path to clipboard">
                "Copy item path"
            </button>
        }
    });

    view! {
        <div class="main-heading">
            {breadcrumbs} <h1>{title} {copy_button}</h1> <rustdoc-toolbar></rustdoc-toolbar>
            {original_href
                .map(|href| {
                    view! {
                        <span class="sub-heading">
                            <a class="src" href=href>
                                "View original"
                            </a>
                        </span>
                    }
                })}
        </div>
    }
    .into_any()
}

/// A collapsible description block (rustdoc's top documentation).
pub fn description_toggle(docs_html: String) -> AnyView {
    view! {
        <details class="toggle top-doc" open>
            <summary class="hideme">
                <span>"Expand description"</span>
            </summary>
            <div class="docblock" inner_html=docs_html></div>
        </details>
    }
    .into_any()
}

/// A section heading with its anchor.
pub fn section_header(id: String, title: String) -> AnyView {
    let anchor = format!("#{id}");

    view! {
        <h2 id=id class="section-header">
            {title} <a href=anchor class="anchor">
                "§"
            </a>
        </h2>
    }
    .into_any()
}

/// A dotted name whose long paths may wrap after each dot.
fn breakable(name: &str) -> AnyView {
    name.split_inclusive('.')
        .map(|segment| view! { {segment.to_string()} <wbr /> })
        .collect_view()
        .into_any()
}

/// A rustdoc item table: one link and one description per row.
pub fn item_table(rows: Vec<ItemRow>) -> AnyView {
    let rows = rows
        .into_iter()
        .map(|row| {
            view! {
                <dt>
                    <a class=row.class href=row.href>
                        {breakable(&row.name)}
                    </a>
                </dt>
                <dd>{row.description}</dd>
            }
        })
        .collect_view();

    view! { <dl class="item-table">{rows}</dl> }.into_any()
}

/// A heading and a plain list of links, as on the all-items page.
pub fn link_list(id: String, title: String, links: Vec<ListLink>) -> AnyView {
    let items = links
        .into_iter()
        .map(|link| {
            view! {
                <li>
                    <a class=link.class href=link.href>
                        {link.label}
                    </a>
                </li>
            }
        })
        .collect_view();

    view! {
        <h3 id=id>{title}</h3>
        <ul class="all-items">{items}</ul>
    }
    .into_any()
}

/// The sidebar: the page's name and its titled lists of links.
pub fn sidebar(heading: String, lists: Vec<SidebarList>) -> AnyView {
    let lists = lists
        .into_iter()
        .map(|list| {
            let links = list
                .links
                .into_iter()
                .map(|(href, label)| {
                    view! {
                        <li>
                            <a href=href>{label}</a>
                        </li>
                    }
                })
                .collect_view();

            view! {
                <h3>
                    <a href=list.href>{list.title}</a>
                </h3>
                <ul class=format!("block {}", list.class)>{links}</ul>
            }
        })
        .collect_view();

    view! {
        <h2 class="location">
            <a href="#">{heading}</a>
        </h2>
        {lists}
    }
    .into_any()
}

/// The declaration block of a type page and the metadata lines below it.
pub fn declaration(declaration_html: String, metadata_html: Vec<String>) -> AnyView {
    let metadata = metadata_html
        .into_iter()
        .map(|html| view! { <p class="unity-meta" inner_html=html></p> })
        .collect_view();

    view! {
        <pre class="rust item-decl">
            <code inner_html=declaration_html></code>
        </pre>
        {metadata}
    }
    .into_any()
}

/// A member section: its heading and the already rendered entries.
pub fn impl_items(id: String, title: String, entries_html: String) -> AnyView {
    view! {
        {section_header(id, title)}
        <div class="impl-items" inner_html=entries_html></div>
    }
    .into_any()
}

/// One overload as a collapsible entry. It stays a direct child of `.impl-items` so rustdoc's
/// indent and arrow rules apply unchanged.
pub fn overload_entry(entry: OverloadEntry) -> String {
    let anchor = format!("#{}", entry.id);
    let classes = format!("toggle method-toggle{}", entry.extra_classes);
    let obsolete = entry.obsolete.as_deref().map(obsolete_text).map(obsolete_notice);

    render(view! {
        <details class=classes open>
            <summary>
                <section id=entry.id class=entry.section_class>
                    {entry
                        .original_href
                        .map(|href| {
                            view! {
                                <a class="src rightside" href=href>
                                    "Original"
                                </a>
                            }
                        })} <a href=anchor class="anchor">
                        "§"
                    </a>
                    {entry
                        .label
                        .map(|text| view! { <span class="overload-label">{text}</span> })}
                    <h4 class="code-header" inner_html=entry.header_html></h4>
                </section>
                {obsolete}
            </summary>
            <div class="docblock" inner_html=entry.docs_html></div>
        </details>
    })
}

/// The text of the obsolete notice: Unity's message, or just "Obsolete" when it gave none.
fn obsolete_text(message: &str) -> String {
    if message.is_empty() {
        "Obsolete".to_string()
    } else {
        format!("Obsolete: {message}")
    }
}

/// rustdoc's `item-info` block for an obsolete member.
fn obsolete_notice(text: String) -> impl IntoView {
    view! {
        <span class="item-info">
            <div class="stab deprecated">
                <span class="emoji">"👎"</span>
                <span>{text}</span>
            </div>
        </span>
    }
}

/// Entry for a member whose own page could not be read: just its table row.
pub fn member_without_page(
    anchor: String,
    section_class: String,
    name: String,
    description: String,
) -> String {
    let href = format!("#{anchor}");

    render(view! {
        <details class="toggle method-toggle" open>
            <summary>
                <section id=anchor class=section_class>
                    <h4 class="code-header">
                        <a href=href class="fn">
                            {name}
                        </a>
                    </h4>
                </section>
            </summary>
            <div class="docblock">
                <p>{description}</p>
            </div>
        </details>
    })
}

/// A generated or adapted example, labeled below the code so it is never mistaken for
/// Unity's own.
pub fn generated_example(code_html: String, note: String) -> String {
    render(view! {
        <div class="example-wrap">
            <pre class="rust" data-generated="">
                <code inner_html=code_html></code>
            </pre>
        </div>
        <p class="unitydoc-generated-note">{note}</p>
    })
}

/// An official example from another page of the same type, shown as written and credited to
/// the page it comes from. `source_link` is the `(class, href)` of that page when it is known.
pub fn official_example(
    code_html: String,
    source: String,
    source_link: Option<(String, String)>,
) -> String {
    let credit = match source_link {
        Some((class, href)) => view! {
            <a class=class href=href>
                {source}
            </a>
        }
        .into_any(),
        None => source.into_any(),
    };

    render(view! {
        <div class="example-wrap">
            <pre class="rust">
                <code inner_html=code_html></code>
            </pre>
        </div>
        <p class="unitydoc-generated-note">
            "Example from Unity's documentation of " {credit} ", which calls this overload."
        </p>
    })
}
