// Runs inside every page: tells the viewer what a picture cannot show.
(() => {
  if (window.__deckCopy) return;
  const say = (o) => window.__deck?.(JSON.stringify(o));
  let cursor = "", open;
  addEventListener("mousemove", (e) => {
    const t = e.target, text = t.closest?.("input,textarea,[contenteditable]") && !/button|checkbox|radio|submit|range|color|file/.test(t.type);
    let c = getComputedStyle(t).cursor;
    if (c === "auto") c = text ? "text" : t.closest?.("a[href]") ? "pointer" : t.childNodes[0]?.nodeType === 3 ? "text" : "default";
    if (c !== cursor) say({ t: "cursor", c: (cursor = c) });
  }, { capture: true, passive: true });
  // A <select> opens its list in a window of its own, which no picture contains.
  addEventListener("mousedown", (e) => {
    const s = e.target.closest?.("select");
    if (!s || s.multiple || s.size > 1 || s.disabled || !e.isTrusted) return;
    e.preventDefault(); s.focus(); open = s;
    const r = s.getBoundingClientRect();
    say({ t: "select", x: r.left, y: r.bottom, w: r.width, at: s.selectedIndex, items: [...s.options].map((o) => [o.label, o.disabled]) });
  }, true);
  window.__deckPick = (i) => { if (!open || i < 0) return; open.selectedIndex = i; for (const n of ["input", "change"]) open.dispatchEvent(new Event(n, { bubbles: true })); };
  window.__deckCopy = () => { const a = document.activeElement; return a?.selectionStart != null && a.selectionEnd > a.selectionStart ? a.value.slice(a.selectionStart, a.selectionEnd) : String(getSelection()); };
})();
