/** What an agent shows with its words: a picture, a video or a page it made (#735). */
import { useCallback, useContext, useEffect, useRef, useState } from "react";
import { Thumb } from "./Attachments";
import { FilesOf, Saying, shown, showable, shownAt, Within } from "./attach";
import type { Host } from "./host";
import { messageOf } from "./host";
import { Button, Icon } from "./parts";

const nameOf = (path: string) => path.slice(path.lastIndexOf("/") + 1);

/** One that cannot be shown is named. */
const Missing = ({ path, why }: { path: string; why?: string }) => (
  <span className="chip" title={path}><Icon name="file" /><span className="cut">{nameOf(path)}</span><span className="dim">{why ?? "cannot be shown"}</span></span>
);

export function Shown({ path, about }: { path: string; about: string }) {
  const host = useContext(FilesOf);
  const session = useContext(Within);
  const item = useContext(Saying);
  if (!host || session === null || item === null) return <Missing path={path} />;
  const Kind = { picture: Picture, video: Video, page: Page }[showable(path)!];
  return <figure><Kind host={host} session={session} item={item} path={path} name={about || nameOf(path)} />{about && <figcaption>{about}</figcaption>}</figure>;
}

interface One { host: Host; session: string; item: number; path: string; name: string }

function Picture({ host, session, item, path, name }: One) {
  const get = useCallback(() => shownAt(host, session, item, path), [host, session, item, path]);
  return <Thumb look="shown" name={name} get={get} instead={<Missing path={path} />} />;
}

/** Fetched once it is wanted: it may be large, and a phone may pay for it. */
function Video({ host, session, item, path, name }: One) {
  const [at, setAt] = useState<"here" | "coming" | { url: string } | { why: string }>("here");
  if (typeof at === "object" && "why" in at) return <Missing path={path} why={at.why} />;
  if (typeof at === "object") return <video className="shown" src={at.url} aria-label={name} controls autoPlay playsInline onError={() => setAt({ why: "cannot be played here" })} />;
  return (
    <button type="button" className="shown to-play" disabled={at === "coming"} onClick={() => { setAt("coming"); shownAt(host, session, item, path).then((url) => setAt({ url }), (why) => setAt({ why: messageOf(why) })); }}>
      <Icon name="chevron" /><span aria-label={at === "coming" ? undefined : `Play ${name}`}>{at === "coming" ? "Getting it…" : "Play the video"}</span>
    </button>
  );
}

/** How tall a page may stand between the words. */
const LOW = 120, HIGH = 520;
/** Says how tall the page is, as long as it is there. */
const TALL = "<script>new ResizeObserver(()=>parent.postMessage({tall:document.documentElement.offsetHeight},'*')).observe(document.documentElement)</script>";

function Page({ host, session, item, path, name }: One) {
  const [html, setHtml] = useState<string | null>(null);
  const [why, setWhy] = useState<string | null>(null);
  useEffect(() => {
    let gone = false;
    shown(host, session, item, path).then((b) => b.text()).then((t) => { if (!gone) setHtml(t); }, (why) => { if (!gone) setWhy(messageOf(why)); });
    return () => { gone = true; };
  }, [host, session, item, path]);
  if (why || !host.mockup) return <Missing path={path} why={why ?? undefined} />;
  if (html === null) return <span className="shown dim to-play">Getting {name}…</span>;
  return <Drawn address={host.mockup} html={html} name={name} />;
}

/** A page given as code, if that is a whole one and not a piece under discussion. A
 *  drawing is one with nothing else on it. */
export function pageIn(code: string): string | null {
  if (/^\s*(<!doctype html|<html[\s>])/i.test(code)) return code;
  return /^\s*(<\?xml[^>]*>\s*)?<svg[\s>][^]*<\/svg>\s*$/i.test(code) ? `<!doctype html><meta charset="utf-8"><style>body{margin:0}svg{display:block;max-width:100%}</style>${code}` : null;
}

/** Code that an agent wrote into its answer. Where that draws something, it is drawn:
 *  they do it whether or not they are told to use a file. */
export function Code({ text, whole }: { text: string; whole: boolean }) {
  const address = useContext(FilesOf)?.mockup;
  const said = useContext(Saying) !== null;
  const [asCode, setAsCode] = useState(false);
  const code = <pre tabIndex={0}><code>{text}</code></pre>;
  const html = address && said && whole ? pageIn(text) : null;
  if (!html) return code;
  return (
    <div className="drawn">
      {asCode ? code : <Drawn address={address!} html={html} name="What the code draws" />}
      <Button aria-pressed={asCode} onClick={() => setAsCode(!asCode)}>Code</Button>
    </div>
  );
}

function Drawn({ address, html, name }: { address: string; html: string; name: string }) {
  const [large, enlarge] = useState(false);
  const dialog = useRef<HTMLDialogElement>(null);
  useEffect(() => { if (large) dialog.current?.showModal?.(); }, [large]);
  return (
    <span className="mockup">
      {/* It would run twice, and what was done in one is not in the other. */}
      {!large && <Frame address={address} html={html} name={name} />}
      <Button className="square" aria-label={`Show ${name} large`} title="Show it large" onClick={() => enlarge(true)}><Icon name="out" /></Button>
      {large && (
        <dialog className="enlarged page-large" ref={dialog} aria-label={name} onClose={() => enlarge(false)}>
          <Frame address={address} html={html} name={name} whole />
          <Button className="square" aria-label="Close" onClick={() => dialog.current?.close()}><Icon name="close" /></Button>
        </dialog>
      )}
    </span>
  );
}

/** The page, a stranger to this one: it runs in a frame without an origin, whose own
 *  rules keep it off the network, and this page's keep the frame from going elsewhere. */
function Frame({ address, html, name, whole }: { address: string; html: string; name: string; whole?: boolean }) {
  const frame = useRef<HTMLIFrameElement>(null);
  const [tall, setTall] = useState(LOW);
  useEffect(() => {
    let given = false;
    const hear = (e: MessageEvent) => {
      if (e.source !== frame.current?.contentWindow) return;
      if (e.data?.ready === true && !given) {
        given = true;
        // It has no origin to name.
        frame.current!.contentWindow!.postMessage({ html: html + TALL }, "*");
      } else if (Number.isFinite(e.data?.tall)) setTall(Math.min(HIGH, Math.max(LOW, e.data.tall)));
    };
    addEventListener("message", hear);
    // Only now, or it says that it is ready before anybody listens.
    frame.current!.src = address;
    return () => removeEventListener("message", hear);
  }, [address, html]);
  return <iframe ref={frame} title={name} sandbox="allow-scripts" referrerPolicy="no-referrer" style={whole ? undefined : { height: tall }} />;
}
