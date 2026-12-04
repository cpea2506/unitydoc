//! Converts Unity page HTML into sanitized rustdoc-friendly HTML.
//!
//! Only whitelisted tags survive; site chrome (scripts, forms, buttons) is
//! dropped. Links resolve through the model's link table; Manual links become
//! absolute docs.unity3d.com URLs (the Manual is not part of this site);
//! unresolvable links fall back to plain text. Text is never reworded.

use crate::images::{Images, is_media};
use crate::model::Model;
use crate::unity_html::{children_named, has_class, stem_of_href, text_of};
use scraper::{ElementRef, Node};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::Mutex;

/// Declarations longer than this many visible characters get one parameter per line.
const MAX_SINGLE_LINE_DECLARATION: usize = 90;

/// C# keywords, sorted (a test keeps it sorted).
const KEYWORDS: &[&str] = &[
    "abstract",
    "as",
    "async",
    "await",
    "base",
    "bool",
    "break",
    "byte",
    "case",
    "catch",
    "char",
    "checked",
    "class",
    "const",
    "continue",
    "decimal",
    "default",
    "delegate",
    "do",
    "double",
    "else",
    "enum",
    "event",
    "explicit",
    "extern",
    "false",
    "finally",
    "fixed",
    "float",
    "for",
    "foreach",
    "get",
    "goto",
    "if",
    "implicit",
    "in",
    "int",
    "interface",
    "internal",
    "is",
    "lock",
    "long",
    "namespace",
    "new",
    "null",
    "object",
    "operator",
    "out",
    "override",
    "params",
    "private",
    "protected",
    "public",
    "readonly",
    "ref",
    "return",
    "sbyte",
    "sealed",
    "set",
    "short",
    "sizeof",
    "static",
    "string",
    "struct",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "typeof",
    "uint",
    "ulong",
    "unchecked",
    "unsafe",
    "ushort",
    "using",
    "var",
    "virtual",
    "void",
    "volatile",
    "while",
    "yield",
];

/// Tags dropped together with everything inside them (site chrome and form widgets).
const DROPPED_TAGS: &[&str] = &[
    "script",
    "style",
    "input",
    "textarea",
    "button",
    "form",
    "iframe",
    "noscript",
    "head",
    "select",
    "known_issues",
];

/// Tags kept as they are; every other tag is unwrapped and only its content stays.
const KEPT_TAGS: &[&str] = &[
    "p",
    "ul",
    "ol",
    "li",
    "table",
    "thead",
    "tbody",
    "tr",
    "th",
    "td",
    "em",
    "strong",
    "b",
    "i",
    "code",
    "sup",
    "sub",
    "blockquote",
    "dl",
    "dt",
    "dd",
    "br",
];

/// Everything conversion needs. No globals.
pub struct PageContext<'a> {
    pub model: &'a Model,
    /// Relative prefix from the current page to the site root (`../../`).
    pub root: &'a str,
    pub images: &'a Images,
    pub version: &'a str,
    /// Unresolved internal link stems with counts, for the end-of-build report.
    pub unresolved: &'a Mutex<HashMap<String, usize>>,
}

pub fn escape_html(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());

    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            other => escaped.push(other),
        }
    }

    escaped
}

/// Tiny C# tokenizer state, carried across text nodes inside one code block.
#[derive(Default)]
pub struct Highlighter {
    in_block_comment: bool,
    in_line_comment: bool,
}

