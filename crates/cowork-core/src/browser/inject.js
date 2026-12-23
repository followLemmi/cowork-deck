// Runs in every frame of a page, in a world the page itself cannot see, and tells the
// viewer what a picture does not show.
(() => {
  if (globalThis.deckPick) return;
  const say = (o) => globalThis.deckPage?.(JSON.stringify(o));
  let cursor = "", open;
  addEventListener("mousemove", (e) => {
    const t = e.target;
    if (!(t instanceof Element)) return;
    const text = t.closest("input,textarea,[contenteditable]") && !/button|checkbox|radio|submit|reset|range|color|file|image/.test(t.type);
    let c = getComputedStyle(t).cursor;
    if (c === "auto") c = text ? "text" : t.closest("a[href]") ? "pointer" : t.childNodes[0]?.nodeType === 3 ? "text" : "default";
    // A picture of its own is somewhere the viewer cannot read it from.
    if (c.includes("url(")) c = c.split(",").pop().trim();
    if (c !== cursor) say({ t: "cursor", is: (cursor = c) });
  }, { capture: true, passive: true });
  addEventListener("mouseout", (e) => { if (!e.relatedTarget) cursor = ""; }, { capture: true, passive: true });

  // The list of a <select> opens in a window of its own, which no picture contains.
  addEventListener("mousedown", (e) => {
    const s = e.target.closest?.("select");
    if (!s || s.multiple || s.size > 1 || s.disabled || e.button || !e.isTrusted) return;
    e.preventDefault(); s.focus(); open = s;
    const r = s.getBoundingClientRect();
    // From where it was pressed: a frame does not know where it is in the page.
    say({ t: "select", dx: r.left - e.clientX, dy: r.bottom - e.clientY, w: r.width, at: s.selectedIndex, items: [...s.options].slice(0, 2000).map((o) => [o.label, o.disabled || !!o.closest("optgroup")?.disabled]) });
  }, true);
  globalThis.deckPick = (i) => {
    if (!open || i < 0 || i === open.selectedIndex) return;
    open.selectedIndex = i;
    for (const n of ["input", "change"]) open.dispatchEvent(new Event(n, { bubbles: true }));
  };

  // The browser does not say when only this changes.
  if (top === globalThis) {
    let was = document.title, soon;
    const look = () => { soon = 0; if (document.title !== was) say({ t: "title", is: (was = document.title) }); };
    new MutationObserver(() => { soon ||= setTimeout(look, 200); }).observe(document, { subtree: true, childList: true, characterData: true });
  }

  // After the page's own handlers, which may put something else on the clipboard.
  const chosen = () => {
    const a = document.activeElement;
    return a?.selectionStart != null && a.selectionEnd > a.selectionStart ? a.value.slice(a.selectionStart, a.selectionEnd) : String(getSelection());
  };
  for (const n of ["copy", "cut"]) addEventListener(n, (e) => { const text = (e.defaultPrevented && e.clipboardData?.getData("text/plain")) || chosen(); if (text) say({ t: "copied", text }); });
})();
