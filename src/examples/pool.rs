//! Official examples found elsewhere in the same type: reuse as written, or as donors to adapt.

use super::calls::find_calls;
use super::declaration::{Declaration, is_generic_declaration, parse_declaration};
use crate::model::TypeEntry;

/// Example codes (`<pre class="codeExampleCS">`) found in raw page HTML by plain scanning, much
/// cheaper than building a DOM; used to gather examples from the other pages of a type.
pub fn extract_example_codes(html: &str) -> Vec<String> {
    const OPEN: &str = "<pre class=\"codeExampleCS\">";
    let mut codes = Vec::new();
    let mut rest = html;
    while let Some(start) = rest.find(OPEN) {
        let after = &rest[start + OPEN.len()..];
        let Some(end) = after.find("</pre>") else {
            break;
        };
        let inner = &after[..end];
        let mut text = String::new();
        let mut chars = inner.chars();
        while let Some(character) = chars.next() {
            if character == '<' {
                let tag: String =
                    chars.by_ref().take_while(|character| *character != '>').collect();
                if tag.trim_start().starts_with("br") {
                    text.push('\n');
                }
            } else {
                text.push(character);
            }
        }
        let text = text
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&#39;", "'")
            .replace("&amp;", "&");
        codes.push(text.trim_matches(['\n', '\r']).to_string());
        rest = &after[end..];
    }
    codes
}

/// An official example to adapt: the signature of the overload it calls, and its code.
pub struct Donor {
    pub signature: String,
    pub codes: Vec<String>,
}

/// An official example found elsewhere in the same type, with the page it came from.
pub struct PoolEntry {
    pub code: String,
    /// File stem of the page that holds it.
    pub source: String,
}

/// Overload signatures (by index into `siblings`) that a call with `argument_count` arguments can fit.
pub(super) fn fitting(
    siblings: &[(&String, Declaration)],
    argument_count: usize,
    generic: bool,
) -> Vec<usize> {
    siblings
        .iter()
        .enumerate()
        .filter(|(_, (_, declaration))| {
            // A call with explicit generic arguments only fits a generic overload.
            if generic && !is_generic_declaration(declaration) {
                return false;
            }
            let params = declaration.params.as_deref().unwrap_or(&[]);
            let required = params
                .iter()
                .filter(|param| !param.optional && param.modifier.as_deref() != Some("params"))
                .count();
            argument_count >= required && argument_count <= params.len()
        })
        .map(|(index, _)| index)
        .collect()
}

/// An official example elsewhere in the type that calls exactly this overload: at least one
/// call whose argument count fits this signature and no other sibling. Examples from the
/// member's own page win, then the type's page, then other members, then shorter code.
pub fn exact_example<'p>(
    sibling_signatures: &[String],
    target_signature: &str,
    type_entry: &TypeEntry,
    member_stem: &str,
    pool: &'p [PoolEntry],
) -> Option<&'p PoolEntry> {
    let target = parse_declaration(target_signature)?;
    let short = type_entry.name.rsplit('.').next().unwrap_or(&type_entry.name);
    let is_constructor = target.return_type.is_none() && target.name == short;
    let siblings: Vec<(&String, Declaration)> = sibling_signatures
        .iter()
        .filter_map(|signature| {
            parse_declaration(signature).map(|declaration| (signature, declaration))
        })
        .filter(|(_, declaration)| declaration.name == target.name && declaration.params.is_some())
        .collect();
    let own_index =
        siblings.iter().position(|(signature, _)| signature.as_str() == target_signature)?;
    pool.iter()
        .filter(|entry| {
            entry.code.contains(&target.name)
                && (entry.code.contains("class ") || entry.code.contains("struct "))
        })
        .filter(|entry| {
            find_calls(&entry.code, &target.name, is_constructor)
                .iter()
                .any(|call| fitting(&siblings, call.arguments.len(), call.generic) == [own_index])
        })
        .min_by_key(|entry| {
            let rank = if entry.source == member_stem {
                0
            } else if entry.source == type_entry.stem {
                1
            } else {
                2
            };
            (rank, entry.code.len())
        })
}

/// Examples from elsewhere in the same type (`pool`) that call this member, paired with the
/// sibling overload signature they must be calling. Only unambiguous calls count: every call's
/// argument count has to fit exactly one sibling signature, and the same one throughout.
pub fn context_donors(
    sibling_signatures: &[String],
    target_signature: &str,
    type_entry: &TypeEntry,
    pool: &[PoolEntry],
) -> Vec<Donor> {
    let Some(target) = parse_declaration(target_signature) else {
        return Vec::new();
    };
    let short = type_entry.name.rsplit('.').next().unwrap_or(&type_entry.name);
    let is_constructor = target.return_type.is_none() && target.name == short;
    let siblings: Vec<(&String, Declaration)> = sibling_signatures
        .iter()
        .filter_map(|signature| {
            parse_declaration(signature).map(|declaration| (signature, declaration))
        })
        .filter(|(_, declaration)| declaration.name == target.name && declaration.params.is_some())
        .collect();
    let mut donors = Vec::new();
    for entry in pool {
        let code = &entry.code;
        if !code.contains(&target.name) || (!code.contains("class ") && !code.contains("struct ")) {
            continue;
        }
        let calls = find_calls(code, &target.name, is_constructor);
        if calls.is_empty() {
            continue;
        }
        let mut chosen: Option<usize> = None;
        let mut consistent = true;
        for call in &calls {
            let argument_count = call.arguments.len();
            let fits = fitting(&siblings, argument_count, call.generic);
            if fits.len() != 1 || chosen.is_some_and(|chosen_index| chosen_index != fits[0]) {
                consistent = false;
                break;
            }
            chosen = Some(fits[0]);
        }
        if let (true, Some(index)) = (consistent, chosen) {
            donors.push(Donor {
                signature: siblings[index].0.clone(),
                codes: vec![code.clone()],
            });
        }
    }
    donors
}
