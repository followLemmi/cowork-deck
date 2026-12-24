#!/usr/bin/env node
/** Measured contrast of the new interface (ADR-0021), from `src/next/tokens.css`.
 *
 *  Text on glass has no one background: what is behind the glass moves. So each
 *  colour is measured over every ground it can have behind it, and the worst is what
 *  counts.
 *
 *  WCAG 2.2 AA: 4.5 for text, 3.0 for what is drawn. Run by `npm run contrast`. */

import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const css = readFileSync(fileURLToPath(new URL("../src/next/tokens.css", import.meta.url)), "utf8");

function tokens(theme) {
  const at = css.indexOf(`[data-theme="${theme}"] {`);
  if (at < 0) throw new Error(`no ${theme} theme in tokens.css`);
  const block = css.slice(at, css.indexOf("}", at));
  return Object.fromEntries([...block.matchAll(/--([\w-]+):\s*([^;]+);/g)].map((m) => [m[1], m[2].trim()]));
}

function color(text) {
  const hex = text?.match(/^#([0-9a-f]{6})$/i);
  if (hex) return [...[0, 2, 4].map((i) => parseInt(hex[1].slice(i, i + 2), 16)), 1];
  const rgba = text?.match(/^rgba\(([\d.]+), ([\d.]+), ([\d.]+), ([\d.]+)\)$/);
  if (rgba) return rgba.slice(1).map(Number);
  throw new Error(`not a colour: ${text}`);
}

const over = (top, below) => [0, 1, 2].map((i) => top[i] * top[3] + below[i] * (1 - top[3])).concat(1);

function luminance(c) {
  const [r, g, b] = c.map((v) => ((v /= 255) <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function ratio(a, b) {
  const [light, dark] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (light + 0.05) / (dark + 0.05);
}

const STATES = ["work", "wait", "err", "done", "idle"];

let failed = 0;
for (const theme of ["dark", "light"]) {
  const t = tokens(theme);
  const c = (name) => color(t[name]);
  const on = (name, under) => under.map((g) => over(c(name), g));

  const window = [c("bg"), ...["glow-a", "glow-b", "glow-c"].map((g) => over(c(g), c("bg")))];
  const stage = on("surface", window);
  const sheet = [c("raised")];
  // What scrolls under a bar: the ground, a sheet, and text, which the blur spreads
  // until it is at most a fifth of what is there.
  const page = [...stage, ...sheet].flatMap((g) => [g, over([...c("fg").slice(0, 3), 0.2], g)]);
  const sides = { "the sidebar": on("tint", window), "the solid sidebar": [c("solid")] };

  // Where, over what, what is written there, and what is only drawn there.
  const cases = [
    ["the bare window", window, ["fg", "mid", "work"], []],
    ["the stage", stage, ["fg", "mid", "dim", "accent", ...STATES], []],
    ["code and fields on the stage", on("hover", stage), ["fg", "mid", "accent", "err"], []],
    ["an open file", [...stage, ...on("hover", stage)], ["fg", "dim", "code-word", "code-text", "code-number", "code-type", "code-name"], []],
    ["the solid stage", [c("solid")], ["fg", "mid", "dim", ...STATES], []],
    ["a sheet", sheet, ["fg", "mid", "dim"], STATES],
    // `.codeline`, which is a sheet with this much of a colour in it.
    ["a line that was added", [over([...c("done").slice(0, 3), 0.13], c("raised"))], ["fg", "dim", "done"], []],
    ["a line that was removed", [over([...c("err").slice(0, 3), 0.12], c("raised"))], ["fg", "dim", "err"], []],
    ["a comment on a line", [over([...c("accent").slice(0, 3), 0.12], c("raised"))], ["fg"], []],
    ["a sheet, hovered", on("hover", sheet), ["fg", "mid", "dim"], STATES],
    ["a bar over a page", on("tint", page), ["fg", "mid", ...STATES], ["accent"]],
    ["what waits in a bar", on("hover", on("tint", page)), ["fg", "mid"], []],
    ["a filled button", [c("accent-fill")], ["on-accent"], []],
    ...Object.entries(sides).flatMap(([where, under]) => [
      [where, under, ["fg", "mid", "dim", "wait"], [...STATES, "accent"]],
      [`${where}, hovered`, on("hover", under), ["fg", "wait"], STATES],
      [`${where}, selected`, on("on", under), ["fg", "wait"], STATES],
    ]),
  ].flatMap(([where, under, written, drawn]) => {
    const worst = (name) => Math.min(...under.map((g) => ratio(c(name), g)));
    return [...written.map((n) => [n, where, worst(n), 4.5]), ...drawn.map((n) => [n, where, worst(n), 3])];
  });

  const bad = cases.filter(([, , r, need]) => r < need);
  const tight = cases.reduce((a, b) => (b[2] / b[3] < a[2] / a[3] ? b : a));
  console.log(`  next, ${theme}: ${cases.length} measured, the tightest is --${tight[0]} on ${tight[1]}, ${tight[2].toFixed(2)} of ${tight[3]}`);
  for (const [name, where, r, need] of bad) console.log(`    --${name} on ${where}: ${r.toFixed(2)}   <<< FAILS ${need}`);
  failed += bad.length;
}
process.exit(failed ? 1 : 0);
