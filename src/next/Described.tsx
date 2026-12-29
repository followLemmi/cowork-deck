/** What was written on GitHub: Markdown with HTML in it, which templates and robots
 *  use a good deal, for parts that unfold and for remarks nobody is to see.
 *
 *  It is parsed into a document of its own, where nothing loads and no script runs,
 *  and drawn from that with the elements named here and none of their attributes.
 *  As in `Markdown`, an image is a link. */
import { marked } from "marked";
import { createElement, memo, type ReactNode } from "react";
import { Link, long, Markdown, Named } from "./Markdown";

/** Drawn as what they are. Whatever is in one that is not here is drawn without it. */
const AS_IS = new Set(["p", "ul", "ol", "li", "blockquote", "pre", "strong", "em", "del", "sub", "sup", "kbd", "details", "summary", "table", "thead", "tbody", "tr", "th", "td", "dl", "dt", "dd"]);
const SAME: Record<string, string> = { b: "strong", i: "em", s: "del", strike: "del", samp: "code", tt: "code", var: "em" };
const NOTHING = new Set(["script", "style", "template", "title", "noscript", "iframe", "object", "svg", "math", "select", "textarea", "button"]);
/** Where the space between two elements is none that is seen, and React refuses it. */
const ONLY_ELEMENTS = new Set(["ul", "ol", "table", "thead", "tbody", "tr", "dl"]);

function drawn(at: Node, linked = false): ReactNode[] {
  const bare = ONLY_ELEMENTS.has(at.nodeName.toLowerCase());
  return [...at.childNodes].map((node, key): ReactNode => {
    if (node.nodeType === Node.TEXT_NODE) return bare && !node.textContent!.trim() ? null : node.textContent;
    if (!(node instanceof Element)) return null;
    const tag = SAME[node.localName] ?? node.localName;
    const inside = (now = linked) => { const all = drawn(node, now); return all.length ? all : null; };
    if (NOTHING.has(tag)) return null;
    // The page's own title is the second level.
    if (/^h[1-6]$/.test(tag)) return createElement(`h${Math.min(6, Number(tag[1]) + 2)}`, { key }, inside());
    if (tag === "br" || tag === "hr") return createElement(tag, { key });
    if (tag === "code") return at.nodeName === "PRE" || linked ? <code key={key}>{node.textContent}</code> : <Named key={key} text={node.textContent!} />;
    if (tag === "a") { const to = node.getAttribute("href"); return to ? <Link key={key} to={to}>{inside(true)}</Link> : <span key={key}>{inside()}</span>; }
    if (tag === "img") {
      const words = node.getAttribute("alt") || "Image";
      return linked ? words : <Link key={key} to={node.getAttribute("src") ?? ""}>{words}</Link>;
    }
    if (tag === "input") {
      const done = node.hasAttribute("checked");
      return node.getAttribute("type") === "checkbox" ? <input key={key} type="checkbox" checked={done} disabled aria-label={done ? "Done" : "Not done"} /> : null;
    }
    if (tag === "table") return <div key={key} className="table" tabIndex={0}><table>{inside()}</table></div>;
    if (tag === "ol") return <ol key={key} start={Number(node.getAttribute("start")) || 1}>{inside()}</ol>;
    if (tag === "pre") return <pre key={key} tabIndex={0}>{inside()}</pre>;
    if (tag === "li") return <li key={key} className={node.querySelector(":scope > input, :scope > p:first-child > input") ? "task" : undefined}>{inside()}</li>;
    if (tag === "td" || tag === "th") return createElement(tag, { key, className: long(node.textContent ?? "") }, inside());
    return createElement(AS_IS.has(tag) ? tag : "span", { key }, inside());
  });
}

/** `text` as GitHub would show it, or as plain Markdown if it is from elsewhere. */
export const Described = memo(function Described({ text, html = true }: { text: string; html?: boolean }) {
  if (!html) return <Markdown text={text} />;
  const page = new DOMParser().parseFromString(marked.parse(text, { async: false }), "text/html");
  return <div className="md">{drawn(page.body)}</div>;
});
