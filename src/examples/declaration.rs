//! Parsing of C# declarations as Unity prints them (`public void Move(Vector3 delta);`).

pub(super) const MODIFIERS: &[&str] = &[
    "public",
    "protected",
    "internal",
    "private",
    "static",
    "readonly",
    "const",
    "virtual",
    "override",
    "abstract",
    "sealed",
    "extern",
    "unsafe",
    "new",
    "async",
    "partial",
    "implicit",
    "explicit",
];

#[derive(Debug, PartialEq)]
pub(super) struct Param {
    pub(super) type_name: String,
    pub(super) name: String,
    pub(super) optional: bool,
    pub(super) modifier: Option<String>,
}

#[derive(Debug, PartialEq)]
pub(super) struct Declaration {
    pub(super) is_static: bool,
    pub(super) return_type: Option<String>,
    pub(super) name: String,
    pub(super) params: Option<Vec<Param>>,
}

/// Split at `separator` characters that are outside `<>`, `()` and `[]`.
pub(super) fn split_top(text: &str, separator: char) -> Vec<String> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut current = String::new();
    for character in text.chars() {
        match character {
            '<' | '(' | '[' => depth += 1,
            '>' | ')' | ']' => depth -= 1,
            _ => {}
        }
        let split = depth == 0
            && (character == separator || (separator == ' ' && character.is_whitespace()));
        if split {
            if !current.trim().is_empty() {
                parts.push(current.trim().to_string());
            }
            current.clear();
        } else {
            current.push(character);
        }
    }
    if !current.trim().is_empty() {
        parts.push(current.trim().to_string());
    }
    parts
}

pub(super) fn parse_param(text: &str) -> Option<Param> {
    let (left, right) = match text.find('=') {
        Some(index) if !text[..index].contains('(') => (&text[..index], Some(&text[index + 1..])),
        _ => (text, None),
    };
    let mut tokens = split_top(left, ' ');
    let name = tokens.pop()?;
    let mut modifier = None;
    if let Some(first) = tokens.first()
        && matches!(first.as_str(), "ref" | "out" | "in" | "params" | "this")
    {
        modifier = Some(tokens.remove(0));
    }
    if tokens.is_empty() {
        return None;
    }
    Some(Param {
        type_name: tokens.join(" "),
        name,
        optional: right.is_some(),
        modifier,
    })
}

/// Parse one C# declaration as shown on Unity pages.
pub(super) fn parse_declaration(text: &str) -> Option<Declaration> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = text.trim().trim_end_matches(';').trim().to_string();
    // Obsolete notices can precede the declaration in the same block; the declaration is last.
    let starts_with_modifier =
        text.split_whitespace().next().is_some_and(|token| MODIFIERS.contains(&token));
    let text = if starts_with_modifier {
        text
    } else {
        ["public ", "protected ", "internal ", "private "]
            .iter()
            .filter_map(|modifier| text.rfind(modifier))
            .max()
            .map(|index| text[index..].to_string())
            .unwrap_or(text)
    };
    let text = match text.find('{') {
        Some(index) => text[..index].trim().to_string(),
        None => text,
    };
    let (head, params) = match text.find('(') {
        Some(open) => {
            let mut depth = 0;
            let mut close = None;
            for (index, character) in text.char_indices().skip_while(|(index, _)| *index < open) {
                match character {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            close = Some(index);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let close = close?;
            let list: Option<Vec<Param>> = split_top(&text[open + 1..close], ',')
                .iter()
                .map(|part| parse_param(part))
                .collect();
            (text[..open].trim().to_string(), Some(list?))
        }
        None => (text.clone(), None),
    };
    if head.contains('<') && params.is_some()
        || head.contains("operator")
        || head.contains("event ")
    {
        return None;
    }
    // Indexers (	his[int]) are not named members.
    if head.contains('[') && head.contains("this") {
        return None;
    }
    let mut tokens = split_top(&head, ' ');
    let mut is_static = false;
    tokens.retain(|token| {
        if token == "static" {
            is_static = true;
        }
        !MODIFIERS.contains(&token.as_str())
    });
    match tokens.len() {
        1 => Some(Declaration {
            is_static,
            return_type: None,
            name: tokens.remove(0),
            params,
        }),
        2 => {
            let name = tokens.remove(1);
            Some(Declaration {
                is_static,
                return_type: Some(tokens.remove(0)),
                name,
                params,
            })
        }
        _ => None,
    }
}

/// True for names like `NativeArray_1` (generic types we cannot instantiate honestly).
pub(super) fn is_generic_name(name: &str) -> bool {
    name.rsplit_once('_').is_some_and(|(_, tail)| {
        !tail.is_empty() && tail.chars().all(|character| character.is_ascii_digit())
    })
}

/// A declaration whose return or parameter types mention a type parameter (`T`, `TKey`, ...).
/// Unity prints generic methods without their `<T>`, so this is read from the types.
pub(super) fn is_generic_declaration(declaration: &Declaration) -> bool {
    const TYPE_PARAMETERS: &[&str] = &["T", "T1", "T2", "TKey", "TValue", "TResult", "TSource"];
    let mentions = |type_name: &str| {
        type_name
            .split(|character: char| !(character.is_alphanumeric() || character == '_'))
            .any(|token| TYPE_PARAMETERS.contains(&token))
    };
    declaration.return_type.as_deref().is_some_and(mentions)
        || declaration.params.iter().flatten().any(|param| mentions(&param.type_name))
}
