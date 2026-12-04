//! Adapting an official example of another overload to a different signature.

use super::builder::Builder;
use super::calls::{Call, find_calls, named_arg};
use super::declaration::{Param, is_generic_name, parse_declaration};
use super::pool::Donor;
use crate::kind::Section;
use crate::model::{Model, TypeEntry};
use std::collections::BTreeSet;

/// Same logic as an existing official example, different arguments: take the example of
/// another overload of the same member and swap the call's arguments for ones that fit
/// `target_signature`. Arguments with the same name and type are carried over; the rest are
/// filled with ordinary literals. `donors` are nearest first.
/// Returns `None` when nothing fits without inventing fields or locals.
pub fn adapt_example(
    model: &Model,
    type_entry: &TypeEntry,
    section: Section,
    target_signature: &str,
    donors: &[Donor],
) -> Option<String> {
    if matches!(
        section,
        Section::Messages
            | Section::Operators
            | Section::Events
            | Section::Delegates
            | Section::Variants
    ) || is_generic_name(&type_entry.name)
    {
        return None;
    }
    let target = parse_declaration(target_signature)?;
    let target_params = target.params.as_ref()?;
    let short = type_entry.name.rsplit('.').next().unwrap_or(&type_entry.name);
    let is_constructor = target.return_type.is_none() && target.name == short;
    for donor in donors {
        let Some(donor_declaration) = parse_declaration(&donor.signature) else {
            continue;
        };
        let Some(donor_params) = donor_declaration.params.as_ref() else {
            continue;
        };
        if donor_declaration.name != target.name {
            continue;
        }

        for code in &donor.codes {
            let member = (target.name.as_str(), is_constructor);
            if let Some(adapted) =
                adapt_code(model, type_entry, code, member, donor_params, target_params)
            {
                return Some(adapted);
            }
        }
    }

    None
}

/// Rewrite the calls to a member in one official example so they fit `target_params`.
/// Only whole programs are adapted, and only when no new field or local is needed.
/// `member` is the member's name and whether it is a constructor.
fn adapt_code(
    model: &Model,
    type_entry: &TypeEntry,
    code: &str,
    member: (&str, bool),
    donor_params: &[Param],
    target_params: &[Param],
) -> Option<String> {
    if !code.contains("class ") && !code.contains("struct ") {
        return None;
    }

    let calls = find_calls(code, member.0, member.1);
    if calls.is_empty() {
        return None;
    }

    let mut builder = Builder {
        model,
        editor: type_entry.namespace.starts_with("UnityEditor"),
        usings: BTreeSet::new(),
        fields: Vec::new(),
        setup_lines: Vec::new(),
    };
    let edits: Vec<(usize, usize, String)> = calls
        .iter()
        .map(|call| {
            adapt_call(&mut builder, call, donor_params, target_params)
                .map(|arguments| (call.start, call.end, arguments))
        })
        .collect::<Option<_>>()?;
    if !builder.fields.is_empty() || !builder.setup_lines.is_empty() {
        return None;
    }

    let adapted = apply_edits(code, &edits, &builder.usings);

    (adapted != code).then_some(adapted)
}
/// New argument text for one call: what the donor overload passed is carried over where this
/// overload has a parameter of the same name and type; the rest get ordinary literals.
/// `None` when an argument cannot be built without a field or local.
pub(super) fn adapt_call(
    builder: &mut Builder,
    call: &Call,
    donor_params: &[Param],
    target_params: &[Param],
) -> Option<String> {
    // What the donor passed, by parameter.
    let mut passed: Vec<(&Param, &str)> = Vec::new();
    for (index, arg) in call.arguments.iter().enumerate() {
        if let Some((name, value)) = named_arg(arg) {
            passed.push((donor_params.iter().find(|param| param.name == name)?, value));
        } else {
            passed.push((donor_params.get(index)?, arg));
        }
    }
    let mut new_args = Vec::new();
    let mut skipped_optional = false;
    for target_param in target_params {
        if matches!(target_param.modifier.as_deref(), Some("params")) {
            continue;
        }
        let carried = passed
            .iter()
            .find(|(donor_param, _)| {
                donor_param.name == target_param.name
                    && donor_param.type_name == target_param.type_name
                    && donor_param.modifier == target_param.modifier
            })
            .map(|(_, passed_value)| (*passed_value).to_string());
        let value = match carried {
            Some(carried_value) => carried_value,
            None if target_param.optional => {
                skipped_optional = true;
                continue;
            }
            None if target_param.modifier.is_some() => return None,
            None => builder.literal(&target_param.type_name, &target_param.name)?,
        };
        let value = match target_param.modifier.as_deref() {
            Some(modifier) if carried_has_modifier(&value, modifier) => value,
            Some(modifier) => format!("{modifier} {value}"),
            None => value,
        };
        new_args.push(if skipped_optional && target_param.optional {
            format!("{}: {value}", target_param.name)
        } else {
            value
        });
    }
    Some(new_args.join(", "))
}

/// Replace the argument ranges in `code` and add any `using` lines the new arguments need
/// after the existing ones.
pub(super) fn apply_edits(
    code: &str,
    edits: &[(usize, usize, String)],
    usings: &BTreeSet<String>,
) -> String {
    let mut out = code.to_string();
    for (start, end, text) in edits.iter().rev() {
        out.replace_range(*start..*end, text);
    }
    let missing: Vec<String> = usings
        .iter()
        .filter(|namespace| !out.contains(&format!("using {namespace};")))
        .map(|namespace| format!("using {namespace};"))
        .collect();
    if !missing.is_empty() {
        let insert_at = out
            .lines()
            .take_while(|line| {
                line.trim().is_empty() || line.starts_with("using ") || line.starts_with("//")
            })
            .map(|line| line.len() + 1)
            .sum::<usize>()
            .min(out.len());
        out.insert_str(insert_at, &format!("{}\n", missing.join("\n")));
    }
    out
}

/// True when a carried-over argument already starts with its `ref`/`out` keyword.
pub(super) fn carried_has_modifier(value: &str, modifier: &str) -> bool {
    value.trim_start().starts_with(&format!("{modifier} "))
}
