//! The search: how the index is read and how a query becomes a ranked list of results.
//!
//! Nothing in this file touches the browser, so it is tested with a plain `cargo test`.
//! Text is measured in UTF-16 units where the ranking depends on a position or a length, so
//! the order matches what JavaScript string functions would give.

use crate::json::{Invalid, Reader};

/// A kind of item. The position in `KINDS` is the kind code used in the index; the site
/// generator writes the same codes (`TypeKind::search_code` and `Section::search_code`).
pub struct Kind {
    /// The word that limits a search to this kind (`method:translate`).
    pub filter: &'static str,
    /// The CSS class rustdoc uses to color the result.
    pub css_class: &'static str,
    /// The label shown before the name.
    pub label: &'static str,
}

const fn kind(filter: &'static str, css_class: &'static str, label: &'static str) -> Kind {
    Kind {
        filter,
        css_class,
        label,
    }
}

pub const KINDS: [Kind; 13] = [
    kind("namespace", "mod", "namespace"),
    kind("class", "struct", "class"),
    kind("struct", "struct", "struct"),
    kind("interface", "trait", "interface"),
    kind("enum", "enum", "enum"),
    kind("ctor", "method", "constructor"),
    kind("method", "method", "method"),
    kind("property", "structfield", "property"),
    kind("message", "method", "message"),
    kind("event", "structfield", "event"),
    kind("operator", "method", "operator"),
    kind("variant", "variant", "variant"),
    kind("delegate", "type", "delegate"),
];

const NAMESPACE_KIND: u8 = 0;
const MEMBER_FILTERS: [&str; 8] =
    ["ctor", "method", "property", "message", "event", "operator", "variant", "delegate"];
const MAX_RESULTS: usize = 200;

/// A type or namespace: kind code, namespace number, name, page, summary.
struct TypeRow(u8, usize, String, String, String);

impl TypeRow {
    fn read(reader: &mut Reader) -> Result<Self, Invalid> {
        reader.expect(b'[')?;
        let kind_code = kind_code(reader)?;
        reader.comma()?;
        let namespace_index = reader.number()?;
        reader.comma()?;
        let name = reader.string()?;
        reader.comma()?;
        let url = reader.string()?;
        reader.comma()?;
        let description = reader.string()?;
        reader.expect(b']')?;

        Ok(TypeRow(kind_code, namespace_index, name, url, description))
    }
}

/// A member: kind code, number of its type, name, anchor on the type's page, summary.
struct MemberRow(u8, usize, String, String, String);

impl MemberRow {
    fn read(reader: &mut Reader) -> Result<Self, Invalid> {
        reader.expect(b'[')?;
        let kind_code = kind_code(reader)?;
        reader.comma()?;
        let type_index = reader.number()?;
        reader.comma()?;
        let name = reader.string()?;
        reader.comma()?;
        let anchor = reader.string()?;
        reader.comma()?;
        let description = reader.string()?;
        reader.expect(b']')?;

        Ok(MemberRow(kind_code, type_index, name, anchor, description))
    }
}

fn kind_code(reader: &mut Reader) -> Result<u8, Invalid> {
    u8::try_from(reader.number()?).map_err(|_| Invalid)
}

/// The index as the site generator writes it (`SearchIndex` in `src/render/search.rs`):
/// `{"ns": [...], "t": [...types], "m": [...members]}`.
struct RawIndex {
    namespaces: Vec<String>,
    types: Vec<TypeRow>,
    members: Vec<MemberRow>,
}

impl RawIndex {
    fn read(json: &str) -> Result<Self, Invalid> {
        let mut index = RawIndex {
            namespaces: Vec::new(),
            types: Vec::new(),
            members: Vec::new(),
        };
        let mut reader = Reader::new(json);

        reader.object(|key, reader| match key {
            "ns" => reader.array(|reader| {
                index.namespaces.push(reader.string()?);
                Ok(())
            }),
            "t" => reader.array(|reader| {
                index.types.push(TypeRow::read(reader)?);
                Ok(())
            }),
            "m" => reader.array(|reader| {
                index.members.push(MemberRow::read(reader)?);
                Ok(())
            }),
            _ => reader.skip_value(),
        })?;
        reader.finish()?;

        Ok(index)
    }
}

/// Lowercase text to search in, made once per type.
struct TypeKey {
    /// The last dotted part of the name.
    last: String,
    /// The namespace and name together.
    full: String,
}

