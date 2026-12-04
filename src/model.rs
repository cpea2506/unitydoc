//! Pass 1: builds the light model (namespace tree, types, member anchors) and
//! the global link table from `toc.json` plus each type page's member tables.
//!
//! Full page content is re-parsed in pass 2; only summaries are kept here.

use crate::kind::{Section, TypeKind};
use crate::toc::TableOfContents;
use crate::unity_html::{self, MemberTable};
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

/// Longest base-type chain followed, as a guard against cycles in the docs.
const MAX_BASE_CHAIN: usize = 30;

/// Where a link stem points.
#[derive(Clone, Debug)]
pub struct Link {
    /// Root-relative URL, possibly with `#anchor`.
    pub url: String,
    /// rustdoc CSS class for the link color.
    pub class: &'static str,
}

#[derive(Debug)]
pub struct MemberEntry {
    pub stem: String,
    /// Display name (the link text in the source table).
    pub name: String,
    pub section: Section,
    pub anchor: String,
    pub description: String,
}

#[derive(Debug)]
pub struct TypeEntry {
    pub stem: String,
    pub namespace: String,
    /// Display name, nested types as `Outer.Inner`.
    pub name: String,
    pub kind: TypeKind,
    pub url: String,
    pub summary: String,
    /// File stem of the base type (`Component` for `Transform`), if documented.
    pub base_stem: Option<String>,
    pub members: Vec<MemberEntry>,
}

#[derive(Debug, Default)]
pub struct NamespaceEntry {
    pub name: String,
    pub url: String,
    /// Indexes into `Model::types`.
    pub types: Vec<usize>,
    pub children: Vec<String>,
}

pub struct Model {
    pub version: String,
    pub types: Vec<TypeEntry>,
    pub namespaces: BTreeMap<String, NamespaceEntry>,
    pub links: HashMap<String, Link>,
    pub missing_files: usize,
    /// Type index by page stem.
    pub by_stem: HashMap<String, usize>,
    /// Type indexes by short display name (last segment), for resolving signature text.
    pub by_short_name: HashMap<String, Vec<usize>>,
    /// Output paths that differ only by case (would collide on Windows and macOS).
    pub case_collisions: Vec<String>,
}

/// A type page as read in pass 1, before it is turned into a `TypeEntry`.
struct ScannedType {
    stem: String,
    namespace: String,
    name: String,
    kind: TypeKind,
    summary: String,
    base_stem: Option<String>,
    tables: Vec<MemberTable>,
}

/// Keep letters, digits, `_`, `-`, `.`; replace everything else with `_`.
pub fn sanitize_name(name: &str) -> String {
    name.chars()
        .map(|character| {
            if character.is_alphanumeric() || matches!(character, '_' | '-' | '.') {
                character
            } else {
                '_'
            }
        })
        .collect()
}

/// Namespace folder: dots become slashes, empty becomes `_global`.
pub fn namespace_folder(namespace: &str) -> String {
    if namespace.is_empty() {
        "_global".to_string()
    } else {
        namespace.replace('.', "/")
    }
}

pub fn namespace_url(namespace: &str) -> String {
    format!("{}/index.html", namespace_folder(namespace))
}

pub fn type_url(namespace: &str, kind: TypeKind, name: &str) -> String {
    format!("{}/{}.{}.html", namespace_folder(namespace), kind.slug(), sanitize_name(name))
}

/// Parent namespace by dots (`A.B.C` -> `A.B`), `None` at the top.
pub fn parent_namespace(namespace: &str) -> Option<&str> {
    namespace.rfind('.').map(|last_dot| &namespace[..last_dot])
}

/// Member name from its page stem: `Transform-position` -> `position`.
pub fn member_name(type_stem: &str, member_stem: &str) -> String {
    member_stem
        .strip_prefix(type_stem)
        .and_then(|rest| rest.strip_prefix(['-', '.']))
        .unwrap_or(member_stem)
        .to_string()
}

impl Model {
    /// Build the model from the table of contents and the type pages.
    pub fn build(
        table_of_contents: &TableOfContents,
        script_reference: &Path,
        version: &str,
    ) -> Model {
        let jobs = Self::scan_jobs(table_of_contents);

        let scanned: Vec<Option<ScannedType>> = jobs
            .into_par_iter()
            .map(|(stem, namespace, name, kind)| {
                let bytes = std::fs::read(script_reference.join(format!("{stem}.html"))).ok()?;
                let html = String::from_utf8_lossy(&bytes);
                let scan = unity_html::scan_type(&html, kind == TypeKind::Enum);

                Some(ScannedType {
                    stem,
                    namespace,
                    name,
                    kind,
                    summary: scan.summary,
                    base_stem: scan.base,
                    tables: scan.tables,
                })
            })
            .collect();

        let mut model = Model {
            version: version.to_string(),
            types: Vec::new(),
            namespaces: BTreeMap::new(),
            links: HashMap::new(),
            missing_files: scanned.iter().filter(|scan| scan.is_none()).count(),
            by_stem: HashMap::new(),
            by_short_name: HashMap::new(),
            case_collisions: Vec::new(),
        };
        let mut urls_by_lowercase: HashMap<String, String> = HashMap::new();

        for scan in scanned.into_iter().flatten() {
            let url = type_url(&scan.namespace, scan.kind, &scan.name);
            if let Some(previous) = urls_by_lowercase.insert(url.to_lowercase(), url.clone()) {
                model.case_collisions.push(format!("{previous} / {url}"));
            }

            model.links.insert(
                scan.stem.clone(),
                Link {
                    url: url.clone(),
                    class: scan.kind.rustdoc_class(),
                },
            );
            let members = model.members_of(&scan, &url);

            model.types.push(TypeEntry {
                stem: scan.stem,
                namespace: scan.namespace,
                name: scan.name,
                kind: scan.kind,
                url,
                summary: scan.summary,
                base_stem: scan.base_stem,
                members,
            });
        }

        for (index, type_entry) in model.types.iter().enumerate() {
            model.by_stem.insert(type_entry.stem.clone(), index);

            let short_name =
                type_entry.name.rsplit('.').next().unwrap_or(&type_entry.name).to_string();
            model.by_short_name.entry(short_name).or_default().push(index);
        }

        model.build_namespaces();
        model
    }

