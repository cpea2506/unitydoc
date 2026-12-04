// unitydoc search backend for rustdoc's own search UI.
//
// rustdoc's main.js owns the UI (toolbar button, S and / keys, search bar, Exit,
// results area). It loads this file as its "search-js". We only fill the results
// area from our index. Index (search-index.js, loaded on first use):
//   window.UNITYDOC_INDEX = {ns:[...], rows:[[kind, nsIndex, name, url, desc], ...]}
// Kind codes MUST match TypeKind::search_code / Section::search_code in the Rust source.
(function () {
  "use strict";
  var KINDS = [
    "namespace",
    "class",
    "struct",
    "interface",
    "enum",
    "constructor",
    "method",
    "property",
    "message",
    "event",
    "operator",
    "variant",
    "delegate",
  ];
  // rustdoc CSS class for the name color, by kind code.
  var COLORS = [
    "mod",
    "struct",
    "struct",
    "trait",
    "enum",
    "fn",
    "fn",
    "structfield",
    "fn",
    "fn",
    "fn",
    "variant",
    "type",
  ];
  var MAX = 100;
  var state = window.searchState;
  if (!state) return;
  var root = (document.body && document.body.getAttribute("data-root")) || "";
  var timer = null;

  function esc(t) {
    return String(t).replace(/[&<>"]/g, function (c) {
      return { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c];
    });
  }

  function score(row, q) {
    var name = row[2].toLowerCase();
    var last = name.slice(name.lastIndexOf(".") + 1);
    var s;
    if (q.indexOf(".") >= 0) {
      if (name === q) s = 0;
      else if (name.indexOf(q) === 0) s = 1;
      else if (name.indexOf(q) > 0) s = 3;
      else return -1;
    } else if (last === q) s = 0;
    else if (last.indexOf(q) === 0) s = 1;
    else if (name.indexOf(q) === 0) s = 2;
    else if (last.indexOf(q) > 0) s = 3;
    else return -1;
    return s * 2 + (row[0] <= 4 ? 0 : 1); // types and namespaces before members
  }

  function search(q) {
    var data = window.UNITYDOC_INDEX;
    var hits = [];
    for (var i = 0; i < data.rows.length; i++) {
      var sc = score(data.rows[i], q);
      // Ties: core UnityEngine namespace first, then shorter names.
      if (sc >= 0)
        hits.push([
          sc,
          (data.ns[data.rows[i][1]] === "UnityEngine" ? 0 : 1000) +
            data.rows[i][2].length,
          data.rows[i],
        ]);
    }
    hits.sort(function (a, b) {
      return a[0] - b[0] || a[1] - b[1];
    });
    return hits.slice(0, MAX).map(function (h) {
      return h[2];
    });
  }

  function renderInto(out, rows, query) {
    var ns = window.UNITYDOC_INDEX.ns;
    if (!query) {
      out.innerHTML = "";
      return;
    }
    if (!rows.length) {
      out.innerHTML =
        '<div class="search-failed"><p>No results found for <b>' +
        esc(query) +
        "</b>.</p></div>";
      return;
    }
    out.innerHTML =
      '<div class="search-results active">' +
      rows
        .map(function (r) {
          var where = ns[r[1]] || "";
          var parts = r[2].split(".");
          var short = parts.pop();
          var prefix =
            (where ? where + "::" : "") +
            (parts.length ? parts.join("::") + "::" : "");
          return (
            '<a href="' +
            root +
            esc(r[3]) +
            '"><span class="result-name"><span class="typename">' +
            KINDS[r[0]] +
            '</span>&nbsp;<span class="path">' +
            esc(prefix) +
            '</span><span class="' +
            COLORS[r[0]] +
            '">' +
            esc(short) +
            '</span></span><div class="desc">' +
            esc(r[4]) +
            "</div></a>"
          );
        })
        .join("") +
      "</div>";
  }

  function run(input) {
    var q = input.value.trim().toLowerCase();
    renderInto(state.outputElement(), q ? search(q) : [], input.value.trim());
  }

  function attach() {
    var input = state.inputElement();
    if (!input) return;
    var form = input.closest("form");
    if (form) {
      form.classList.remove("loading");
      // Enter opens the first result instead of reloading the page.
      form.addEventListener("submit", function (e) {
        e.preventDefault();
        var first = state.outputElement().querySelector(".search-results a");
        if (first) window.location.href = first.getAttribute("href");
      });
    }
    input.addEventListener("input", function () {
      clearTimeout(timer);
      timer = setTimeout(function () {
        run(input);
      }, 60);
    });
    var initial = state.getQueryStringParams().search;
    if (initial) {
      input.value = initial;
      run(input);
    } else if (input.value) {
      run(input);
    } else {
      state.outputElement().innerHTML = "";
    }
  }

  // The index is large (several MB), so it loads only when search is first used.
  if (window.UNITYDOC_INDEX) {
    attach();
  } else {
    var script = document.createElement("script");
    script.src = root + "search-index.js";
    script.onload = attach;
    document.head.appendChild(script);
  }
})();