/// The parsed index, with the lowercase search keys prepared.
pub struct Index {
    raw: RawIndex,
    type_keys: Vec<TypeKey>,
    member_keys: Vec<String>,
}

pub struct SearchResult {
    /// Lower comes first.
    rank: f64,
    pub kind: &'static Kind,
    /// The namespace (and type, for members) in front of the name.
    pub path: String,
    pub name: String,
    pub href: String,
    pub description: String,
}

impl Index {
    pub fn parse(json: &str) -> Result<Index, Invalid> {
        let raw = RawIndex::read(json)?;

        let type_keys = raw
            .types
            .iter()
            .map(|TypeRow(kind_code, namespace_index, name, ..)| {
                let plain = name.to_lowercase();
                let namespace = raw
                    .namespaces
                    .get(*namespace_index)
                    .map_or_else(String::new, |namespace| namespace.to_lowercase());

                TypeKey {
                    last: plain.rsplit('.').next().unwrap_or_default().to_string(),
                    full: if *kind_code == NAMESPACE_KIND || namespace.is_empty() {
                        plain
                    } else {
                        format!("{namespace}.{plain}")
                    },
                }
            })
            .collect();
        let member_keys =
            raw.members.iter().map(|MemberRow(_, _, name, ..)| name.to_lowercase()).collect();

        Ok(Index {
            raw,
            type_keys,
            member_keys,
        })
    }

    /// The best matches for what was typed, at most `MAX_RESULTS`. `root` is the path from the
    /// current page to the top of the site, put in front of every link.
    pub fn search(&self, raw_query: &str, root: &str) -> Vec<SearchResult> {
        let lowercase_query = raw_query.trim().to_lowercase();
        let (kind_filter, query) = split_kind_filter(&lowercase_query);
        let query = query.split_whitespace().collect::<String>().replace("::", ".");

        if query.is_empty() {
            return Vec::new();
        }

        // `transform.translate` looks for `translate` inside the types that match `transform`.
        let last_dot = query.rfind('.');
        let path_prefix = match last_dot {
            Some(dot) if dot > 0 => &query[..dot],
            _ => "",
        };
        let name = match last_dot {
            Some(dot) if dot > 0 => &query[dot + 1..],
            _ => query.as_str(),
        };

        let mut results = self.type_results(kind_filter, &query, name, path_prefix, root);

        if kind_filter.is_none_or(|filter| MEMBER_FILTERS.contains(&filter)) {
            results.extend(self.member_results(kind_filter, name, path_prefix, root));
        }

        // A stable sort, so equal ranks keep the order of the index.
        results.sort_by(|left, right| left.rank.total_cmp(&right.rank));
        results.truncate(MAX_RESULTS);

        results
    }

    fn type_results(
        &self,
        kind_filter: Option<&str>,
        query: &str,
        name: &str,
        path_prefix: &str,
        root: &str,
    ) -> Vec<SearchResult> {
        let has_dot = query.contains('.');
        let mut results = Vec::new();

        for (row, key) in self.raw.types.iter().zip(&self.type_keys) {
            let TypeRow(kind_code, namespace_index, type_name, url, description) = row;
            let Some(kind) = KINDS.get(usize::from(*kind_code)) else {
                continue;
            };

            if kind_filter.is_some_and(|filter| kind.filter != filter) {
                continue;
            }

            let rank = if *kind_code == NAMESPACE_KIND {
                let rank = score(&key.full, query);

                if rank < 0.0 {
                    score(&key.last, query)
                } else {
                    rank
                }
            } else {
                if !path_prefix.is_empty() && !key.full.contains(path_prefix) {
                    continue;
                }

                let rank = score(
                    &key.last,
                    if name.is_empty() {
                        &key.last
                    } else {
                        name
                    },
                );

                if rank < 0.0 && !has_dot && key.full.contains(query) {
                    3.0
                } else {
                    rank
                }
            };

            if rank < 0.0 {
                continue;
            }

            let namespace_path = if *kind_code == NAMESPACE_KIND {
                type_name.rfind('.').map_or("", |dot| &type_name[..=dot]).to_string()
            } else {
                self.namespace_prefix(*namespace_index)
            };
            let shown_name = if *kind_code == NAMESPACE_KIND {
                type_name[namespace_path.len()..].to_string()
            } else {
                type_name.clone()
            };

            results.push(SearchResult {
                rank: rank + length_tiebreak(type_name),
                kind,
                path: namespace_path,
                name: shown_name,
                href: format!("{root}{url}"),
                description: description.clone(),
            });
        }

        results
    }

