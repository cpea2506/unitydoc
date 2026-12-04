//! What an example needs while it is built: namespaces, fields, setup lines, and the literal
//! for each parameter type.

use super::declaration::Param;
use crate::kind::TypeKind;
use crate::model::{Model, TypeEntry};
use std::collections::BTreeSet;

/// Names we must not reuse for fields or locals (they exist on `MonoBehaviour` or are used by the template).
pub(super) const RESERVED: &[&str] = &[
    "transform",
    "gameObject",
    "name",
    "tag",
    "enabled",
    "hideFlags",
    "target",
    "value",
    "result",
    "instance",
];

/// Collects what the example needs while it is being built.
pub(super) struct Builder<'a> {
    pub(super) model: &'a Model,
    pub(super) editor: bool,
    pub(super) usings: BTreeSet<String>,
    pub(super) fields: Vec<String>,
    pub(super) setup_lines: Vec<String>,
}

impl<'a> Builder<'a> {
    pub(super) fn use_namespace(&mut self, namespace: &str) {
        if !namespace.is_empty() && namespace != "UnityEngine" {
            self.usings.insert(namespace.to_string());
        }
    }

    pub(super) fn field_name(name: &str) -> String {
        if RESERVED.contains(&name) {
            format!("{name}Value")
        } else {
            name.to_string()
        }
    }