impl Highlighter {
    /// Highlight `text` and append it to `output`.
    pub fn feed(&mut self, text: &str, output: &mut String) {
        let characters: Vec<char> = text.chars().collect();
        let length = characters.len();
        let mut position = 0;

        while position < length {
            if self.in_block_comment {
                let end = find_subsequence(&characters, position, "*/").map(|found| found + 2);
                let stop = end.unwrap_or(length);

                push_span(output, "comment", &characters[position..stop]);
                if end.is_some() {
                    self.in_block_comment = false;
                }
                position = stop;
                continue;
            }

            if self.in_line_comment {
                let stop = characters[position..]
                    .iter()
                    .position(|character| *character == '\n')
                    .map_or(length, |offset| position + offset);

                push_span(output, "comment", &characters[position..stop]);
                if stop < length {
                    self.in_line_comment = false;
                }
                position = stop;
                continue;
            }

            let character = characters[position];
            let next = characters.get(position + 1).copied();

            if character == '/' && next == Some('/') {
                self.in_line_comment = true;
            } else if character == '/' && next == Some('*') {
                let end = find_subsequence(&characters, position + 2, "*/").map(|found| found + 2);
                let stop = end.unwrap_or(length);

                push_span(output, "comment", &characters[position..stop]);
                self.in_block_comment = end.is_none();
                position = stop;
            } else if character == '"' {
                let mut end = position + 1;
                while end < length && characters[end] != '"' {
                    if characters[end] == '\\' {
                        end += 1;
                    }
                    end += 1;
                }
                let stop = (end + 1).min(length);

                push_span(output, "string", &characters[position..stop]);
                position = stop;
            } else if character.is_ascii_digit() && !previous_is_identifier(&characters, position) {
                let mut end = position;
                while end < length
                    && (characters[end].is_ascii_alphanumeric() || characters[end] == '.')
                {
                    end += 1;
                }

                push_span(output, "number", &characters[position..end]);
                position = end;
            } else if character.is_alphabetic() || character == '_' {
                let mut end = position;
                while end < length && (characters[end].is_alphanumeric() || characters[end] == '_')
                {
                    end += 1;
                }
                let word: String = characters[position..end].iter().collect();

                if KEYWORDS.binary_search(&word.as_str()).is_ok()
                    && !previous_is_dot(&characters, position)
                {
                    let _ = write!(output, "<span class=\"kw\">{word}</span>");
                } else {
                    output.push_str(&escape_html(&word));
                }
                position = end;
            } else {
                output.push_str(&escape_html(&character.to_string()));
                position += 1;
            }
        }
    }
}

/// Position of the first occurrence of `needle` at or after `from`.
fn find_subsequence(characters: &[char], from: usize, needle: &str) -> Option<usize> {
    let pattern: Vec<char> = needle.chars().collect();
    let last_start = characters.len().saturating_sub(pattern.len() - 1);

    (from..last_start).find(|&start| characters[start..start + pattern.len()] == pattern[..])
}

fn push_span(output: &mut String, class: &str, characters: &[char]) {
    let text: String = characters.iter().collect();

    let _ = write!(output, "<span class=\"{class}\">{}</span>", escape_html(&text));
}

fn previous_is_identifier(characters: &[char], position: usize) -> bool {
    position > 0 && (characters[position - 1].is_alphanumeric() || characters[position - 1] == '_')
}

fn previous_is_dot(characters: &[char], position: usize) -> bool {
    position > 0 && characters[position - 1] == '.'
}

/// Opening `<a>` tag for an href, or `None` when the link must become plain text.
fn open_link(href: &str, context: &PageContext) -> Option<String> {
    if href.starts_with("http://") || href.starts_with("https://") || href.starts_with("mailto:") {
        return Some(format!("<a href=\"{}\">", escape_html(href)));
    }
    if href.starts_with('#') || href.is_empty() {
        return None;
    }

    if let Some(position) = href.find("Manual/") {
        let manual_path = &href[position + "Manual/".len()..];

        return Some(format!(
            "<a href=\"https://docs.unity3d.com/{}/Documentation/Manual/{}\">",
            context.version,
            escape_html(manual_path)
        ));
    }

    if is_media(href) {
        let published = context.images.publish(href)?;

        return Some(format!("<a href=\"{}{published}\">", context.root));
    }

    let stem = stem_of_href(href)?;
    if let Some(link) = context.model.links.get(&stem) {
        Some(format!("<a class=\"{}\" href=\"{}{}\">", link.class, context.root, link.url))
    } else {
        *context.unresolved.lock().unwrap().entry(stem).or_insert(0) += 1;
        None
    }
}

/// Convert the children of `element`.
pub fn children_html(element: ElementRef<'_>, context: &PageContext, output: &mut String) {
    for child in element.children() {
        match child.value() {
            Node::Text(text) => output.push_str(&escape_html(text)),
            Node::Element(_) => {
                if let Some(child_element) = ElementRef::wrap(child) {
                    element_html(child_element, context, output);
                }
            }
            _ => {}
        }
    }
}

