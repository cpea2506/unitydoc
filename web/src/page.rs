//! What every page needs: the "copy path" button and the list of types in the namespace.

use crate::dom::{self, document, get, window};
use crate::json::{Invalid, Reader};
use leptos::prelude::*;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{HtmlElement, HtmlScriptElement};

/// The kinds listed in the sidebar, in order: the key in the items file, the heading, and the
/// CSS class rustdoc uses for the list.
const SIDEBAR_KINDS: [(&str, &str, &str); 4] = [
    ("class", "Classes", "struct"),
    ("struct", "Structs", "struct"),
    ("interface", "Interfaces", "trait"),
    ("enum", "Enums", "enum"),
];

/// How long the button shows that it was clicked.
const CLICKED_MS: i32 = 1000;

pub fn start() {
    connect_copy_path_button();
    load_namespace_sidebar();
}

/// "Copy item path" joins the names with C#'s `.`; rustdoc's own button uses Rust's `::`.
fn connect_copy_path_button() {
    let Some(button) = document()
        .get_element_by_id("copy-path")
        .and_then(|element| element.dyn_into::<HtmlElement>().ok())
    else {
        return;
    };

    let clicked_button = button.clone();
    let handler = Closure::<dyn FnMut()>::new(move || copy_item_path(&clicked_button));

    // Replaces the handler rustdoc set on the same button.
    button.set_onclick(Some(handler.as_ref().unchecked_ref()));
    handler.forget();
}

fn copy_item_path(button: &HtmlElement) {
    let Ok(Some(heading)) = document().query_selector("#main-content .main-heading") else {
        return;
    };
    let name = heading.query_selector("h1 > span").ok().flatten();

    // The first crumb is the site itself, which is not part of the path.
    let mut parts: Vec<String> =
        heading.query_selector_all(".rustdoc-breadcrumbs a").map_or_default(|links| {
            (1..links.length())
                .filter_map(|position| links.item(position)?.text_content())
                .collect()
        });

    if let Some(name) = name.and_then(|element| element.text_content()) {
        parts.push(name);
    }

    let path = parts.join(".");
    write_to_clipboard(&path);

    let _ = button.class_list().add_1("clicked");
    let button = button.clone();

    dom::after(CLICKED_MS, move || {
        let _ = button.class_list().remove_1("clicked");
    });
}

/// `navigator.clipboard.writeText(text)`, if the browser has it. The web-sys binding for it
/// is still marked unstable, so it is called through JavaScript's own objects.
fn write_to_clipboard(text: &str) {
    let navigator = get(&window(), "navigator");
    let clipboard = get(&navigator, "clipboard");

    if let Ok(write_text) = get(&clipboard, "writeText").dyn_into::<js_sys::Function>() {
        let _ = write_text.call1(&clipboard, &JsValue::from_str(text));
    }
}

/// Type pages list the other types of their namespace in the sidebar. The list is a data file
/// (`unitydoc-items.js`, one per namespace) so that it is not repeated in every page.
fn load_namespace_sidebar() {
    let Some(nav) = document()
        .get_element_by_id("rustdoc-modnav")
        .and_then(|element| element.dyn_into::<HtmlElement>().ok())
    else {
        return;
    };
    let Some(items_file) = nav.get_attribute("data-unitydoc-items").filter(|file| !file.is_empty())
    else {
        return;
    };
    let current_page = nav.get_attribute("data-current").unwrap_or_default();

    let Some(script) = document()
        .create_element("script")
        .ok()
        .and_then(|element| element.dyn_into::<HtmlScriptElement>().ok())
    else {
        return;
    };

    script.set_src(&items_file);

    let on_load = Closure::<dyn FnMut()>::new(move || {
        let items = read_items();
        let current_page = current_page.clone();

        // The view must stay on the page, so it is detached from its handle.
        leptos::mount::mount_to(nav.clone(), move || {
            view! { <NamespaceItems items current_page /> }
        })
        .forget();
    });

    script.set_onload(Some(on_load.as_ref().unchecked_ref()));
    on_load.forget();

    if let Some(head) = document().head() {
        let _ = head.append_child(&script);
    }
}

/// The types of one kind, as (name, page) pairs.
type Items = Vec<(String, String)>;

/// `window.UNITYDOC_ITEMS`: the types of each kind, as `{"class": [["Transform", "class.Transform.html"],
/// ...], ...}`.
fn read_items() -> Vec<(String, Items)> {
    dom::to_json(&get(&window(), "UNITYDOC_ITEMS"))
        .and_then(|json| parse_items(&json).ok())
        .unwrap_or_default()
}

fn parse_items(json: &str) -> Result<Vec<(String, Items)>, Invalid> {
    let mut kinds = Vec::new();
    let mut reader = Reader::new(json);

    reader.object(|kind, reader| {
        let mut items = Items::new();

        reader.array(|reader| {
            reader.expect(b'[')?;
            let name = reader.string()?;
            reader.comma()?;
            let page = reader.string()?;
            reader.expect(b']')?;
            items.push((name, page));

            Ok(())
        })?;
        kinds.push((kind.to_string(), items));

        Ok(())
    })?;
    reader.finish()?;

    Ok(kinds)
}

/// A heading and a list for each kind that has types.
#[component]
fn NamespaceItems(items: Vec<(String, Items)>, current_page: String) -> impl IntoView {
    SIDEBAR_KINDS
        .into_iter()
        .filter_map(|(kind, heading, css_class)| {
            let types = items
                .iter()
                .find(|(key, _)| key == kind)
                .map(|(_, types)| types.clone())
                .filter(|types| !types.is_empty())?;
            let section = if kind == "class" {
                "classes".to_string()
            } else {
                format!("{kind}s")
            };
            let current_page = current_page.clone();

            Some(view! {
                <h3><a href=format!("index.html#{section}")>{heading}</a></h3>
                <ul class=format!("block {css_class}")>
                    {types
                        .into_iter()
                        .map(|(name, page)| {
                            let is_current = page == current_page;

                            view! {
                                <li class:current=is_current><a href=page>{name}</a></li>
                            }
                        })
                        .collect_view()}
                </ul>
            })
        })
        .collect_view()
}
