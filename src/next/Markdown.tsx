/** What an agent wrote, drawn from the parser's tokens.
 *
 *  Elements are made one by one and never out of a string of HTML, so there is
 *  nothing to sanitise: HTML in the source comes out as the characters it is. An
 *  image on the web is a link, because loading one tells whoever it belongs to that it
 *  was read. One of the agent's own files is shown. */
import { lexer, type Token, type Tokens } from "marked";
import { showable } from "./attach";
import { namesFile, OpenCode } from "./code";
import { Code, Shown } from "./Shown";
import { createContext, memo, useContext, type MouseEvent, type ReactNode } from "react";

/** A cell of a table with more than a word or two in it may take several lines. */
export const long = (text: string) => (text.length > 16 ? "long" : undefined);

/** Opens a page in the person's browser. */
export const OpenLink = createContext<(url: string) => void>(() => {});

/** `raw` if it is a page on the web. What else it can be is a file, a script, or a
 *  path relative to something nobody here knows. */
export function webPage(raw: string): string | null {
  try {
    const url = new URL(raw);
    return /^https?:$/.test(url.protocol) ? url.href : null;
  } catch {
    return null;
  }
}

/** A web page, opened outside the window. Anything else is shown as text. */
export function Link({ to, children }: { to: string; children: ReactNode }) {
  const open = useContext(OpenLink);
  const href = webPage(to);
  if (!href) return <Named text={to}>{children}</Named>;
  const click = (e: MouseEvent) => {
    e.preventDefault();
    if (e.button < 2) open(href);
  };
  return <a href={href} title={href} rel="noreferrer" onClick={click} onAuxClick={click}>{children}</a>;
}

/** Text that may be the name of a file, which then opens. */
export function Named({ text, children }: { text: string; children?: ReactNode }) {
  const open = useContext(OpenCode);
  const file = open && namesFile(text);
  const shown = children ? <span className="mono">{children}</span> : <code>{text}</code>;
  return file ? <button type="button" className="names-file" title={`Open ${file.path}`} onClick={() => open(file.path, file.line)}>{shown}</button> : shown;
}

/** A file named in the middle of a sentence. */
const FILE = /((?:[\w@.-]+\/)*[\w@-][\w@.-]*\.[a-z]{1,5})(?![\w/-])/;

/** Agents name files to each other without setting them apart. */
const files = (text: string): ReactNode => text.split(FILE).map((part, i) => (i % 2 && namesFile(part) ? <Named key={i} text={part} /> : part));

function inline(tokens: Token[] | undefined, raw: string, letter = false): ReactNode {
  if (!tokens) return letter ? files(raw) : raw;
  return tokens.map((t, i) => {
    const inside = () => inline("tokens" in t ? t.tokens : undefined, "text" in t ? t.text : t.raw, letter);
    switch (t.type) {
      case "strong": return <strong key={i}>{inside()}</strong>;
      case "em": return <em key={i}>{inside()}</em>;
      case "del": return <del key={i}>{inside()}</del>;
      case "codespan": return <Named key={i} text={t.text} />;
      case "br": return <br key={i} />;
      case "link": return <Link key={i} to={t.href}>{inside()}</Link>;
      case "image": return showable(t.href) ? <Shown key={i} path={t.href} about={t.text} /> : <Link key={i} to={t.href}>{t.text || "Image"}</Link>;
      default: return <span key={i}>{inside()}</span>;
    }
  });
}

/** What a point is about: its first few words, up to a stop, when more comes after them. */
const ABOUT = /^([^\n]{2,70}?[.:])\s+(?=\S)/;

/** A point of a letter with what it is about set apart, unless who wrote it did so. */
function pointed(tokens: Token[]): Token[] {
  const first = tokens[0] as Tokens.Generic | undefined;
  const words = first?.tokens?.[0] as Tokens.Generic | undefined;
  if (!first || !words || words.type !== "text" || first.tokens!.some((t) => t.type === "strong")) return tokens;
  const about = ABOUT.exec(words.text)?.[1];
  if (!about) return tokens;
  const text = (t: string) => ({ type: "text", raw: t, text: t });
  const apart = [{ type: "strong", raw: about, text: about, tokens: [text(about)] }, text(words.text.slice(about.length)), ...first.tokens!.slice(1)];
  return [{ ...first, tokens: apart } as Token, ...tokens.slice(1)];
}