fn element_html(element: ElementRef<'_>, context: &PageContext, output: &mut String) {
    let tag = element.value().name();
    if DROPPED_TAGS.contains(&tag) {
        return;
    }

    match tag {
        "a" => {
            let href = element.value().attr("href").unwrap_or("");

            if let Some(opening_tag) = open_link(href, context) {
                output.push_str(&opening_tag);
                children_html(element, context, output);
                output.push_str("</a>");
            } else {
                children_html(element, context, output);
            }
        }
        "img" => image_html(element, context, output),
        "pre" => {
            if has_class(element, "codeExampleJS") {
                return;
            }
            code_block(element, context, output);
        }
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
            // Unity labels the main text "Description"; rustdoc shows it unlabeled.
            if text_of(element) == "Description" {
                return;
            }

            let heading_tag = match tag {
                "h1" | "h2" => "h4",
                "h3" | "h4" => "h5",
                _ => "h6",
            };
            let _ = write!(output, "<{heading_tag}>");
            children_html(element, context, output);
            let _ = write!(output, "</{heading_tag}>");
        }
        "td" if has_class(element, "lbl") => {
            output.push_str("<td><code>");
            children_html(element, context, output);
            output.push_str("</code></td>");
        }
        "br" => output.push_str("<br>"),
        kept if KEPT_TAGS.contains(&kept) => {
            let _ = write!(output, "<{kept}>");
            children_html(element, context, output);
            let _ = write!(output, "</{kept}>");
        }
        _ => children_html(element, context, output),
    }
}

fn image_html(element: ElementRef<'_>, context: &PageContext, output: &mut String) {
    let source = element.value().attr("src").unwrap_or("");
    let file_stem = source
        .rsplit('/')
        .next()
        .and_then(|file_name| file_name.rsplit_once('.').map(|(stem, _)| stem))
        .unwrap_or("image");
    let alt_text = element.value().attr("alt").filter(|alt| !alt.is_empty()).unwrap_or(file_stem);
    let alt_text = escape_html(alt_text);

    if let Some(published) = context.images.publish(source) {
        let _ = write!(
            output,
            "<img src=\"{}{published}\" alt=\"{alt_text}\" loading=\"lazy\" decoding=\"async\">",
            context.root
        );
    } else {
        let _ = write!(output, "<span class=\"missing-img\">[image: {alt_text}]</span>");
    }
}

/// Render a `<pre>` as a rustdoc example block, keeping links inside code.
fn code_block(pre: ElementRef<'_>, context: &PageContext, output: &mut String) {
    let mut highlighter = Highlighter::default();
    let mut body = String::new();
    code_nodes(pre, context, &mut highlighter, &mut body);

    output.push_str("<div class=\"example-wrap\"><pre class=\"rust\"><code>");
    output.push_str(body.trim_start_matches(['\n', '\r']).trim_end());
    output.push_str("</code></pre></div>");
}

fn code_nodes(
    element: ElementRef<'_>,
    context: &PageContext,
    highlighter: &mut Highlighter,
    output: &mut String,
) {
    for child in element.children() {
        match child.value() {
            Node::Text(text) => highlighter.feed(text, output),
            Node::Element(child_data) => {
                let Some(child_element) = ElementRef::wrap(child) else {
                    continue;
                };

                match child_data.name() {
                    "br" => highlighter.feed("\n", output),
                    "a" => {
                        let href = child_data.attr("href").unwrap_or("");

                        if let Some(opening_tag) = open_link(href, context) {
                            output.push_str(&opening_tag);
                            code_nodes(child_element, context, highlighter, output);
                            output.push_str("</a>");
                        } else {
                            code_nodes(child_element, context, highlighter, output);
                        }
                    }
                    _ => code_nodes(child_element, context, highlighter, output),
                }
            }
            _ => {}
        }
    }
}

