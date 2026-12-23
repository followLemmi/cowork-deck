// By which components an element was made, and in which file, where a framework in its
// development build says so. It runs in the page's own world and may be lied to: what it
// says is a hint for whoever looks in the code.
((x, y) => {
  let e = document.elementFromPoint(x, y);
  while (e?.shadowRoot) { const in_ = e.shadowRoot.elementFromPoint(x, y); if (!in_ || in_ === e) break; e = in_; }
  const names = [];
  let source = null;
  const add = (n) => { if (typeof n === "string" && n && names[names.length - 1] !== n && names.length < 6) names.push(n.slice(0, 80)); };
  // Of React 19, which keeps where each was made as the stack of an error.
  const line = (stack) => String(stack ?? "").split("\n").map((l) => /(https?:\/\/[^\s)]+|file:\/\/[^\s)]+):(\d+):\d+/.exec(l)).find((m) => m && !/node_modules|\/@|react/.test(m[1]));
  for (let n = e; n && !names.length; n = n.parentElement) {
    const key = Object.keys(n).find((k) => k.startsWith("__reactFiber$"));
    for (let f = key && n[key]; f; f = f.return) {
      const t = f.type?.render ?? f.type?.type ?? f.type;
      if (typeof t === "function") add(t.displayName || t.name);
      const at = f._debugSource;
      if (!source && at?.fileName) source = `${at.fileName}:${at.lineNumber}`;
      const m = !source && f._debugStack && line(f._debugStack.stack);
      if (m) source = `${m[1].replace(/^https?:\/\/[^/]+/, "").replace(/\?.*$/, "")}`;
    }
    for (let v = n.__vueParentComponent; v; v = v.parent) { add(v.type?.name || v.type?.__name); source ||= v.type?.__file ?? null; }
    const s = n.__svelte_meta?.loc;
    if (s?.file) { source ||= `${s.file}:${s.line + 1}`; add(s.file.split("/").pop().replace(/\.svelte$/, "")); }
  }
  return { names, source: source && String(source).slice(0, 300) };
})
