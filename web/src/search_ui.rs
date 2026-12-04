//! The search box and its results, on top of rustdoc's own search state (`window.searchState`).
//!
//! rustdoc's `main.js` owns the input, the page layout and the keyboard shortcut. This file
//! fills in what happens after a key is typed: look the query up in the index (see
//! `search.rs`) and show the results.

use crate::dom::{self, document, get, window};
use crate::search::{Index, SearchResult, count_label, wrap_points};
use js_sys::Function;
use leptos::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Element, HtmlAnchorElement, HtmlElement, HtmlInputElement, KeyboardEvent};

/// How long to wait after the last key before searching.
const TYPING_PAUSE_MS: i32 = 100;
/// How often to look for the index while it is still downloading.
const INDEX_POLL_MS: i32 = 25;

enum IndexState {
    NotLoaded,
    Ready(Rc<Index>),
    Unreadable,
}

/// One line of the results, with everything its link shows.
#[derive(Clone)]
struct ResultRow {
    css_class: &'static str,
    label: &'static str,
    href: String,
    path: String,
    name: String,
    description: String,
}

impl From<&SearchResult> for ResultRow {
    fn from(result: &SearchResult) -> Self {
        ResultRow {
            css_class: result.kind.css_class,
            label: result.kind.label,
            href: result.href.clone(),
            path: result.path.clone(),
            name: result.name.clone(),
            description: result.description.clone(),
        }
    }
}

/// What the results panel shows: the count in the tab, and the rows (`None` before the
/// first search).
#[derive(Clone, Copy)]
struct Panel {
    count: RwSignal<String>,
    rows: RwSignal<Option<Vec<ResultRow>>>,
}

thread_local! {
    static STARTED: Cell<bool> = const { Cell::new(false) };
    static INDEX: RefCell<IndexState> = const { RefCell::new(IndexState::NotLoaded) };
    static PANEL: Cell<Option<Panel>> = const { Cell::new(None) };
    static TYPING_TIMER: Cell<Option<i32>> = const { Cell::new(None) };
}

/// Start the search now if rustdoc already loaded it (for example for `?search=...`), or the
/// first time rustdoc loads it, which it does when the search box is focused.
pub fn install() {
    let state = get(&window(), "searchState");

    if !state.is_object() {
        return;
    }

    if get(&state, "searchLoaded").as_bool() == Some(true) {
        start();
        return;
    }

    let Ok(original) = get(&state, "loadSearch").dyn_into::<Function>() else {
        return;
    };
    let state_for_call = state.clone();
    let wrapper = Closure::<dyn FnMut() -> JsValue>::new(move || {
        let result = original.call0(&state_for_call).unwrap_or(JsValue::UNDEFINED);

        start();

        result
    });

    let _ = js_sys::Reflect::set(&state, &JsValue::from_str("loadSearch"), wrapper.as_ref());
    wrapper.forget();
}

/// Connect the input, once.
fn start() {
    if STARTED.replace(true) {
        return;
    }

    let state = get(&window(), "searchState");
    let Some(input) = dom::call(&state, "inputElement")
        .and_then(|value| value.dyn_into::<HtmlInputElement>().ok())
    else {
        return;
    };

    stop_showing_loading(&document());

    // Searching happens as you type; pressing enter must not send the form.
    if let Some(form) = input.form() {
        dom::listen(&form, "submit", |event| event.prevent_default());
    }

    let typing_input = input.clone();
    dom::listen(&input, "input", move |_| {
        if let Some(timer) = TYPING_TIMER.take() {
            dom::cancel_timeout(timer);
        }

        let input = typing_input.clone();
        let timer = dom::after(TYPING_PAUSE_MS, move || run(&input));

        TYPING_TIMER.set(Some(timer));
    });

    let key_input = input.clone();
    dom::listen(&input, "keydown", move |event| {
        open_first_result_on_key(&event, &key_input);
    });

    if let Some(container) = dom::call(&state, "containerElement")
        .and_then(|value| value.dyn_into::<web_sys::EventTarget>().ok())
    {
        let move_input = input.clone();

        dom::listen(&container, "keydown", move |event| {
            move_between_results(&event, &move_input);
        });
    }

    // A link to a search (`?search=list`) fills the box and searches right away.
    let from_address = dom::call(&state, "getQueryStringParams")
        .and_then(|params| get(&params, "search").as_string())
        .unwrap_or_default();

    if input.value().is_empty() && !from_address.is_empty() {
        input.set_value(&from_address);
    }

    if !input.value().is_empty() {
        run(&input);
    }
}