/// One declaration (`div.signature-CS`) as linked, highlighted HTML.
pub fn signature_html(block: ElementRef<'_>, context: &PageContext) -> String {
    let mut highlighter = Highlighter::default();
    let mut html = String::new();

    for child in block.children() {
        match child.value() {
            Node::Text(text) => highlighter.feed(text, &mut html),
            Node::Element(child_data) => {
                let Some(child_element) = ElementRef::wrap(child) else {
                    continue;
                };

                match child_data.name() {
                    "h2" => {}
                    // The red notice (obsolete message) is shown separately, not in the code.
                    "span" if is_notice(child_data) => {}
                    "a" => {
                        let href = child_data.attr("href").unwrap_or("");
                        let link_text = escape_html(&text_of(child_element));

                        if let Some(opening_tag) = open_link(href, context) {
                            html.push_str(&opening_tag);
                            html.push_str(&link_text);
                            html.push_str("</a>");
                        } else {
                            html.push_str(&link_text);
                        }
                    }
                    // Names (member and parameter names) are not keywords.
                    _ => html.push_str(&escape_html(&child_element.text().collect::<String>())),
                }
            }
            _ => {}
        }
    }

    layout_signature(&html)
}

/// Visible text length of an HTML fragment (tags and entities counted as written text).
fn visible_length(html: &str) -> usize {
    let mut in_tag = false;
    let mut length = 0;

    for character in html.chars() {
        match character {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => length += 1,
            _ => {}
        }
    }

    length
}

/// Normalize a signature: Unity wraps signatures at arbitrary points, which the
/// browser would show as odd breaks. Collapse all whitespace, then, only when the
/// line is long, put one parameter per line like rustdoc does.
pub fn layout_signature(html: &str) -> String {
    let flat = html.split_whitespace().collect::<Vec<_>>().join(" ");
    if visible_length(&flat) <= MAX_SINGLE_LINE_DECLARATION {
        return flat;
    }

    let Some(open) = opening_parenthesis(&flat) else {
        return flat;
    };
    let Some((parameters, close)) = split_parameters(&flat, open) else {
        return flat;
    };
    if parameters.len() < 2 {
        return flat;
    }

    format!("{}(\n    {}\n){}", &flat[..open], parameters.join(",\n    "), &flat[close + 1..])
}

/// Position of the first `(` that is not inside a tag.
fn opening_parenthesis(flat: &str) -> Option<usize> {
    let mut in_tag = false;

    for (position, character) in flat.char_indices() {
        match character {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            '(' if !in_tag => return Some(position),
            _ => {}
        }
    }

    None
}

/// The top-level parameters between the `(` at `open` and its matching `)`, with the
/// position of that `)`. Commas inside generics, brackets and nested parentheses stay.
fn split_parameters(flat: &str, open: usize) -> Option<(Vec<String>, usize)> {
    let mut parameters = Vec::new();
    let mut depth = 0i32;
    let mut start = open + 1;
    let mut in_tag = false;
    let mut entity = String::new();

    for (position, character) in flat.char_indices().skip_while(|(position, _)| *position <= open) {
        match character {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if in_tag => {}
            '&' => entity.clear(),
            ';' => {
                // `&lt;` and `&gt;` are generic brackets in signature text.
                if entity == "lt" {
                    depth += 1;
                } else if entity == "gt" {
                    depth -= 1;
                }
                entity.clear();
            }
            '(' | '[' => depth += 1,
            ')' | ']' if depth == 0 => {
                let last = flat[start..position].trim();
                if !last.is_empty() {
                    parameters.push(last.to_string());
                }
                return Some((parameters, position));
            }
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                parameters.push(flat[start..position].trim().to_string());
                start = position + 1;
            }
            letter if letter.is_ascii_alphabetic() => entity.push(letter),
            _ => {}
        }
    }

    None
}

/// Plain text of an example `<pre>`: text nodes with `<br>` as newlines, links flattened.
pub fn code_text(pre: ElementRef<'_>) -> String {
    fn collect(element: ElementRef<'_>, text: &mut String) {
        for child in element.children() {
            match child.value() {
                Node::Text(node_text) => text.push_str(node_text),
                Node::Element(data) if data.name() == "br" => text.push('\n'),
                Node::Element(_) => {
                    if let Some(child_element) = ElementRef::wrap(child) {
                        collect(child_element, text);
                    }
                }
                _ => {}
            }
        }
    }

    let mut text = String::new();
    collect(pre, &mut text);

    text.trim_matches(['\n', '\r']).to_string()
}

