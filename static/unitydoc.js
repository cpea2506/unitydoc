// unitydoc additions to rustdoc's main.js:
//  1. "Copy item path" uses C#'s `.` separator instead of Rust's `::`.
//  2. Type pages list the other items of their namespace in the sidebar. The list lives in
//     one file per namespace (unitydoc-items.js) so it is not repeated in every page.
(function () {
  "use strict";

  const copy = document.getElementById("copy-path");
  if (copy) {
    copy.onclick = () => {
      const heading = document.querySelector("#main-content .main-heading");
      if (!heading) return;
      const crumbs = heading.querySelector(".rustdoc-breadcrumbs");
      const name = heading.querySelector("h1 > span");
      // The first crumb is the site itself, not part of the path.
      const trail = crumbs
        ? Array.from(crumbs.querySelectorAll("a"))
            .slice(1)
            .map((a) => a.textContent)
            .join(".")
        : "";
      let path = trail;
      if (name) path += (path ? "." : "") + name.textContent;
      if (navigator.clipboard) navigator.clipboard.writeText(path);
      copy.classList.add("clicked");
      setTimeout(() => copy.classList.remove("clicked"), 1000);
    };
  }

  const nav = document.getElementById("rustdoc-modnav");
  if (!nav || !nav.dataset.unitydocItems) return;
  // Kind -> [heading, section id on the namespace page, rustdoc class]
  const KINDS = [
    ["class", "Classes", "classes", "struct"],
    ["struct", "Structs", "structs", "struct"],
    ["interface", "Interfaces", "interfaces", "trait"],
    ["enum", "Enums", "enums", "enum"],
  ];
  const esc = (s) =>
    s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
  const script = document.createElement("script");
  script.src = nav.dataset.unitydocItems;
  script.onload = () => {
    const items = window.UNITYDOC_ITEMS || {};
    let html = "";
    for (const [kind, title, section, cls] of KINDS) {
      const list = items[kind];
      if (!list || !list.length) continue;
      html += `<h3><a href="index.html#${section}">${title}</a></h3><ul class="block ${cls}">`;
      for (const [name, file] of list) {
        const current = file === nav.dataset.current ? ' class="current"' : "";
        html += `<li${current}><a href="${file}">${esc(name)}</a></li>`;
      }
      html += "</ul>";
    }
    nav.insertAdjacentHTML("beforeend", html);
  };
  document.head.appendChild(script);
})();
