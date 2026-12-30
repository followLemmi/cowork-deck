// What an agent reads of a page and takes hold of in it. It runs in a world of its own,
// so the page sees none of it and cannot answer in its place.
(() => {
  if (globalThis.deckHands) return;
  const seen = new WeakMap(), by = new Map();
  let last = 0;
  const ref = (e) => { let n = seen.get(e); if (!n) { seen.set(e, (n = ++last)); by.set(n, new WeakRef(e)); } return n; };
  const tidy = (t, most = 200) => { const s = (t ?? "").replace(/\s+/g, " ").trim(); return s.length > most ? s.slice(0, most) + "…" : s; };
  const KINDS = { button: "button", checkbox: "checkbox", radio: "radio", submit: "button", reset: "button", image: "button", file: "file field", range: "slider" };
  const kind = (e) => {
    const role = e.getAttribute("role");
    if (role && /^(button|link|checkbox|radio|switch|tab|menuitem(checkbox|radio)?|option|textbox|combobox|searchbox|slider|spinbutton|treeitem)$/.test(role)) return role;
    switch (e.localName) {
      case "a": return e.hasAttribute("href") ? "link" : null;
      case "button": case "summary": return "button";
      case "select": return "list";
      case "textarea": return "textbox";
      case "input": return e.type === "hidden" ? null : KINDS[e.type] ?? "textbox";
    }
    return e.isContentEditable && !e.parentElement?.isContentEditable ? "textbox" : null;
  };
  const name = (e) => {
    const from = e.getAttribute("aria-labelledby")?.split(/\s+/).map((id) => e.getRootNode().getElementById?.(id)?.textContent).join(" ");
    const button = e.localName === "input" && /^(button|submit|reset)$/.test(e.type) && (e.value || e.type);
    const own = /^(input|select|textarea)$/.test(e.localName) ? "" : e.innerText;
    return tidy(e.getAttribute("aria-label") || from || button || [...(e.labels ?? [])].map((l) => l.innerText).join(" ") || own
      || e.getAttribute("placeholder") || e.getAttribute("title") || e.querySelector?.("img[alt]")?.alt || e.getAttribute("alt") || e.getAttribute("name"), 100);
  };
  const line = (e, k) => {
    const n = name(e), more = [];
    if (k === "link") { const to = e.href ?? ""; more.push("→ " + tidy(to.startsWith(location.origin + "/") ? to.slice(location.origin.length) : to, 120)); }
    if (k === "list") more.push(`= "${tidy([...e.selectedOptions].map((o) => o.label).join(", "))}" of ${[...e.options].slice(0, 20).map((o) => `"${tidy(o.label, 40)}"`).join(", ")}${e.options.length > 20 ? ` and ${e.options.length - 20} more` : ""}`);
    // What is typed into a password field is nobody's to read.
    if (/^(textbox|searchbox|combobox|slider|spinbutton)$/.test(k) && (e.value ?? e.innerText)) more.push(`= "${e.type === "password" ? "•••" : tidy(e.value ?? e.innerText)}"`);
    if (e.checked || e.getAttribute("aria-checked") === "true") more.push("checked");
    if (e.getAttribute("aria-selected") === "true") more.push("selected");
    if (e.getAttribute("aria-expanded")) more.push(e.getAttribute("aria-expanded") === "true" ? "open" : "closed");
    if (e.disabled || e.getAttribute("aria-disabled") === "true") more.push("disabled");
    if (e === e.getRootNode().activeElement) more.push("focused");
    return `[${ref(e)}] ${k}${n ? ` "${n}"` : ""}${more.length ? " " + more.join(" ") : ""}`;
  };
  const shown = (e) => (e.checkVisibility?.({ opacityProperty: true, visibilityProperty: true }) ?? true) || getComputedStyle(e).display === "contents";
  const outline = () => {
    const all = [];
    let text = "", head = "";
    const end = () => { const t = tidy(text, 1000); if (t) all.push(head + t); text = head = ""; };
    const walk = (node) => {
      if (node.nodeType === 3) { text += node.data; return; }
      if (node.nodeType !== 1 || /^(script|style|noscript|template|head|svg)$/.test(node.localName)) return;
      if (!shown(node) || node.getAttribute("aria-hidden") === "true") return;
      const k = kind(node);
      if (k) { text += ` ${line(node, k)} `; if (k !== "link") end(); return; }
      if (node.localName === "iframe") {
        end();
        let inside = null;
        try { inside = node.contentDocument; } catch { /* another site's */ }
        if (inside?.body) walk(inside.body); else all.push(`(a frame of ${tidy(node.src, 120) || "another page"}, which is not read)`);
        return;
      }
      if (node.localName === "img") { if (node.alt) text += ` (picture: ${tidy(node.alt, 80)}) `; return; }
      const block = !getComputedStyle(node).display.startsWith("inline") && getComputedStyle(node).display !== "contents";
      if (block) end();
      const level = /^h([1-6])$/.exec(node.localName)?.[1];
      if (level) head = "#".repeat(+level) + " ";
      else if (node.localName === "li") head = "- ";
      if (node.localName === "dialog" || /^(alert|dialog|alertdialog)$/.test(node.getAttribute("role") ?? "")) all.push(`(${node.getAttribute("role") ?? "dialog"})`);
      for (const c of (node.shadowRoot ?? (node.localName === "slot" && node.assignedNodes().length ? { childNodes: node.assignedNodes() } : node)).childNodes) walk(c);
      if (/^(td|th)$/.test(node.localName)) text += " | ";
      else if (block) end();
    };
    if (document.body) walk(document.body);
    end();
    return all;
  };
  const get = (n) => { const e = by.get(n)?.deref(); return e?.isConnected ? e : null; };
  const GONE = "That is not on the page any more. Read it again.";
  globalThis.deckHands = {
    outline,
    place(n) {
      const e = get(n);
      if (!e) return { why: GONE };
      e.scrollIntoView({ block: "center", inline: "center", behavior: "instant" });
      const r = [...e.getClientRects()].find((r) => r.width > 0 && r.height > 0);
      if (!r) return { why: "That is there and takes no place on the page, so it cannot be pressed." };
      let [x, y] = [r.x + r.width / 2, r.y + r.height / 2];
      let hit = e.ownerDocument.elementFromPoint(x, y);
      while (hit?.shadowRoot) { const in_ = hit.shadowRoot.elementFromPoint(x, y); if (!in_ || in_ === hit) break; hit = in_; }
      const within = (a, b) => { for (let p = b; p; p = p.parentNode ?? p.host) if (p === a) return true; return false; };
      if (hit && !within(e, hit) && !within(hit, e) && ![...(e.labels ?? [])].some((l) => within(l, hit))) return { why: `Something is over it: ${hit.localName}${hit.id ? "#" + hit.id : ""} "${tidy(hit.innerText, 80)}".` };
      for (let w = e.ownerDocument.defaultView; w !== globalThis.top && w.frameElement; w = w.parent) { const f = w.frameElement.getBoundingClientRect(); x += f.x + w.frameElement.clientLeft; y += f.y + w.frameElement.clientTop; }
      return { x, y };
    },
    take(n) {
      const e = get(n);
      if (!e) return { why: GONE };
      if (e.type === "file") return { why: "Only the person gives a page files." };
      if (e.disabled || e.readOnly) return { why: "Nothing can be typed there: it is " + (e.disabled ? "disabled." : "read-only.") };
      e.scrollIntoView({ block: "center", behavior: "instant" });
      e.focus();
      if (e.select) e.select();
      else if (e.isContentEditable) e.ownerDocument.getSelection().selectAllChildren(e);
      else return { why: "That is not something to type into." };
      return {};
    },
    choose(n, what) {
      const e = get(n);
      if (!e) return { why: GONE };
      if (e.localName !== "select") return { why: "That is not a list. Press it instead." };
      const at = [...e.options].findIndex((o) => tidy(o.label) === tidy(what) || o.value === what);
      if (at < 0) return { why: `There is no “${what}” in it.` };
      e.selectedIndex = at;
      for (const t of ["input", "change"]) e.dispatchEvent(new Event(t, { bubbles: true }));
      return {};
    },
    scroll(by) { const e = document.scrollingElement; e.scrollBy({ top: by * innerHeight * 0.9, behavior: "instant" }); return { at: Math.round(e.scrollTop), of: e.scrollHeight - innerHeight }; },
  };
})();
