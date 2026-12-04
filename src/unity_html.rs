//! Reads Unity `ScriptReference` pages.
//!
//! Page layout (verified against the 6000.6 download): content sits in
//! `div.content-block > div.content > div.section`; its first child (`div.mb20`)
//! is the header (h1 and `p.cl` metadata); the rest are `div.subsection`
//! blocks and `hr.section` separators between overloads. Everything outside
//! that div (cookie banner, nav, feedback form, footer) is site chrome.

use crate::kind::Section;
use scraper::{ElementRef, Html, Selector};
use std::sync::LazyLock;

static CONTENT_SELECTOR: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse("div.content-block > div.content > div.section").unwrap());
static SUBSECTION_SELECTOR: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse("div.subsection").unwrap());
static TABLE_ROW_SELECTOR: LazyLock<Selector> = LazyLock::new(|| Selector::parse("tr").unwrap());
static ROW_LINK_SELECTOR: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse("td.lbl a").unwrap());
static ROW_DESCRIPTION_SELECTOR: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse("td.desc").unwrap());
static ANCHOR_SELECTOR: LazyLock<Selector> = LazyLock::new(|| Selector::parse("a").unwrap());
static METADATA_SELECTOR: LazyLock<Selector> = LazyLock::new(|| Selector::parse("p.cl").unwrap());

/// The content div of a page.
pub fn content_root(document: &Html) -> Option<ElementRef<'_>> {
    document.select(&CONTENT_SELECTOR).next()
}

/// Collapse whitespace runs to single spaces.
pub fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn text_of(element: ElementRef<'_>) -> String {
    collapse_whitespace(&element.text().collect::<String>())
}

/// Direct element children with the given tag name.
pub fn children_named<'a>(element: ElementRef<'a>, tag: &str) -> Vec<ElementRef<'a>> {
    element
        .children()
        .filter_map(ElementRef::wrap)
        .filter(|child| child.value().name() == tag)
        .collect()
}

pub fn has_class(element: ElementRef<'_>, class: &str) -> bool {
    element.value().classes().any(|candidate| candidate == class)
}

/// File stem from an `href` like `Transform.Translate.html#frag`.
pub fn stem_of_href(href: &str) -> Option<String> {
    let path = href.split(['#', '?']).next()?;
    let file_name = path.rsplit('/').next()?;

    file_name.strip_suffix(".html").map(str::to_string)
}

/// The version segment of a `docs.unity3d.com/<version>/...` URL, e.g. `6000.6` from the
/// canonical link.
pub fn canonical_version(html: &str) -> Option<String> {
    let marker = "docs.unity3d.com/";
    let start = html.find(marker)? + marker.len();
    let rest = &html[start..];
    let end = rest.find('/')?;

    Some(rest[..end].to_string())
}

/// One row of a member table on a type page.
#[derive(Clone, Debug)]
pub struct Row {
    pub stem: String,
    pub name: String,
    pub description: String,
}

/// A member table (`Properties`, `Public Methods`, ...).
#[derive(Clone, Debug)]
pub struct MemberTable {
    pub section: Section,
    pub rows: Vec<Row>,
}

/// What pass 1 needs from a type page.
#[derive(Default, Debug)]
pub struct TypeScan {
    pub summary: String,
    /// File stem of the base type from "Inherits from:", if any.
    pub base: Option<String>,
    pub tables: Vec<MemberTable>,
}

