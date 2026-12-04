// unitydoc search, loaded by rustdoc's main.js in place of rustdoc's search.js.
// It reads unitydoc's index (search.index/root.js -> window.searchIndex) and renders
// results with rustdoc's markup, so rustdoc's stylesheet, tabs and keyboard
// handling apply unchanged.
//
// Index: { ns: [namespace names],
//          t: [[kind, nsIndex, name, url, description]],      types and namespaces
//          m: [[kind, typeIndex, name, anchor, description]] } members
// Kind codes MUST match TypeKind::search_code and Section::search_code in the Rust source.
(function () {
  "use strict";
  const state = window.searchState;
  if (!state) return;

  // Kind codes: [search filter name, rustdoc class, label].
  const KINDS = [
    ["namespace", "mod", "namespace"],
    ["class", "struct", "class"],
    ["struct", "struct", "struct"],
    ["interface", "trait", "interface"],
    ["enum", "enum", "enum"],
    ["ctor", "method", "constructor"],
    ["method", "method", "method"],
    ["property", "structfield", "property"],
    ["message", "method", "message"],
    ["event", "structfield", "event"],
    ["operator", "method", "operator"],
    ["variant", "variant", "variant"],
    ["delegate", "type", "delegate"],
  ];
  const MEMBER_KINDS = new Set([
    "ctor",
    "method",
    "property",
    "message",
    "event",
    "operator",
    "variant",
    "delegate",
  ]);
  const MAX_RESULTS = 200;
  const root = window.rootPath || "";

  const esc = (s) =>
    String(s)
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;");

  // "UnityEngine." for a namespace index, "" for the global namespace.
  const nsPrefix = (idx, i) => (idx.ns[i] ? idx.ns[i] + "." : "");

  let typeKeys = null;
  let memberKeys = null;
  function prepare() {
    const idx = window.searchIndex;
    typeKeys = idx.t.map((t) => {
      const plain = t[2].toLowerCase();
      return {
        last: plain.split(".").pop(),
        full: t[0] === 0 ? plain : nsPrefix(idx, t[1]).toLowerCase() + plain,
      };
    });
    memberKeys = idx.m.map((m) => m[2].toLowerCase());
  }

  function score(name, q) {
    if (name === q) return 0;
    if (name.startsWith(q)) return 1;
    const i = name.indexOf(q);
    return i > 0 ? 2 + Math.min(i, 20) / 100 : -1;
  }

  function search(raw) {
    const idx = window.searchIndex;
    let q = raw.trim().toLowerCase();
    let kind = null;
    const m = q.match(/^([a-z]+):\s*(.*)$/);
    if (m && KINDS.some((k) => k[0] === m[1])) {
      kind = m[1];
      q = m[2];
    }
    q = q.replace(/\s+/g, "").replace(/::/g, ".");
    if (!q) return [];
    const dot = q.lastIndexOf(".");
    const prefix = dot > 0 ? q.slice(0, dot) : "";
    const name = dot > 0 ? q.slice(dot + 1) : q;
    const results = [];
    for (let i = 0; i < idx.t.length; i++) {
      const t = idx.t[i];
      const k = KINDS[t[0]];
      if (kind && k[0] !== kind) continue;
      const key = typeKeys[i];
      let s;
      if (t[0] === 0) {
        s = score(key.full, q);
        if (s < 0) s = score(key.last, q);
      } else {
        if (prefix && !key.full.includes(prefix)) continue;
        s = score(key.last, name || key.last);
        if (s < 0 && dot < 0 && key.full.includes(q)) s = 3;
      }
      if (s < 0) continue;
      const ns =
        t[0] === 0
          ? t[2].includes(".")
            ? t[2].slice(0, t[2].lastIndexOf(".") + 1)
            : ""
          : nsPrefix(idx, t[1]);
      const shown = t[0] === 0 ? t[2].slice(ns.length) : t[2];
      results.push({
        s: s + t[2].length / 1000,
        k,
        path: ns,
        name: shown,
        href: root + t[3],
        desc: t[4],
      });
    }
    if (!kind || MEMBER_KINDS.has(kind)) {
      for (let i = 0; i < idx.m.length; i++) {
        const mm = idx.m[i];
        const k = KINDS[mm[0]];
        if (kind && k[0] !== kind) continue;
        let s = score(memberKeys[i], name);
        if (s < 0 || s > 1.5) continue; // members: exact or prefix matches only
        const ownerKey = typeKeys[mm[1]];
        if (
          prefix &&
          !ownerKey.full.endsWith(prefix) &&
          !ownerKey.last.includes(prefix)
        )
          continue;
        if (
          prefix &&
          (ownerKey.last === prefix || ownerKey.full.endsWith("." + prefix))
        )
          s -= 0.4;
        const owner = idx.t[mm[1]];
        results.push({
          s: s + 0.5 + mm[2].length / 1000,
          k,
          path: nsPrefix(idx, owner[1]) + owner[2] + ".",
          name: mm[2],
          href: root + owner[3] + "#" + mm[3],
          desc: mm[4] || "",
        });
      }
    }
    results.sort((a, b) => a.s - b.s);
    return results.slice(0, MAX_RESULTS);
  }

  // Long dotted paths wrap at the dots instead of in the middle of a word.
  function breakable(s) {
    return esc(s).replace(/([.,])/g, "$1<wbr>");
  }

  function render(raw) {
    const out = state.outputElement();
    if (!out) return;
    const results = search(raw);
    let rows = "";
    for (const r of results) {
      rows +=
        `<a class="result-${r.k[1]}" href="${esc(r.href)}"><span class="result-name">` +
        `<span class="typename">${r.k[2]}</span><div class="path">${breakable(r.path)}<span class="${r.k[1]}">${breakable(r.name)}</span></div>` +
        `</span><div class="desc">${esc(r.desc)}</div></a>`;
    }
    const count =
      results.length >= MAX_RESULTS ? MAX_RESULTS + "+" : results.length;
    const body = results.length
      ? `<ul class="search-results active">${rows}</ul>`
      : `<div class="search-failed active">No results :(<br/>Try a shorter query, a dotted path like <code>transform.translate</code>, or a kind filter such as <code>method:</code>.</div>`;
    out.innerHTML = `<div id="search-tabs"><button class="selected">In Names<span class="count">&nbsp;(${count})&nbsp;</span></button></div><div id="results">${body}</div>`;
    const switcher = document.querySelector(".search-switcher");
    if (switcher) switcher.textContent = "Search results";
    state.showResults();
    document.title = `"${raw.trim()}" Search - Unity`;
    try {
      const url = new URL(window.location.href);
      url.searchParams.set("search", raw);
      history.replaceState(null, "", url);
    } catch (e) {
      /* file:// */
    }
  }

  // The index arrives through rustdoc's own loader (search.index/root.js).
  function whenIndex(cb) {
    if (window.searchIndex) {
      if (!typeKeys) prepare();
      cb();
    } else {
      setTimeout(() => whenIndex(cb), 25);
    }
  }

  const input = state.inputElement();
  if (!input) return;
  document
    .querySelectorAll(".search-form.loading")
    .forEach((f) => f.classList.remove("loading"));
  if (input.form)
    input.form.addEventListener("submit", (e) => e.preventDefault());

  let timer = null;
  const run = () => {
    const q = input.value;
    if (!q.trim()) {
      state.hideResults();
      return;
    }
    whenIndex(() => render(q));
  };
  input.addEventListener("input", () => {
    clearTimeout(timer);
    timer = setTimeout(run, 100);
  });
  input.addEventListener("keydown", (e) => {
    const first = document.querySelector("#results .search-results a");
    if (e.key === "Enter" && first) {
      e.preventDefault();
      window.location.href = first.href;
    } else if (e.key === "ArrowDown" && first) {
      e.preventDefault();
      first.focus();
    }
  });
  state.containerElement().addEventListener("keydown", (e) => {
    const a = e.target.closest && e.target.closest(".search-results a");
    if (!a) return;
    if (e.key === "ArrowDown" && a.nextElementSibling) {
      e.preventDefault();
      a.nextElementSibling.focus();
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      (a.previousElementSibling || input).focus();
    }
  });

  const params = state.getQueryStringParams();
  if (!input.value && params.search) input.value = params.search;
  if (input.value) run();
})();
