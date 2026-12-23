// What a person points at on a page, in words that find it in the code again. It runs in
// a world of its own, but for `deckMade`, which needs what the page's framework keeps.
(() => {
  if (globalThis.deckPoint) return;
  const tidy = (t, most) => { const s = (t ?? "").replace(/\s+/g, " ").trim(); return s.length > most ? s.slice(0, most) + "…" : s; };
  /** The innermost at a point, through frames of this site and shadow roots. */
  const hit = (x, y) => {
    let root = document, dx = 0, dy = 0, e = null;
    for (;;) {
      const in_ = root.elementFromPoint(x - dx, y - dy);
      if (!in_ || in_ === e) break;
      e = in_;
      if (e.shadowRoot) { root = e.shadowRoot; continue; }
      if (e.localName !== "iframe") break;
      let inside = null;
      try { inside = e.contentDocument; } catch { /* another site's */ }
      if (!inside?.documentElement) break;
      const r = e.getBoundingClientRect();
      dx += r.x + e.clientLeft; dy += r.y + e.clientTop; root = inside;
    }
    return e && { e, dx, dy };
  };
  const box = ({ e, dx, dy }) => { const r = e.getBoundingClientRect(); return { x: r.x + dx, y: r.y + dy, w: r.width, h: r.height }; };
  const above = (e) => e.parentElement ?? e.getRootNode().host ?? null;
  /** What is pointed at: the innermost at a point, or what holds all of an area. */
  const meant = (x, y, w, h) => {
    if (!w || !h) return hit(x, y);
    const got = hit(x + w / 2, y + h / 2);
    if (!got) return null;
    const holds = (e) => { const b = box({ ...got, e }); return b.x <= x + 1 && b.y <= y + 1 && b.x + b.w >= x + w - 1 && b.y + b.h >= y + h - 1; };
    for (let e = got.e; e; e = above(e)) if (holds(e)) return { ...got, e };
    return got;
  };
  const name = (e) => {
    const own = e.getAttribute("aria-label") || (/^(input|select|textarea)$/.test(e.localName) ? e.labels?.[0]?.innerText || e.getAttribute("placeholder") || e.name : e.getAttribute("alt") || e.innerText);
    return tidy(own, 60);
  };
  /** One that finds it and nothing else, and as short as that allows. */
  const selector = (e) => {
    const root = e.getRootNode(), esc = CSS.escape;
    const one = (s) => { try { return root.querySelectorAll(s).length === 1; } catch { return false; } };
    const sure = (n) => {
      // An id with a number in it was often made up when the page was.
      if (n.id && !/\d{3}|^:|[«»]/.test(n.id) && one("#" + esc(n.id))) return "#" + esc(n.id);
      for (const a of ["data-testid", "data-test", "data-cy", "name"]) {
        const v = n.getAttribute(a);
        const s = v && `${n.localName}[${a}=${JSON.stringify(v)}]`;
        if (s && one(s)) return s;
      }
      return null;
    };
    const step = (n) => {
      const kin = [...(n.parentNode?.children ?? [])];
      const classes = [...n.classList].filter((c) => !/[:[\]/]|\d{3}/.test(c)).slice(0, 3).map((c) => "." + esc(c)).join("");
      const s = n.localName + classes;
      return kin.filter((k) => k.matches(s)).length > 1 ? `${s}:nth-of-type(${kin.filter((k) => k.localName === n.localName).indexOf(n) + 1})` : s;
    };
    let path = "", steps = 0;
    for (let n = e; n; n = n.parentElement) {
      const s = sure(n);
      path = (s ?? step(n)) + (path && " > " + path);
      // A place in a row says little by itself, so what is around it is said too.
      if (s || (one(path) && (++steps > 3 || !path.includes(":nth-of-type")))) break;
    }
    return root.host ? `${selector(root.host)} >>> ${path}` : path;
  };
  const html = (e) => {
    const c = e.cloneNode(true);
    // What is in a password field is nobody's to pass on.
    for (const p of [c, ...c.querySelectorAll("input")]) if (p.type === "password") p.removeAttribute("value");
    for (const s of c.querySelectorAll("script, style, svg > *")) s.remove();
    return tidy(c.outerHTML, 700);
  };
  /** The largest in an area, which are what it was drawn around. */
  const inside = ({ e, dx, dy }, a) => {
    const all = [];
    const walk = (n) => {
      for (const c of (n.shadowRoot ?? n).children) {
        if (all.length > 7) return;
        let b = box({ e: c, dx, dy });
        // A heading is as wide as the page, and its words are what is drawn around.
        if (!c.children.length && c.textContent.trim()) {
          const words = c.ownerDocument.createRange();
          words.selectNodeContents(c);
          const r = words.getBoundingClientRect();
          if (r.width && r.height) b = { x: r.x + dx, y: r.y + dy, w: r.width, h: r.height };
        }
        const [w, h] = [Math.min(b.x + b.w, a.x + a.w) - Math.max(b.x, a.x), Math.min(b.y + b.h, a.y + a.h) - Math.max(b.y, a.y)];
        if (w <= 0 || h <= 0 || !b.w || !b.h) continue;
        if (w * h > 0.6 * b.w * b.h) all.push(`${selector(c)}${name(c) && ` "${name(c)}"`}`.slice(0, 300)); else walk(c);
      }
    };
    walk(e);
    return all;
  };
  globalThis.deckPoint = {
    at(x, y) {
      const got = hit(x, y);
      return got && { ...box(got), name: tidy(`${got.e.localName} ${name(got.e)}`, 60) };
    },
    take(x, y, w, h) {
      const got = meant(x, y, w, h);
      if (!got) return null;
      const b = box(got), area = w && h ? { x, y, w, h } : b, around = 16;
      const [left, top] = [Math.max(0, area.x - around), Math.max(0, area.y - around)];
      const [right, bottom] = [Math.min(innerWidth, area.x + area.w + around), Math.min(innerHeight, area.y + area.h + around)];
      return {
        url: location.href, title: tidy(document.title, 200), area: !!(w && h), name: name(got.e), tag: got.e.localName, selector: selector(got.e).slice(0, 1000), html: html(got.e), inside: w && h ? inside(got, area) : [],
        frame: got.e.ownerDocument === document ? null : got.e.ownerDocument.location.href, view: { w: innerWidth, h: innerHeight },
        clip: { x: left + scrollX, y: top + scrollY, width: Math.max(1, right - left), height: Math.max(1, bottom - top) }, ratio: devicePixelRatio,
        middle: [area.x + area.w / 2, area.y + area.h / 2],
      };
    },
  };
})();