    fn member_results(
        &self,
        kind_filter: Option<&str>,
        name: &str,
        path_prefix: &str,
        root: &str,
    ) -> Vec<SearchResult> {
        let mut results = Vec::new();

        for (row, member_key) in self.raw.members.iter().zip(&self.member_keys) {
            let MemberRow(kind_code, type_index, member_name, anchor, description) = row;
            let Some(kind) = KINDS.get(usize::from(*kind_code)) else {
                continue;
            };

            if kind_filter.is_some_and(|filter| kind.filter != filter) {
                continue;
            }

            // Members match on exact or prefix only.
            let mut rank = score(member_key, name);

            if !(0.0..=1.5).contains(&rank) {
                continue;
            }

            let (Some(owner_key), Some(owner_row)) =
                (self.type_keys.get(*type_index), self.raw.types.get(*type_index))
            else {
                continue;
            };
            let matches_prefix =
                owner_key.full.ends_with(path_prefix) || owner_key.last.contains(path_prefix);

            if !path_prefix.is_empty() && !matches_prefix {
                continue;
            }

            // `transform.translate`: put the members of the exact type `transform` first.
            let is_exact_owner = owner_key.last == path_prefix
                || owner_key.full.ends_with(&format!(".{path_prefix}"));

            if !path_prefix.is_empty() && is_exact_owner {
                rank -= 0.4;
            }

            let TypeRow(_, owner_namespace_index, owner_name, owner_url, _) = owner_row;

            results.push(SearchResult {
                rank: rank + 0.5 + length_tiebreak(member_name),
                kind,
                path: format!("{}{owner_name}.", self.namespace_prefix(*owner_namespace_index)),
                name: member_name.clone(),
                href: format!("{root}{owner_url}#{anchor}"),
                description: description.clone(),
            });
        }

        results
    }

    /// `UnityEngine.` in front of a type name, or nothing for the global namespace.
    fn namespace_prefix(&self, index: usize) -> String {
        match self.raw.namespaces.get(index) {
            Some(namespace) if !namespace.is_empty() => format!("{namespace}."),
            _ => String::new(),
        }
    }
}

/// The number shown next to "In Names": `200+` when the list was cut off.
pub fn count_label(results: &[SearchResult]) -> String {
    if results.len() >= MAX_RESULTS {
        format!("{MAX_RESULTS}+")
    } else {
        results.len().to_string()
    }
}

/// `method:translate` -> (`Some("method")`, `translate`). A word that is not a kind is not a
/// filter.
fn split_kind_filter(query: &str) -> (Option<&str>, &str) {
    let word_end = query.find(|ch: char| !ch.is_ascii_lowercase()).unwrap_or(query.len());

    if word_end == 0 || !query[word_end..].starts_with(':') {
        return (None, query);
    }

    let word = &query[..word_end];
    let rest = query[word_end + 1..].trim_start();

    if KINDS.iter().any(|kind| kind.filter == word) {
        (Some(word), rest)
    } else {
        (None, query)
    }
}

/// Lower is better: 0 exact, 1 prefix, 2 and up for a match further in (earlier is better),
/// -1 for no match.
fn score(name: &str, query: &str) -> f64 {
    if name == query {
        return 0.0;
    }

    if name.starts_with(query) {
        return 1.0;
    }

    match name.find(query) {
        Some(byte_position) if byte_position > 0 => {
            let position = utf16_len(&name[..byte_position]).min(20);

            2.0 + f64::from(u8::try_from(position).unwrap_or(20)) / 100.0
        }
        _ => -1.0,
    }
}

/// What JavaScript calls `length`.
fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// A thousandth of the name's length, added to a rank so that shorter names win a tie.
fn length_tiebreak(text: &str) -> f64 {
    f64::from(u32::try_from(utf16_len(text)).unwrap_or(u32::MAX)) / 1000.0
}

