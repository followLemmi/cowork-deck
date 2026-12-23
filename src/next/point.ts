/** A part of a page that a person points at, to say something about it to a session. What
 *  it is comes from `crates/cowork-core/src/browser/point.rs`. */

export interface Box { x: number; y: number; w: number; h: number }

export interface Part {
  url: string;
  title: string;
  /** An area was drawn, and the element is what holds all of it. */
  area: boolean;
  /** What it says, and what it is. */
  name: string;
  tag: string;
  selector: string;
  html: string;
  /** What is in an area, each with its words. */
  inside?: string[];
  /** The page it is in, where that is a frame of this one. */
  frame: string | null;
  view: { w: number; h: number };
  /** By the page's framework: the components it is made by, innermost first. */
  made?: { names?: string[]; source?: string | null } | null;
  /** A PNG, in base64. */
  picture: string;
}

/** On one line, as code, whatever is in it. */
function code(text: string): string {
  const line = text.replace(/\s+/g, " ").trim();
  const longest = Math.max(0, ...(line.match(/`+/g) ?? []).map((t) => t.length));
  const fence = "`".repeat(longest + 1);
  return longest ? `${fence} ${line} ${fence}` : fence + line + fence;
}

/** What the session is told: the person's own words, and then where to look. */
export function messageAbout(p: Part, words: string): string {
  const names = p.made?.names ?? [];
  const lines = [
    `Page: ${code(p.url)}${p.frame ? `, in its frame ${code(p.frame)}` : ""}, ${p.view.w} by ${p.view.h}`,
    `${p.area ? "The area is in" : "Element"}: ${code(p.selector)}`,
    ...(p.inside?.length ? [`In it: ${p.inside.map(code).join(", ")}`] : [`HTML: ${code(p.html)}`]),
    ...(names.length ? [`Made by: ${code(names.join(" < "))}`] : []),
    ...(p.made?.source ? [`Source: ${code(p.made.source)}`] : []),
  ];
  return `${words.trim()}\n\nThis is about a part of a page, which the attached picture shows. Quoted from the page:\n\n${lines.map((l) => `- ${l}`).join("\n")}`;
}

export function pictureOf(p: Part): File {
  return new File([Uint8Array.from(atob(p.picture), (c) => c.charCodeAt(0))], "part-of-the-page.png", { type: "image/png" });
}