/// Plain text of a declaration block, without the "Declaration" label.
pub fn signature_text(block: ElementRef<'_>) -> String {
    let mut text = String::new();

    for child in block.children() {
        match child.value() {
            Node::Text(node_text) => text.push_str(node_text),
            Node::Element(data) if data.name() != "h2" && !is_notice(data) => {
                if let Some(child_element) = ElementRef::wrap(child) {
                    text.push_str(&child_element.text().collect::<String>());
                }
            }
            _ => {}
        }
    }

    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The red `<span>` Unity puts in a declaration block to warn that the member is obsolete.
fn is_notice(element: &scraper::node::Element) -> bool {
    element.name() == "span"
        && element.attr("style").is_some_and(|style| style.replace(' ', "").contains("color:red"))
}

/// The obsolete notice of a declaration block, with Unity's leading "Obsolete" word removed
/// (it may be empty when Unity gave no message), or `None` when the member is not obsolete.
pub fn obsolete_message(block: ElementRef<'_>) -> Option<String> {
    let notice = block
        .children()
        .filter_map(ElementRef::wrap)
        .find(|child| is_notice(child.value()))
        .map(text_of)?;
    if notice.is_empty() {
        return None;
    }

    let message = notice
        .strip_prefix("Obsolete")
        .unwrap_or(&notice)
        .trim_start_matches([':', ' '])
        .trim()
        .to_string();

    Some(message)
}

/// Declarations in a subsection (`div.signature` holds one block per overload form).
pub fn signature_blocks_of(subsection: ElementRef<'_>) -> Vec<ElementRef<'_>> {
    let mut blocks = Vec::new();

    for signature in
        children_named(subsection, "div").into_iter().filter(|div| has_class(*div, "signature"))
    {
        blocks.extend(children_named(signature, "div"));
    }

    blocks
}

/// Documentation HTML for the non-signature subsections.
pub fn blocks_html(subsections: &[ElementRef<'_>], context: &PageContext) -> String {
    let mut html = String::new();

    for subsection in subsections {
        let is_signature =
            children_named(*subsection, "div").iter().any(|div| has_class(*div, "signature"));
        if is_signature {
            continue;
        }

        children_html(*subsection, context, &mut html);
    }

    html
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keywords_are_sorted() {
        let mut sorted = KEYWORDS.to_vec();
        sorted.sort_unstable();

        assert_eq!(sorted, KEYWORDS);
    }

    #[test]
    fn highlights_comments_strings_numbers() {
        let mut highlighter = Highlighter::default();
        let mut output = String::new();
        highlighter.feed("int x = 3; // note \"q\"\nstring s = \"a<b\";", &mut output);

        assert!(output.contains("<span class=\"kw\">int</span>"));
        assert!(output.contains("<span class=\"number\">3</span>"));
        assert!(output.contains("<span class=\"comment\">// note &quot;q&quot;</span>"));
        assert!(output.contains("<span class=\"string\">&quot;a&lt;b&quot;</span>"));
    }

    #[test]
    fn short_signature_is_flattened_to_one_line() {
        let html = "public void Rotate(Vector3 eulers,\nSpace relativeTo = Space.Self);";

        assert_eq!(
            layout_signature(html),
            "public void Rotate(Vector3 eulers, Space relativeTo = Space.Self);"
        );
    }

    #[test]
    fn long_signature_gets_one_parameter_per_line() {
        let html = "public void Rotate(<a href=\"x.html\">Vector3</a> axis,\nfloat angleInDegrees,\nDictionary&lt;string, int&gt; lookupTable,\nSpace relativeTo = Space.Self);";
        let output = layout_signature(html);

        assert_eq!(output.lines().count(), 6);
        assert!(output.contains("Dictionary&lt;string, int&gt; lookupTable,\n"));
        assert!(output.ends_with("\n);"));
    }

    #[test]
    fn comment_state_carries_across_feeds() {
        let mut highlighter = Highlighter::default();
        let mut output = String::new();
        highlighter.feed("// start ", &mut output);
        highlighter.feed("more\nint", &mut output);

        assert!(output.contains("<span class=\"comment\">more</span>"));
        assert!(output.ends_with("<span class=\"kw\">int</span>"));
    }
}
