//! Parses `docdata/toc.json`, the namespace/type/member tree of `ScriptReference`.
//!
//! Nodes are `{"link", "title", "children"}`. `link == "null"` marks a grouping
//! node: either a namespace (`UnityEngine.Accessibility`) or a kind group
//! (`Classes`, `Enumerations`, ...). Anything else is a page stem.

use anyhow::{Context, Result};
use serde_json::Value;
use std::collections::BTreeMap;

/// One page listed in the table of contents.
#[derive(Debug, Clone)]
pub struct TableOfContentsPage {
    /// File stem, e.g. `Transform.Translate` (add `.html` for the file).
    pub link: String,
    /// Display title from the table of contents.
    pub title: String,
    /// Namespace the page sits under (empty if none found).
    pub namespace: String,
    /// Nearest kind-group title above it (`Classes`, `Enumerations`, ...).
    pub group: String,
    /// Link of the enclosing page for nested items, if any.
    pub parent: Option<String>,
}

/// The parsed table of contents: pages in document order plus the namespace names seen.
#[derive(Debug, Default)]
pub struct TableOfContents {
    pub pages: Vec<TableOfContentsPage>,
    pub namespaces: Vec<String>,
    /// How many pages appear under each kind-group title.
    pub groups: BTreeMap<String, usize>,
}

/// Group titles that are not namespaces.
const GROUPS: &[&str] = &[
    "Classes",
    "Structs",
    "Interfaces",
    "Enumerations",
    "Delegates",
    "Attributes",
    "Assemblies",
    "Exceptions",
    "Static Methods",
    "Properties",
    "Methods",
    "Constructors",
    "Messages",
    "Events",
    "Operators",
    "Fields",
    "Static Properties",
];

pub fn parse(text: &str) -> Result<TableOfContents> {
    let root: Value = serde_json::from_str(text).context("toc.json is not valid JSON")?;
    let mut table_of_contents = TableOfContents::default();
    walk(&root, "", "", None, &mut table_of_contents);
    Ok(table_of_contents)
}

fn walk(
    node: &Value,
    namespace: &str,
    group: &str,
    parent: Option<&str>,
    table_of_contents: &mut TableOfContents,
) {
    let link = node["link"].as_str().unwrap_or("null");
    let title = node["title"].as_str().unwrap_or("");
    let children = node["children"].as_array();

    if link == "toc" {
        for child in children.into_iter().flatten() {
            walk(child, namespace, group, parent, table_of_contents);
        }
        return;
    }

    if link == "null" {
        if GROUPS.contains(&title) {
            for child in children.into_iter().flatten() {
                walk(child, namespace, title, parent, table_of_contents);
            }
        } else {
            // "Other" is Unity's section for types in the global namespace.
            let name = if title == "Other" && namespace.is_empty() {
                ""
            } else {
                title
            };
            if !name.is_empty() {
                table_of_contents.namespaces.push(name.to_string());
            }
            for child in children.into_iter().flatten() {
                walk(child, name, "", parent, table_of_contents);
            }
        }
        return;
    }

    *table_of_contents.groups.entry(group.to_string()).or_default() += 1;
    table_of_contents.pages.push(TableOfContentsPage {
        link: link.to_string(),
        title: title.to_string(),
        namespace: namespace.to_string(),
        group: group.to_string(),
        parent: parent.map(str::to_string),
    });
    for child in children.into_iter().flatten() {
        walk(child, namespace, group, Some(link), table_of_contents);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{"link":"toc","title":"toc","children":[
      {"link":"null","title":"UnityEngine","children":[
        {"link":"null","title":"UnityEngine.Accessibility","children":[
          {"link":"null","title":"Classes","children":[
            {"link":"Accessibility.AssistiveSupport","title":"AssistiveSupport","children":[
              {"link":"null","title":"Enumerations","children":[
                {"link":"Accessibility.AssistiveSupport.Mode","title":"Mode","children":null}]}]}]}]}]}]}"#;

    #[test]
    fn walks_namespaces_groups_and_nesting() {
        let table_of_contents = parse(SAMPLE).unwrap();
        assert_eq!(table_of_contents.namespaces, ["UnityEngine", "UnityEngine.Accessibility"]);
        assert_eq!(table_of_contents.pages.len(), 2);
        assert_eq!(table_of_contents.pages[0].namespace, "UnityEngine.Accessibility");
        assert_eq!(table_of_contents.pages[0].group, "Classes");
        assert_eq!(table_of_contents.pages[1].group, "Enumerations");
        assert_eq!(
            table_of_contents.pages[1].parent.as_deref(),
            Some("Accessibility.AssistiveSupport")
        );
    }
}
