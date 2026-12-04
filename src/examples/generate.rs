//! Examples built from a declaration alone.

use super::builder::Builder;
use super::declaration::{Declaration, is_generic_name, parse_declaration};
use crate::kind::{Section, TypeKind};
use crate::model::{Model, TypeEntry};
use std::collections::BTreeSet;
use std::fmt::Write as _;

/// Build an example for one member declaration, or `None` when it cannot be done honestly.
pub fn member_example(
    model: &Model,
    type_entry: &TypeEntry,
    section: Section,
    signature: &str,
) -> Option<String> {
    if matches!(
        section,
        Section::Messages
            | Section::Operators
            | Section::Events
            | Section::Delegates
            | Section::Variants
    ) || type_entry.kind == TypeKind::Enum
        || is_generic_name(&type_entry.name)
    {
        return None;
    }
    let declaration = parse_declaration(signature)?;
    let mut builder = Builder {
        model,
        editor: type_entry.namespace.starts_with("UnityEditor"),
        usings: BTreeSet::new(),
        fields: Vec::new(),
        setup_lines: Vec::new(),
    };
    builder.use_namespace(&type_entry.namespace);
    let statements = call_statements(&mut builder, type_entry, &declaration)?;
    Some(assemble(&mut builder, &statements))
}

/// The statements that use the member: a call, a property read, a constructor call, or the
/// `if (TryX(..., out T x))` idiom. Fields and locals the statements need go into `builder`.
pub(super) fn call_statements(
    builder: &mut Builder,
    type_entry: &TypeEntry,
    declaration: &Declaration,
) -> Option<Vec<String>> {
    let is_ctor = declaration.return_type.is_none()
        && declaration.name == type_entry.name.rsplit('.').next().unwrap_or(&type_entry.name);
    if declaration.return_type.is_none() && !is_ctor {
        return None;
    }
    // `bool TryX(..., out T x)` reads best as `if (TryX(..., out T x)) { use x }`.
    let try_pattern = !is_ctor
        && declaration.return_type.as_deref() == Some("bool")
        && declaration.name.starts_with("Try")
        && declaration
            .params
            .iter()
            .flatten()
            .any(|param| param.modifier.as_deref() == Some("out"));
    let mut out_locals = Vec::new();
    let mut arguments = Vec::new();
    for param in declaration.params.iter().flatten() {
        if param.optional || matches!(param.modifier.as_deref(), Some("params")) {
            continue;
        }
        let arg = builder.argument(param)?;
        if try_pattern && param.modifier.as_deref() == Some("out") {
            builder.setup_lines.pop();
            let local = arg.trim_start_matches("out ").to_string();
            arguments.push(format!("out {} {local}", param.type_name));
            out_locals.push(local);
        } else {
            arguments.push(arg);
        }
    }
    let call_args = arguments.join(", ");
    if is_ctor {
        let chain = builder.model.chain(&type_entry.stem);
        if chain.contains(&"Component") || chain.contains(&"ScriptableObject") {
            return None;
        }
        return Some(vec![
            format!("var instance = new {}({call_args});", type_entry.name),
            "Debug.Log(instance);".into(),
        ]);
    }
    let receiver_expression = if declaration.is_static {
        type_entry.name.clone()
    } else {
        builder.receiver(type_entry)
    };
    // Members of the example class itself need no `this.`.
    let prefix = if receiver_expression == "this" {
        String::new()
    } else {
        format!("{receiver_expression}.")
    };
    let name = &declaration.name;
    Some(match (&declaration.params, declaration.return_type.as_deref()?) {
        (Some(_), _) if try_pattern => vec![
            format!("if ({prefix}{name}({call_args}))"),
            "{".into(),
            format!("    Debug.Log({});", out_locals[0]),
            "}".into(),
        ],
        (Some(_), "void") => vec![format!("{prefix}{name}({call_args});")],
        (Some(_), _) => {
            vec![format!("var result = {prefix}{name}({call_args});"), "Debug.Log(result);".into()]
        }
        (None, _) => vec![format!("var value = {prefix}{name};"), "Debug.Log(value);".into()],
    })
}

/// Wrap statements in the example program: `using` lines, then an `Example` class (a static
/// class with a menu item for `UnityEditor` types), the fields, and a `Start` or `Run` body.
pub(super) fn assemble(builder: &mut Builder, statements: &[String]) -> String {
    let mut out = String::from("using UnityEngine;\n");
    if builder.editor {
        builder.usings.insert("UnityEditor".into());
    }
    for namespace in &builder.usings {
        let _ = writeln!(out, "using {namespace};");
    }
    out.push('\n');
    if builder.editor {
        out.push_str("public static class Example\n{\n    [MenuItem(\"Example/Run\")]\n    static void Run()\n    {\n");
    } else {
        out.push_str("public class Example : MonoBehaviour\n{\n");
        for field in &builder.fields {
            let _ = writeln!(out, "    {field}");
        }
        if !builder.fields.is_empty() {
            out.push('\n');
        }
        out.push_str("    void Start()\n    {\n");
    }
    for line in builder.setup_lines.iter().chain(statements) {
        let _ = writeln!(out, "        {line}");
    }
    out.push_str("    }\n}\n");
    out
}