    /// Find a documented type by the short name used in signatures; prefer `UnityEngine`.
    pub(super) fn resolve(&self, name: &str) -> Option<&'a TypeEntry> {
        let short = name.rsplit('.').next()?;
        let candidates = self.model.by_short_name.get(short)?;
        let pick = candidates
            .iter()
            .find(|index| self.model.types[**index].namespace == "UnityEngine")
            .or_else(|| candidates.first())?;
        Some(&self.model.types[*pick])
    }

    /// Expression for a value of type `type_entry`, adding fields, locals or usings as needed.
    pub(super) fn literal(&mut self, type_text: &str, name: &str) -> Option<String> {
        let type_text = type_text.trim().trim_start_matches("System.");
        if type_text.ends_with('?') {
            return Some("null".into());
        }
        if let Some(inner) = type_text.strip_suffix("[]") {
            if let Some(lit) = self.simple_literal(inner) {
                return Some(format!("new {inner}[] {{ {lit} }}"));
            }
            self.resolve(inner)?;
            return Some(format!("new {inner}[0]"));
        }
        if let Some(inner) = type_text.strip_prefix("List<").and_then(|rest| rest.strip_suffix('>'))
        {
            if self.simple_literal(inner).is_none() && self.resolve(inner).is_none() {
                return None;
            }
            self.usings.insert("System.Collections.Generic".into());
            return Some(format!("new List<{inner}>()"));
        }
        if let Some(lit) = self.simple_literal(type_text) {
            return Some(lit);
        }
        if type_text.contains('<') {
            return None;
        }
        let found = self.resolve(type_text)?;
        self.use_namespace(&found.namespace);
        let tname = found.name.clone();
        match found.kind {
            TypeKind::Enum => {
                let first = found.members.first()?;
                Some(format!("{tname}.{}", first.name))
            }
            TypeKind::Struct => Some(format!("default({tname})")),
            TypeKind::Class | TypeKind::Interface => {
                let chain = self.model.chain(&found.stem);
                if !self.editor && chain.contains(&"Component") {
                    Some(format!("GetComponent<{tname}>()"))
                } else if chain.contains(&"ScriptableObject") {
                    Some(format!("ScriptableObject.CreateInstance<{tname}>()"))
                } else {
                    let field = Self::field_name(name);
                    if self.editor {
                        self.setup_lines.push(format!("{tname} {field} = default;"));
                    } else if !self
                        .fields
                        .iter()
                        .any(|existing| existing.ends_with(&format!(" {field};")))
                    {
                        self.fields.push(format!("public {tname} {field};"));
                    }
                    Some(field)
                }
            }
        }
    }

    /// Literals that need no model lookup.
    pub(super) fn simple_literal(&mut self, type_text: &str) -> Option<String> {
        let editor = self.editor;
        Some(
            match type_text {
                "int" | "short" | "sbyte" | "byte" | "ushort" => "1",
                "uint" => "1u",
                "long" => "1L",
                "ulong" => "1UL",
                "float" => "1f",
                "double" => "1.0",
                "decimal" => "1m",
                "bool" => "true",
                "string" => "\"text\"",
                "char" => "'a'",
                "object" => "null",
                "Vector2" => "Vector2.zero",
                "Vector3" => "Vector3.zero",
                "Vector4" => "Vector4.zero",
                "Vector2Int" => "Vector2Int.zero",
                "Vector3Int" => "Vector3Int.zero",
                "Quaternion" => "Quaternion.identity",
                "Color" => "Color.white",
                "Color32" => "new Color32(255, 255, 255, 255)",
                "Rect" => "new Rect(0, 0, 1, 1)",
                "Bounds" => "new Bounds(Vector3.zero, Vector3.one)",
                "Matrix4x4" => "Matrix4x4.identity",
                "Ray" => "new Ray(Vector3.zero, Vector3.forward)",
                "LayerMask" => "~0",
                "GameObject" if editor => "Selection.activeGameObject",
                "Transform" if editor => "Selection.activeTransform",
                "GameObject" => "gameObject",
                "Transform" => "transform",
                "Object" | "Component" | "Behaviour" | "MonoBehaviour" if !editor => "this",
                // `System.Type`; a documented nested type also called `Type` must not win.
                "Type" => "typeof(Transform)",
                "Action" => {
                    self.usings.insert("System".into());
                    "() => { }"
                }
                _ => return None,
            }
            .to_string(),
        )
    }

    /// Call argument for a required parameter.
    pub(super) fn argument(&mut self, param: &Param) -> Option<String> {
        match param.modifier.as_deref() {
            Some("out") => {
                let local = Self::field_name(&param.name);
                self.resolve_or_builtin(&param.type_name)?;
                self.setup_lines.push(format!("{} {local};", param.type_name));
                Some(format!("out {local}"))
            }
            Some("ref") => {
                let local = Self::field_name(&param.name);
                let init = self.literal(&param.type_name, &param.name)?;
                self.setup_lines.push(format!("{} {local} = {init};", param.type_name));
                Some(format!("ref {local}"))
            }
            _ => self.literal(&param.type_name, &param.name),
        }
    }

    /// Check that a type name is one we know (builtin or documented) and add its namespace.
    pub(super) fn resolve_or_builtin(&mut self, type_text: &str) -> Option<()> {
        let type_text = type_text.trim_end_matches("[]");
        if self.simple_literal(type_text).is_some() {
            return Some(());
        }
        let found = self.resolve(type_text)?;
        self.use_namespace(&found.namespace);
        Some(())
    }

    /// The expression that provides an instance of `type_entry` for instance members.
    pub(super) fn receiver(&mut self, type_entry: &TypeEntry) -> String {
        let name = type_entry.name.clone();
        self.use_namespace(&type_entry.namespace);
        let editor = self.editor;
        match type_entry.stem.as_str() {
            "Transform" if !editor => return "transform".into(),
            "GameObject" if !editor => return "gameObject".into(),
            "Transform" => return "Selection.activeTransform".into(),
            "GameObject" => return "Selection.activeGameObject".into(),
            _ => {}
        }
        if !editor && self.model.chain("MonoBehaviour").contains(&type_entry.stem.as_str()) {
            return "this".into();
        }
        let chain = self.model.chain(&type_entry.stem);
        if !editor && chain.contains(&"Component") {
            self.setup_lines.push(format!("var target = GetComponent<{name}>();"));
        } else if chain.contains(&"ScriptableObject") {
            self.setup_lines
                .push(format!("var target = ScriptableObject.CreateInstance<{name}>();"));
        } else if type_entry.kind == TypeKind::Struct || editor {
            self.setup_lines.push(format!("{name} target = default;"));
        } else {
            self.fields.push(format!("public {name} target;"));
        }
        "target".into()
    }
}