    /// The type pages to read: kind known, not a duplicate, inside the namespace filter.
    /// Nested type names are resolved here (`Outer.Inner`).
    fn scan_jobs(table_of_contents: &TableOfContents) -> Vec<(String, String, String, TypeKind)> {
        let mut names: HashMap<&str, String> = HashMap::new();
        let mut seen = HashSet::new();
        let mut jobs = Vec::new();

        for page in &table_of_contents.pages {
            let name = match page.parent.as_deref().and_then(|parent| names.get(parent)) {
                Some(outer) => format!("{outer}.{}", page.title),
                None => page.title.clone(),
            };
            names.insert(&page.link, name.clone());

            let Some(kind) = TypeKind::from_group(&page.group) else {
                continue;
            };
            if !seen.insert(page.link.as_str()) {
                continue;
            }

            jobs.push((page.link.clone(), page.namespace.clone(), name, kind));
        }

        jobs
    }

    /// Assign anchors to members and register them in the link table.
    fn members_of(&mut self, scan: &ScannedType, type_url: &str) -> Vec<MemberEntry> {
        let mut anchor_uses: HashMap<String, usize> = HashMap::new();
        let mut members = Vec::new();

        for table in &scan.tables {
            for row in &table.rows {
                let name_part = member_name(&scan.stem, &row.stem);
                let base_anchor =
                    format!("{}.{}", table.section.prefix(), sanitize_name(&name_part));

                let uses = anchor_uses.entry(base_anchor.clone()).or_insert(0);
                let anchor = if *uses == 0 {
                    base_anchor.clone()
                } else {
                    format!("{base_anchor}-{uses}")
                };
                *uses += 1;

                self.links.entry(row.stem.clone()).or_insert_with(|| Link {
                    url: format!("{type_url}#{anchor}"),
                    class: "fn",
                });
                members.push(MemberEntry {
                    stem: row.stem.clone(),
                    name: row.name.clone(),
                    section: table.section,
                    anchor,
                    description: row.description.clone(),
                });
            }
        }

        members
    }

    /// Stems of a type and all its documented base types, nearest first.
    pub fn chain(&self, stem: &str) -> Vec<&str> {
        let mut stems = Vec::new();
        let mut current = self.by_stem.get(stem).map(|index| &self.types[*index]);

        while let Some(type_entry) = current {
            if stems.len() > MAX_BASE_CHAIN {
                break;
            }
            stems.push(type_entry.stem.as_str());

            current = type_entry
                .base_stem
                .as_deref()
                .and_then(|base| self.by_stem.get(base))
                .map(|index| &self.types[*index]);
        }

        stems
    }

    /// Minimal model for unit tests (no namespaces or links).
    #[cfg(test)]
    pub fn from_types(types: Vec<TypeEntry>) -> Model {
        let mut model = Model {
            version: "test".into(),
            types,
            namespaces: BTreeMap::new(),
            links: HashMap::new(),
            missing_files: 0,
            by_stem: HashMap::new(),
            by_short_name: HashMap::new(),
            case_collisions: Vec::new(),
        };

        for (index, type_entry) in model.types.iter().enumerate() {
            model.by_stem.insert(type_entry.stem.clone(), index);
            model.by_short_name.entry(type_entry.name.clone()).or_default().push(index);
        }

        model
    }

    /// Group types by namespace, create the missing parent namespaces, and link children.
    fn build_namespaces(&mut self) {
        for (index, type_entry) in self.types.iter().enumerate() {
            let mut namespace = type_entry.namespace.as_str();
            self.namespaces
                .entry(namespace.to_string())
                .or_insert_with(|| new_namespace(namespace))
                .types
                .push(index);

            while let Some(parent) = parent_namespace(namespace) {
                self.namespaces.entry(parent.to_string()).or_insert_with(|| new_namespace(parent));
                namespace = parent;
            }
        }

        // Pages sometimes link to a namespace by name (`UnityEditor.html`).
        for namespace in self.namespaces.values() {
            if !namespace.name.is_empty() {
                self.links.entry(namespace.name.clone()).or_insert_with(|| Link {
                    url: namespace.url.clone(),
                    class: "mod",
                });
            }
        }

        let names: Vec<String> = self.namespaces.keys().cloned().collect();
        for name in names {
            if let Some(parent) = parent_namespace(&name)
                && let Some(parent_entry) = self.namespaces.get_mut(parent)
            {
                parent_entry.children.push(name.clone());
            }
        }
    }
}

fn new_namespace(name: &str) -> NamespaceEntry {
    NamespaceEntry {
        name: name.to_string(),
        url: namespace_url(name),
        types: Vec::new(),
        children: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_and_names() {
        assert_eq!(
            type_url("UnityEngine", TypeKind::Class, "Transform"),
            "UnityEngine/class.Transform.html"
        );
        assert_eq!(type_url("", TypeKind::Enum, "Foo"), "_global/enum.Foo.html");
        assert_eq!(member_name("Transform", "Transform-position"), "position");
        assert_eq!(member_name("Transform", "Transform.Translate"), "Translate");
        assert_eq!(sanitize_name("a<b>"), "a_b_");
        assert_eq!(parent_namespace("A.B.C"), Some("A.B"));
    }
}
