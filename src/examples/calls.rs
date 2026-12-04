//! Finding calls to a member inside example code and splitting their arguments.

/// A call to the member inside example code.
pub(super) struct Call {
    /// Byte range of the argument text (between the parentheses).
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) arguments: Vec<String>,
    /// The call names explicit generic arguments, like `Instantiate<GameObject>(x)`.
    pub(super) generic: bool,
}

/// Index of the `)` matching the `(` at `open`, skipping strings, chars and comments.
pub(super) fn find_close(code: &str, open: usize) -> Option<usize> {
    let bytes = code.as_bytes();
    let mut depth = 0i32;
    let mut index = open;
    while index < bytes.len() {
        match bytes[index] {
            b'"' | b'\'' => {
                let quote = bytes[index];
                index += 1;
                while index < bytes.len() && bytes[index] != quote {
                    if bytes[index] == b'\\' {
                        index += 1;
                    }
                    index += 1;
                }
            }
            b'/' if bytes.get(index + 1) == Some(&b'/') => {
                while index < bytes.len() && bytes[index] != b'\n' {
                    index += 1;
                }
                continue;
            }
            b'/' if bytes.get(index + 1) == Some(&b'*') => {
                index += 2;
                while index + 1 < bytes.len() && !(bytes[index] == b'*' && bytes[index + 1] == b'/')
                {
                    index += 1;
                }
                index += 1;
            }
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => {}
        }
        index += 1;
    }
    None
}

/// Split call arguments at top-level commas (strings, brackets and braces respected).
pub(super) fn split_args(text: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for character in text.chars() {
        if let Some(quote_character) = quote {
            current.push(character);
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == quote_character {
                quote = None;
            }
            continue;
        }
        match character {
            '"' | '\'' => quote = Some(character),
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(current.trim().to_string());
                current.clear();
                continue;
            }
            _ => {}
        }
        current.push(character);
    }
    if !current.trim().is_empty() {
        parts.push(current.trim().to_string());
    }
    parts
}

/// Calls to `name` in `code`: member calls (`x.Name(`), constructor calls (`new Name(`) for
/// `is_constructor`, and bare calls, but not declarations such as `void Name(`.
pub(super) fn find_calls(code: &str, name: &str, is_constructor: bool) -> Vec<Call> {
    let mut calls = Vec::new();
    for (position, _) in code.match_indices(name) {
        let boundary = code[..position]
            .chars()
            .last()
            .is_none_or(|character| !(character.is_alphanumeric() || character == '_'));
        let mut after = &code[position + name.len()..];
        // Explicit generic arguments (`Instantiate<GameObject>(`) are skipped over.
        let mut generic_len = 0;
        if after.starts_with('<') {
            let mut depth = 0;
            for (position, character) in after.char_indices() {
                match character {
                    '<' => depth += 1,
                    '>' => {
                        depth -= 1;
                        if depth == 0 {
                            generic_len = position + 1;
                            break;
                        }
                    }
                    '(' | ';' | '{' => break,
                    _ => {}
                }
            }
            after = &after[generic_len..];
        }
        let rest = after.trim_start();
        if !boundary
            || !rest.starts_with('(')
            || (generic_len == 0 && code[position + name.len()..].starts_with('<'))
        {
            continue;
        }
        let before = code[..position].trim_end();
        let is_call = if is_constructor {
            before.ends_with("new")
        } else {
            match before.chars().last() {
                Some('.') => true,
                Some(character)
                    if character.is_alphanumeric()
                        || character == '_'
                        || character == '>'
                        || character == ']' =>
                {
                    false
                }
                _ => true,
            }
        };
        if !is_call {
            continue;
        }
        let open = position + name.len() + generic_len + (after.len() - rest.len());
        let Some(close) = find_close(code, open) else {
            continue;
        };
        calls.push(Call {
            start: open + 1,
            end: close,
            arguments: split_args(&code[open + 1..close]),
            generic: generic_len > 0,
        });
    }
    calls
}

/// Split a `name: value` named argument.
pub(super) fn named_arg(arg: &str) -> Option<(&str, &str)> {
    let (name, value) = arg.split_once(':')?;
    let name = name.trim();
    (!name.is_empty()
        && name.chars().all(|character| character.is_alphanumeric() || character == '_')
        && !value.starts_with(':'))
    .then_some((name, value.trim()))
}