/// rustdoc marks the search form as loading until the search script is ready.
fn stop_showing_loading(document: &web_sys::Document) {
    let Ok(forms) = document.query_selector_all(".search-form.loading") else {
        return;
    };

    for position in 0..forms.length() {
        if let Some(form) = forms.item(position).and_then(|node| node.dyn_into::<Element>().ok()) {
            let _ = form.class_list().remove_1("loading");
        }
    }
}

/// Enter opens the first result and the down arrow moves into the list.
fn open_first_result_on_key(event: &web_sys::Event, _input: &HtmlInputElement) {
    let Some(key) = event.dyn_ref::<KeyboardEvent>().map(KeyboardEvent::key) else {
        return;
    };
    let first = document().query_selector("#results .search-results a").ok().flatten();

    let Some(first) = first else {
        return;
    };

    if key == "Enter" {
        event.prevent_default();

        if let Ok(link) = first.dyn_into::<HtmlAnchorElement>() {
            let _ = window().location().set_href(&link.href());
        }
    } else if key == "ArrowDown" {
        event.prevent_default();

        if let Ok(link) = first.dyn_into::<HtmlElement>() {
            let _ = link.focus();
        }
    }
}

/// The arrow keys move between the results; up from the first one goes back to the input.
fn move_between_results(event: &web_sys::Event, input: &HtmlInputElement) {
    let Some(key) = event.dyn_ref::<KeyboardEvent>().map(KeyboardEvent::key) else {
        return;
    };
    let Some(link) = event
        .target()
        .and_then(|target| target.dyn_into::<Element>().ok())
        .and_then(|element| element.closest(".search-results a").ok().flatten())
    else {
        return;
    };

    if key == "ArrowDown" {
        if let Some(next) = link.next_element_sibling() {
            event.prevent_default();
            focus(&next);
        }
    } else if key == "ArrowUp" {
        event.prevent_default();

        match link.previous_element_sibling() {
            Some(previous) => focus(&previous),
            None => {
                let _ = input.focus();
            }
        }
    }
}

fn focus(element: &Element) {
    if let Some(element) = element.dyn_ref::<HtmlElement>() {
        let _ = element.focus();
    }
}

/// Search for what is in the box, or hide the results if it is empty.
fn run(input: &HtmlInputElement) {
    let query = input.value();

    if query.trim().is_empty() {
        let state = get(&window(), "searchState");

        dom::call(&state, "hideResults");

        return;
    }

    when_index_is_ready(move |index| show(&index, &query));
}

/// Wait for the index to arrive (`main.js` loads it), then call `action` with it.
fn when_index_is_ready(action: impl FnOnce(Rc<Index>) + 'static) {
    match load_index() {
        IndexState::Ready(index) => action(index),
        IndexState::NotLoaded => {
            dom::after(INDEX_POLL_MS, move || when_index_is_ready(action));
        }
        IndexState::Unreadable => {}
    }
}

/// Read `window.searchIndex` into Rust, once.
fn load_index() -> IndexState {
    INDEX.with(|cell| {
        if matches!(*cell.borrow(), IndexState::NotLoaded) {
            let raw = get(&window(), "searchIndex");

            if !raw.is_undefined() {
                let parsed = dom::to_json(&raw).and_then(|json| Index::parse(&json).ok());

                *cell.borrow_mut() = match parsed {
                    Some(index) => IndexState::Ready(Rc::new(index)),
                    None => IndexState::Unreadable,
                };
            }
        }

        match &*cell.borrow() {
            IndexState::NotLoaded => IndexState::NotLoaded,
            IndexState::Ready(index) => IndexState::Ready(Rc::clone(index)),
            IndexState::Unreadable => IndexState::Unreadable,
        }
    })
}