/// Cut after every dot and comma, so a long path such as
/// `UnityEngine.Rendering.Universal.UniversalAdditionalCameraData` can wrap at those points
/// instead of in the middle of a word. Each piece comes with whether a line may break after it.
pub fn wrap_points(text: &str) -> Vec<(&str, bool)> {
    text.split_inclusive(['.', ',']).map(|piece| (piece, piece.ends_with(['.', ',']))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small index: namespaces `UnityEngine` and `UnityEngine.UI`, four types, three members.
    const INDEX: &str = r#"{
        "ns": ["UnityEngine", "UnityEngine.UI"],
        "t": [
            [0, 0, "UnityEngine", "UnityEngine/index.html", ""],
            [0, 1, "UnityEngine.UI", "UnityEngine/UI/index.html", ""],
            [1, 0, "Transform", "UnityEngine/class.Transform.html", "Position and rotation."],
            [1, 1, "TransformHelper", "UnityEngine/UI/class.TransformHelper.html", ""],
            [2, 0, "Vector3", "UnityEngine/struct.Vector3.html", "A 3D vector."]
        ],
        "m": [
            [6, 2, "Translate", "method.Translate", "Moves the transform."],
            [6, 3, "Translate", "method.Translate", ""],
            [7, 4, "magnitude", "prop.magnitude", "Length of the vector."]
        ]
    }"#;

    fn index() -> Index {
        Index::parse(INDEX).unwrap()
    }

    fn names(results: &[SearchResult]) -> Vec<String> {
        results.iter().map(|result| format!("{}{}", result.path, result.name)).collect()
    }

    #[test]
    fn exact_match_comes_first() {
        let results = index().search("Transform", "../");

        assert_eq!(names(&results), ["UnityEngine.Transform", "UnityEngine.UI.TransformHelper"]);
        assert_eq!(results[0].href, "../UnityEngine/class.Transform.html");
        assert_eq!(results[0].description, "Position and rotation.");
    }

    #[test]
    fn a_dotted_path_searches_members_of_the_matching_type() {
        let results = index().search("transform.translate", "");

        // The class `Transform` ranks above `TransformHelper`, which only starts with it.
        assert_eq!(
            names(&results),
            ["UnityEngine.Transform.Translate", "UnityEngine.UI.TransformHelper.Translate"]
        );
        assert_eq!(results[0].href, "UnityEngine/class.Transform.html#method.Translate");
        assert_eq!(results[0].description, "Moves the transform.");
    }

    #[test]
    fn a_kind_filter_limits_the_search() {
        let index = index();

        assert_eq!(names(&index.search("struct:vec", "")), ["UnityEngine.Vector3"]);
        assert_eq!(names(&index.search("namespace: unityengine", ""))[0], "UnityEngine");
        assert_eq!(index.search("property:mag", "").len(), 1);
        // A word that is not a kind is searched for as text.
        assert!(index.search("nothing:transform", "").is_empty());
    }

    #[test]
    fn namespaces_show_their_parent_as_the_path() {
        let results = index().search("ui", "");

        assert_eq!(results[0].path, "UnityEngine.");
        assert_eq!(results[0].name, "UI");
    }

    #[test]
    fn an_empty_or_unmatched_query_has_no_results() {
        let index = index();

        assert!(index.search("   ", "").is_empty());
        assert!(index.search("zzzz", "").is_empty());
    }

    #[test]
    fn results_are_capped_and_counted() {
        let rows: Vec<String> = (0..250)
            .map(|number| format!("[1, 0, \"Item{number}\", \"item{number}.html\", \"\"]"))
            .collect();
        let json = format!("{{\"ns\": [\"UnityEngine\"], \"t\": [{}], \"m\": []}}", rows.join(","));
        let results = Index::parse(&json).unwrap().search("item", "");

        assert_eq!(results.len(), 200);
        assert_eq!(count_label(&results), "200+");
        assert_eq!(count_label(&results[..3]), "3");
    }

    #[test]
    fn score_orders_exact_prefix_and_inner_matches() {
        assert_eq!(score("list", "list"), 0.0);
        assert_eq!(score("listing", "list"), 1.0);
        assert_eq!(score("ilist", "list"), 2.01);
        assert_eq!(score("abc", "xyz"), -1.0);
    }

    #[test]
    fn paths_can_wrap_after_dots_and_commas() {
        assert_eq!(
            wrap_points("UnityEngine.UI.Button"),
            [("UnityEngine.", true), ("UI.", true), ("Button", false)]
        );
        assert_eq!(wrap_points("a..b"), [("a.", true), (".", true), ("b", false)]);
        assert_eq!(wrap_points("a."), [("a.", true)]);
        assert_eq!(wrap_points(""), Vec::<(&str, bool)>::new());
    }
}
