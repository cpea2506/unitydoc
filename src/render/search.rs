//! The search index and the per-namespace item lists that script files read.

use super::Site;
use crate::kind::TypeKind;
use crate::model::{NamespaceEntry, TypeEntry};
use std::collections::{HashMap, HashSet};

impl Site<'_> {
    /// `search.index/root.js`: rustdoc's `main.js` defines `window.rr_` and loads this file
    /// when search starts; the search in `web/` reads it from `window.searchIndex`.
    /// Format: `{ns:[…], t:[[kind, nsIndex, name, url, description]],
    /// m:[[kind, typeIndex, name, anchor, description]]}`.
    pub(super) fn search_index(&self) -> String {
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
    /// of its type pages (see `web/src/page.rs`).
    pub(super) fn namespace_items(&self, namespace: &NamespaceEntry) -> String {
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
pub(super) fn first_sentence(text: &str) -> String {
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