/** A block of code that was written to its end. */
const FENCED = /^ {0,3}(`{3,}|~{3,})[^]*\n {0,3}\1[`~]*\s*$/;

function blocks(tokens: Token[], letter = false): ReactNode {
  return tokens.map((token, i) => {
    const t = token as Tokens.Generic;
    switch (t.type) {
      case "space": case "def": case "checkbox": return null;
      case "heading": {
        // The conversation's own title is the second level.
        const H = `h${Math.min(6, t.depth + 2)}` as "h3";
        return <H key={i}>{inline(t.tokens, t.raw, letter)}</H>;
      }
      // What is shown is no part of a sentence, and a paragraph holds nothing else.
      case "paragraph": return t.tokens?.some((x) => x.type === "image" && showable(x.href)) ? <div key={i} className="shows">{inline(t.tokens, t.raw, letter)}</div> : <p key={i}>{inline(t.tokens, t.raw, letter)}</p>;
      case "text": return <span key={i}>{inline(t.tokens, t.text, letter)}</span>;
      case "code": return <Code key={i} text={t.text} whole={FENCED.test(t.raw)} />;
      case "blockquote": return <blockquote key={i}>{blocks(t.tokens!, letter)}</blockquote>;
      case "hr": return <hr key={i} />;
      case "list": {
        const items = (t.items as Tokens.ListItem[]).map((item, n) => (
          <li key={n} className={item.task ? "task" : undefined}>
            {item.task && <input type="checkbox" checked={!!item.checked} disabled aria-label={item.checked ? "Done" : "Not done"} />}
            {blocks(letter ? pointed(item.tokens) : item.tokens, letter)}
          </li>
        ));
        return t.ordered ? <ol key={i} start={t.start || 1}>{items}</ol> : <ul key={i}>{items}</ul>;
      }
      case "table": {
        const { header, rows } = t as unknown as Tokens.Table;
        const cell = (c: Tokens.TableCell) => ({ className: long(c.text), style: { textAlign: c.align ?? undefined } });
        return (
          <div key={i} className="table" tabIndex={0}>
            <table>
              <thead><tr>{header.map((c, n) => <th key={n} {...cell(c)}>{inline(c.tokens, c.text, letter)}</th>)}</tr></thead>
              <tbody>{rows.map((r, m) => (
                <tr key={m}>{r.map((c, n) => <td key={n} {...cell(c)}>{inline(c.tokens, c.text, letter)}</td>)}</tr>
              ))}</tbody>
            </table>
          </div>
        );
      }
      default: return <p key={i}>{t.raw.trim()}</p>;
    }
  });
}

/** A finished block keeps its element while the text after it grows. */
const Part = memo(function Part({ raw, letter }: { raw: string; letter?: boolean }) {
  return <>{blocks(lexer(raw, { gfm: true, breaks: !!letter }), letter)}</>;
});

/** A link whose address is still being written is its words until then. */
const HALF_LINK = /!?\[([^[\]\n]*)\]\([^\s()]*$/;

/** `letter`: it is what one agent wrote to another. Its lines end where they end, and what
 *  each point is about and the files it names are set apart. */
export const Markdown = memo(function Markdown({ text, letter }: { text: string; letter?: boolean }) {
  const tokens = lexer(text.replace(HALF_LINK, "$1"), { gfm: true, breaks: !!letter });
  // A link whose address stands elsewhere needs the whole text.
  const whole = Object.keys(tokens.links).length > 0;
  return <div className="md">{whole ? blocks(tokens, letter) : tokens.map((t, i) => (t.type === "space" ? null : <Part key={i} raw={t.raw} letter={letter} />))}</div>;
});