/// Put the results for `query` on the page.
fn show(index: &Index, query: &str) {
    let state = get(&window(), "searchState");
    let root = get(&window(), "rootPath").as_string().unwrap_or_default();
    let results = index.search(query, &root);

    let Some(output) =
        dom::call(&state, "outputElement").and_then(|value| value.dyn_into::<HtmlElement>().ok())
    else {
        return;
    };
    let panel = panel_in(&output);

    panel.count.set(count_label(&results));
    panel.rows.set(Some(results.iter().map(ResultRow::from).collect()));

    if let Ok(Some(switcher)) = document().query_selector(".search-switcher") {
        switcher.set_text_content(Some("Search results"));
    }

    dom::call(&state, "showResults");
    document().set_title(&format!("\"{}\" Search - Unity", query.trim()));
    remember_in_address(query);
}

/// The query goes into the address (`?search=...`), so the page can be shared or reloaded.
/// Browsers refuse this for pages opened from disk; the search still works.
fn remember_in_address(query: &str) {
    let window = window();
    let Ok(href) = window.location().href() else {
        return;
    };
    let Ok(url) = web_sys::Url::new(&href) else {
        return;
    };

    url.search_params().set("search", query);

    if let Ok(history) = window.history() {
        let _ = history.replace_state_with_url(&JsValue::NULL, "", Some(&url.href()));
    }
}

/// The results panel inside `output`. It is built the first time, and again if something
/// else (rustdoc's "loading" text) has replaced it.
fn panel_in(output: &HtmlElement) -> Panel {
    let still_there = output.query_selector("#search-tabs").ok().flatten().is_some();

    if let (true, Some(panel)) = (still_there, PANEL.get()) {
        return panel;
    }

    output.set_inner_html("");

    let panel = Panel {
        count: RwSignal::new(String::new()),
        rows: RwSignal::new(None),
    };

    // The view must outlive this function, so it is detached from its handle.
    leptos::mount::mount_to(output.clone(), move || view! { <ResultsPanel panel /> }).forget();
    PANEL.set(Some(panel));

    panel
}

/// The "In Names (n)" tab and the list below it.
#[component]
fn ResultsPanel(panel: Panel) -> impl IntoView {
    view! {
        <div id="search-tabs">
            <button class="selected">
                "In Names"
                <span class="count">{move || format!("\u{a0}({})\u{a0}", panel.count.get())}</span>
            </button>
        </div>
        <div id="results">{move || panel.rows.get().map(results_list)}</div>
    }
}

/// The links in rustdoc's markup, or a hint when nothing matched.
fn results_list(rows: Vec<ResultRow>) -> AnyView {
    if rows.is_empty() {
        return view! {
            <div class="search-failed active">
                "No results :("<br />
                "Try a shorter query, a dotted path like "<code>"transform.translate"</code>
                ", or a kind filter such as "<code>"method:"</code>"."
            </div>
        }
        .into_any();
    }

    view! {
        <ul class="search-results active">
            {rows.into_iter().map(|row| view! { <ResultLink row /> }).collect_view()}
        </ul>
    }
    .into_any()
}

/// One result: its kind, the path in front of the name, the name, and the summary.
#[component]
fn ResultLink(row: ResultRow) -> impl IntoView {
    let link_class = format!("result-{}", row.css_class);

    view! {
        <a class=link_class href=row.href>
            <span class="result-name">
                <span class="typename">{row.label}</span>
                <div class="path">
                    <WrappableText text=row.path />
                    <span class=row.css_class>
                        <WrappableText text=row.name />
                    </span>
                </div>
            </span>
            <div class="desc">{row.description}</div>
        </a>
    }
}

/// Text that may wrap after each dot and comma (see `wrap_points`).
#[component]
fn WrappableText(text: String) -> impl IntoView {
    wrap_points(&text)
        .into_iter()
        .map(|(piece, can_break)| {
            let piece = piece.to_string();

            view! { {piece}{can_break.then(|| view! { <wbr /> })} }
        })
        .collect_view()
}