/// Scan a type page: summary, base type and its own (non-inherited) member tables.
pub fn scan_type(html: &str, is_enum: bool) -> TypeScan {
    let document = Html::parse_document(html);
    let mut scan = TypeScan::default();
    let Some(content) = content_root(&document) else {
        return scan;
    };

    for metadata in content.select(&METADATA_SELECTOR) {
        if text_of(metadata).starts_with("Inherits from") {
            scan.base = metadata
                .select(&ANCHOR_SELECTOR)
                .next()
                .and_then(|anchor| anchor.value().attr("href"))
                .and_then(stem_of_href);
        }
    }

    let mut in_inherited_members = false;
    for subsection in content.select(&SUBSECTION_SELECTOR) {
        let headings = children_named(subsection, "h3");
        let Some(heading) = headings.first() else {
            continue;
        };
        let title = text_of(*heading);

        if title == "Inherited Members" {
            in_inherited_members = true;
            continue;
        }
        if title == "Description" && scan.summary.is_empty() {
            if let Some(paragraph) = children_named(subsection, "p").first() {
                scan.summary = text_of(*paragraph);
            }
            continue;
        }
        if in_inherited_members {
            continue;
        }

        let Some(section) = Section::from_title(&title, is_enum) else {
            continue;
        };
        let rows = member_rows(subsection);
        if !rows.is_empty() {
            scan.tables.push(MemberTable {
                section,
                rows,
            });
        }
    }

    scan
}

/// The rows of a member table: link target, link text and one-line description.
fn member_rows(subsection: ElementRef<'_>) -> Vec<Row> {
    let mut rows = Vec::new();

    for table_row in subsection.select(&TABLE_ROW_SELECTOR) {
        let Some(link) = table_row.select(&ROW_LINK_SELECTOR).next() else {
            continue;
        };
        let Some(stem) = link.value().attr("href").and_then(stem_of_href) else {
            continue;
        };
        let description =
            table_row.select(&ROW_DESCRIPTION_SELECTOR).next().map_or_else(String::new, text_of);

        rows.push(Row {
            stem,
            name: text_of(link),
            description,
        });
    }

    rows
}

/// Group a member page's content into overloads, split at `hr.section`.
/// The first child (the header) is skipped.
pub fn overloads(content: ElementRef<'_>) -> Vec<Vec<ElementRef<'_>>> {
    let mut groups = Vec::new();
    let mut current = Vec::new();

    for child in content.children().filter_map(ElementRef::wrap).skip(1) {
        match child.value().name() {
            "hr" => {
                if !current.is_empty() {
                    groups.push(std::mem::take(&mut current));
                }
            }
            "div" if has_class(child, "subsection") => current.push(child),
            _ => {}
        }
    }

    if !current.is_empty() {
        groups.push(current);
    }

    groups
}

/// The header block (first child of the content div).
pub fn header_block(content: ElementRef<'_>) -> Option<ElementRef<'_>> {
    content.children().find_map(ElementRef::wrap)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"<html><body><div class="content-block"><div class="content"><div class="section">
      <div class="mb20 clear"><h1 class="heading">Thing</h1><p class="cl">class in UnityEngine</p></div>
      <div class="subsection"><div class="signature"></div></div>
      <div class="subsection"><h3>Description</h3><p>A thing.</p></div>
      <div class="subsection"><h3>Properties</h3><table class="list"><thead><tr><th>P</th></tr></thead>
        <tr><td class="lbl"><a href="Thing-size.html">size</a></td><td class="desc">The size.</td></tr></table></div>
      <div class="subsection"><h3>Inherited Members</h3></div>
      <div class="subsection"><h3>Properties</h3><table class="list">
        <tr><td class="lbl"><a href="Base-x.html">x</a></td><td class="desc">Inherited.</td></tr></table></div>
      </div></div></div></body></html>"#;

    #[test]
    fn scans_summary_and_skips_inherited() {
        let scan = scan_type(PAGE, false);

        assert_eq!(scan.summary, "A thing.");
        assert_eq!(scan.tables.len(), 1);
        assert_eq!(scan.tables[0].rows[0].stem, "Thing-size");
    }

    #[test]
    fn stems_and_versions() {
        assert_eq!(stem_of_href("../ScriptReference/Foo.Bar.html#x").as_deref(), Some("Foo.Bar"));
        assert_eq!(stem_of_href("x.png"), None);

        let html = r#"<link rel="canonical" href="https://docs.unity3d.com/6000.6/Documentation/ScriptReference/X.html" />"#;
        assert_eq!(canonical_version(html).as_deref(), Some("6000.6"));
    }
}
