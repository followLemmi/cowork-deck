/** A project's browser: its tabs, where the one that is looked at is, and the page
 *  itself, which is a picture of one that is open where the project is (ADR-0022). */
import { useContext, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type FormEvent, type KeyboardEvent } from "react";
import type { Place } from "./App";
import type { Deck } from "./deck";
import { FilesOf } from "./attach";
import { shortOf, View, type Browser, type BrowserState, type Dialog, type Download, type List } from "./browser";
import { useMachine } from "./elsewhere";
import { OpenLink } from "./Markdown";
import type { Session, Workspace } from "./model";
import type { Listening } from "./Ports";
import { Button, Icon, Mark } from "./parts";
import { Pointing } from "./Point";
import { Others } from "./Started";
import { TabStrip } from "./TabStrip";

/** To the browser of a session's project. */
export const ToBrowser = ({ of, from, go }: { of: Workspace; from?: string; go: (to: Place) => void }) =>
  // Its picture comes through a port, and a phone cannot reach one.
  useContext(FilesOf)?.phone ? null : <Button className="square" aria-label="Browser" title={`Browser of ${of.name}`} onClick={() => go({ at: "browser", workspace: of.id, from })}><Icon name="globe" /></Button>;

const MB = 1024 * 1024;
const sized = (bytes: number) => (bytes < MB / 10 ? `${Math.max(1, Math.round(bytes / 1024))} KB` : `${(bytes / MB).toFixed(bytes < 10 * MB ? 1 : 0)} MB`);
const share = (d: { done: number; total: number }) => (d.total > 0 ? Math.min(100, Math.floor((d.done / d.total) * 100)) : null);

export function BrowserPage({ deck, workspace, from, go }: { deck: Deck; workspace: Workspace; from?: string; go: (to: Place) => void }) {
  const browser = deck.browsers.of(workspace.id);
  useEffect(() => { if (from) browser.about = from; }, [browser, from]);
  const [told, tell] = useState<Session | null>(null);
  const state = useSyncExternalStore(browser.watch, browser.read);
  const { link } = useSyncExternalStore(deck.watch, deck.read);
  const page = useRef<HTMLDivElement>(null);
  // What was missed while there was no connection.
  useEffect(() => { if (link.at === "open") void browser.refresh(); }, [browser, link.at]);
  const { known, on, problem, downloads } = state;
  const tab = known?.tabs.find((t) => t.id === on);
  const view = useMemo(() => (tab ? new View(async () => {
    const { port, key } = await browser.look(tab.id);
    return { port: await deck.host.forward(port), key };
  }, { tab: browser.turn, download: browser.downloaded }) : null), [browser, tab?.id]);

  const keys = (e: KeyboardEvent) => {
    const is = (code: string) => (e.ctrlKey || e.metaKey) && !e.altKey && e.code === code;
    const step = e.altKey && !e.ctrlKey && !e.metaKey && { ArrowLeft: "back", ArrowRight: "on" }[e.code];
    if (is("KeyT") && !e.shiftKey) browser.turn(null);
    else if (is("KeyW") && !e.shiftKey && tab) void browser.close(tab.id);
    else if (is("KeyL")) page.current?.querySelector<HTMLInputElement>(".web-address input")?.focus();
    else if (view && (is("KeyR") || e.code === "F5")) view.reload(e.shiftKey);
    else if (view && is("KeyC") && e.shiftKey) view.aim(!view.read().aiming);
    else if (view && step) view.send({ t: step });
    else return;
    e.preventDefault();
    e.stopPropagation();
  };

  const strip = known ? [...known.tabs.map((t) => ({ id: t.id, name: t.title || shortOf(t.url) || "New tab", agent: t.agent })), ...(on ? [] : [{ id: "", name: "New tab", agent: undefined }])] : [];
  return (
    <div className="web" ref={page} onKeyDownCapture={keys} data-own-keys={known?.tabs.length ? "" : undefined}>
      {strip.length > 1 && (
        <TabStrip label="Pages" tabs={strip} on={on ?? ""} look={(t) => ({ name: t.name, sign: t.agent ? <Mark status="working" label={false} /> : <Icon name="globe" /> })}
          turn={(id) => browser.turn(id || null)} close={(id) => (id ? void browser.close(id) : browser.turn(known!.tabs[known!.tabs.length - 1].id))} />
      )}
      {tab?.agent && <AtWork session={tab.agent} stop={() => void browser.stopAgent(tab.id)} />}
      {!known ? (
        <div className="blank">{problem ? <><h2>The browser cannot be had</h2><p>{problem}</p><Button look="edged" onClick={() => void browser.refresh()}>Try again</Button></> : <p role="status">Looking for the browser</p>}</div>
      ) : known.program.is !== "ready" ? <Getting browser={browser} program={known.program} />
        : tab && view ? <Shown key={tab.id} view={view} browser={browser} workspace={workspace} url={tab.url} deck={deck} go={go} told={tell} />
        : <Fresh deck={deck} browser={browser} workspace={workspace} />}
      {known && problem && <p className="web-line bad" role="alert"><Mark status="failed" label={false} /><span>{problem}</span><Button className="square" aria-label="Close" onClick={browser.calm}><Icon name="close" /></Button></p>}
      {told && <Told key={told.id} to={told} close={() => tell(null)} />}
      {downloads.map((d) => <Downloaded key={d.id} of={d} dismiss={() => browser.dismiss(d.id)} />)}
    </div>
  );
}

/** An agent is at the tab, and one press takes it off. */
function AtWork({ session, stop }: { session: string; stop: () => void }) {
  const others = useContext(Others);
  const title = others.sessions.find((s) => s.id === session)?.title;
  return (
    <p className="web-line web-agent" role="status">
      <Mark status="working" label={false} />
      <span className="web-whose"><span>An agent uses this tab</span>{title && <button type="button" className="web-who cut" title="Open the session" onClick={others.open(session) ?? undefined}>{title}</button>}</span>
      <Button look="filled" title="It has to ask you before it uses the browser again" onClick={stop}>Stop it</Button>
    </p>
  );
}

/** It went to a session, which can be looked at or left to it. */
function Told({ to, close }: { to: Session; close: () => void }) {
  const others = useContext(Others);
  return (
    <p className="web-line" role="status">
      <Mark status="finished" label={false} />
      <span className="web-whose"><span>Sent to</span><button type="button" className="web-who cut" title="Open the session" onClick={others.open(to.id) ?? undefined}>{to.title}</button></span>
      <Button className="square" aria-label="Close" onClick={close}><Icon name="close" /></Button>
    </p>
  );
}

function Downloaded({ of: d, dismiss }: { of: Download; dismiss: () => void }) {
  const machine = useMachine();
  const far = share(d);
  return (
    <p className={`web-line${d.state === "failed" ? " bad" : ""}`} role={d.state === "failed" ? "alert" : "status"}>
      {d.state === "failed" ? <Mark status="failed" label={false} /> : <Icon name="down" />}
      <strong className="cut" title={d.name}>{d.name}</strong>
      <span className="cut" title={d.path ?? d.why}>{d.state === "failed" ? d.why : d.state === "completed" ? `Saved on ${machine}: ${d.path}` : `${sized(d.done)}${far === null ? "" : ` of ${sized(d.total)}`}`}</span>
      {d.state !== "inProgress" ? <Button className="square" aria-label={`Close ${d.name}`} onClick={dismiss}><Icon name="close" /></Button> : far !== null && <progress max={100} value={far} />}
    </p>
  );
}

/** There is no Chromium on that machine yet. */
function Getting({ browser, program }: { browser: Browser; program: Exclude<NonNullable<BrowserState["known"]>["program"], { is: "ready" }> }) {
  const machine = useMachine();
  const far = program.is === "downloading" ? share(program) : null;
  return (
    <div className="blank">
      <h2>{program.is === "downloading" ? "Downloading Chrome" : `There is no Chrome on ${machine}`}</h2>
      {program.is === "downloading" ? (
        <><progress max={100} value={far ?? undefined} aria-label="Downloaded" /><p role="status">{program.total > 0 ? `${sized(program.done)} of ${sized(program.total)}` : "Asking for the newest one"}</p></>
      ) : (
        <>
          {program.is === "failed" ? <p className="said" role="alert">{program.why}</p>
            : <p>Pages are opened by a Chrome that runs where the project is. One can be downloaded from Google now, a little under 200 MB. Only this app uses it.</p>}
          <Button look="filled" onClick={() => void browser.get()}>{program.is === "failed" ? "Try again" : "Download Chrome"}</Button>
        </>
      )}
    </div>
  );
}

function Address({ url, go, focus }: { url: string; go: (typed: string) => void; focus?: boolean }) {
  const [typed, setTyped] = useState<string | null>(null);
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => { if (focus) input.current?.focus(); }, [focus]);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    const to = input.current!.value.trim();
    if (!to) return;
    setTyped(null);
    go(to);
  };
  return (
    <form className="web-address" onSubmit={submit}>
      <input ref={input} type="text" aria-label="Address" placeholder="An address, or words to look for" spellCheck={false} autoComplete="off" autoCapitalize="off"
        title={`${url || "An address"} (Ctrl+L)`} value={typed ?? shortOf(url)} onChange={(e) => setTyped(e.target.value)}
        onFocus={(e) => { setTyped(url === "about:blank" ? "" : url); const at = e.currentTarget; requestAnimationFrame(() => at.select()); }}
        onBlur={() => setTyped(null)}
        onKeyDown={(e) => { if (e.key === "Escape") { setTyped(null); e.currentTarget.closest(".web")?.querySelector<HTMLElement>(".web-keys")?.focus(); } }} />
    </form>
  );
}

const Project = ({ of }: { of: Workspace }) => <span className="web-of" title={`The browser of ${of.name}`}><span className="swatch" style={{ background: of.color }} /><span className="cut">{of.name}</span></span>;

/** A tab that is nowhere yet. */
function Fresh({ deck, browser, workspace }: { deck: Deck; browser: Browser; workspace: Workspace }) {
  const [ports, setPorts] = useState<Listening[]>([]);
  useEffect(() => {
    let live = true;
    deck.host.call<Listening[]>("list_ports").then((found) => { if (live) setPorts(found); }, () => {});
    return () => { live = false; };
  }, [deck]);
  const own = (p: Listening) => Number(!!p.dir && (p.dir === workspace.path || p.dir.startsWith(`${workspace.path}/`)));
  return (
    <>
      <div className="web-bar"><Project of={workspace} /><Address url="" go={(to) => void browser.open(to)} focus /></div>
      <div className="blank">
        <h2>Open a page</h2>
        <p>It opens where the project is, so an address like localhost:3000 is that machine's. You stay signed in between visits, and the sign-ins stay there.</p>
        {ports.length > 0 && (
          <div className="ports" role="group" aria-label="What runs there">
            {[...ports].sort((a, b) => own(b) - own(a)).map((p) => (
              <span key={p.port} className="port">
                <button type="button" className="go" title={`Open localhost:${p.port}${p.dir ? `, in ${p.dir}` : ""}`} onClick={() => void browser.open(`localhost:${p.port}`)}>
                  <span className="num">{p.port}</span><span className="cut dim">{p.program}</span>
                </button>
              </span>
            ))}
          </div>
        )}
      </div>
    </>
  );
}

function Shown({ view, browser, workspace, url, deck, go, told }: { view: View; browser: Browser; workspace: Workspace; url: string; deck: Deck; go: (to: Place) => void; told: (to: Session | null) => void }) {
  const seen = useSyncExternalStore(view.watch, view.read);
  const open = useContext(OpenLink);
  const machine = useMachine();
  const place = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  const at = seen.at?.url ?? url;
  const toPage = () => field.current?.focus({ preventScroll: true });

  useLayoutEffect(() => {
    const [box, screen] = [place.current!, canvas.current!];
    // Even, as the video is, and no smaller than a tab can be.
    const fit = () => {
      const [w, h] = [Math.max(320, Math.floor(box.clientWidth) & ~1), Math.max(200, Math.floor(box.clientHeight) & ~1)];
      screen.style.width = `${w}px`;
      screen.style.height = `${h}px`;
      return [w, h] as const;
    };
    view.begin(screen, ...fit());
    const sizes = new ResizeObserver(() => view.resize(...fit()));
    sizes.observe(box);
    // React listens to this one without being able to stop it.
    const wheel = (e: WheelEvent) => { e.preventDefault(); view.wheel(e); };
    screen.addEventListener("wheel", wheel, { passive: false });
    toPage();
    return () => {
      sizes.disconnect();
      screen.removeEventListener("wheel", wheel);
      view.end();
    };
  }, [view]);

  useEffect(() => { if (!seen.aiming) toPage(); else told(null); }, [seen.aiming]);

  const ended = seen.is === "crashed" || seen.is === "taken" || seen.is === "over";
  return (
    <>
      <div className="web-bar">
        <Button className="square" aria-label="Back" title="Back (Alt+Left)" disabled={!seen.at?.back} onClick={() => view.send({ t: "back" })}><Icon name="left" /></Button>
        <Button className="square" aria-label="Forward" title="Forward (Alt+Right)" disabled={!seen.at?.on} onClick={() => view.send({ t: "on" })}><Icon name="chevron" /></Button>
        {seen.loading
          ? <Button className="square" aria-label="Stop loading" title="Stop loading" onClick={() => view.send({ t: "stop" })}><Icon name="close" /></Button>
          : <Button className="square" aria-label="Reload" title="Reload (Ctrl+R)" onClick={(e) => view.reload(e.shiftKey)}><Icon name="again" /></Button>}
        <Project of={workspace} />
        <Address url={at} go={(to) => { view.go(to); toPage(); }} />
        <Button className="square" aria-label="Point at a part of the page" aria-pressed={seen.aiming} title="Point at a part of the page, and tell a session about it (Ctrl+Shift+C)" disabled={seen.is !== "live"} onClick={() => view.aim(!seen.aiming)}><Icon name="aim" /></Button>
        {/^https?:/.test(at) && <Button className="square" aria-label="Open in your own browser" title="Open in your own browser" onClick={() => open(at)}><Icon name="out" /></Button>}
        <Button className="square" aria-label="New tab" title="New tab (Ctrl+T)" onClick={() => browser.turn(null)}><Icon name="plus" /></Button>
      </div>
      {seen.trouble && <p className="web-line bad" role="alert"><Mark status="failed" label={false} /><span>{seen.trouble}</span><Button className="square" aria-label="Close" onClick={view.calm}><Icon name="close" /></Button></p>}
      <div className="web-view" ref={place} aria-busy={seen.loading || undefined}>
        <canvas ref={canvas} style={{ cursor: seen.cursor }} data-dim={ended || undefined}
          onPointerDown={(e) => { try { e.currentTarget.setPointerCapture(e.pointerId); } catch { /* it was let go of already */ } }}
          onMouseMove={(e) => view.move(e.nativeEvent)}
          onMouseDown={(e) => {
            e.preventDefault();
            // Where the input method's own window opens.
            const r = e.currentTarget.getBoundingClientRect();
            Object.assign(field.current!.style, { left: `${e.clientX - r.left}px`, top: `${e.clientY - r.top}px` });
            toPage();
            view.press(e.nativeEvent, true);
          }}
          onMouseUp={(e) => view.press(e.nativeEvent, false)}
          onContextMenu={(e) => e.preventDefault()} />
        <textarea ref={field} className="web-keys" aria-label={`Page: ${seen.at?.title || shortOf(at) || "empty"}`} defaultValue="" autoComplete="off" autoCapitalize="off" spellCheck={false}
          onKeyDown={(e) => { if (view.keyDown(e.nativeEvent)) e.preventDefault(); }}
          onKeyUp={(e) => view.keyUp(e.nativeEvent)}
          onCompositionEnd={(e) => { view.type(e.data); e.currentTarget.value = ""; }}
          onInput={(e) => {
            const { isComposing } = e.nativeEvent as InputEvent;
            if (isComposing) return;
            view.type(e.currentTarget.value);
            e.currentTarget.value = "";
          }}
          onPaste={(e) => { e.preventDefault(); view.type(e.clipboardData.getData("text/plain")); }} />
        {seen.aiming && !ended && !seen.dialog && <Pointing view={view} deck={deck} browser={browser} workspace={workspace} go={go} told={told} />}
        {seen.is === "opening" && <p className="web-wait" role="status">Opening the page</p>}
        {seen.list && <Choices list={seen.list} pick={(i) => { view.pick(i); toPage(); }} />}
        {seen.dialog ? <Said dialog={seen.dialog} host={shortOf(at).split("/")[0]} answer={(yes, text) => { view.answer(yes, text); toPage(); }} />
          : seen.file && <Files several={seen.file.several} machine={machine} give={(files) => { void view.give(files); toPage(); }} />}
        {ended && (
          <div className="web-over" role="alert">
            <h2>{{ crashed: "The page has crashed", taken: "The page is looked at somewhere else", over: "The page is not shown any more" }[seen.is as "crashed" | "taken" | "over"]}</h2>
            <p>{seen.is === "taken" ? "One window at a time shows a page. Take it back to go on with it here." : seen.is === "crashed" ? "Load it again to go on." : seen.why}</p>
            <Button look="filled" onClick={() => { if (seen.is === "crashed") view.reload(); else view.again(); toPage(); }}>{{ crashed: "Reload", taken: "Show it here", over: "Open it again" }[seen.is as "crashed" | "taken" | "over"]}</Button>
          </div>
        )}
      </div>
    </>
  );
}

/** A `<select>`'s list, which the browser would open in a window of its own. */
function Choices({ list, pick }: { list: List; pick: (i: number | null) => void }) {
  const box = useRef<HTMLDivElement>(null);
  const [top, setTop] = useState(list.y);
  useLayoutEffect(() => {
    const el = box.current!;
    const over = list.y + el.offsetHeight - (el.offsetParent as HTMLElement | null ?? el).clientHeight + 6;
    setTop(over > 0 ? Math.max(6, list.y - over) : list.y);
    (el.querySelector<HTMLElement>('[aria-selected="true"]') ?? el.querySelector<HTMLElement>("button:not(:disabled)"))?.focus();
  }, [list]);
  const walk = (e: KeyboardEvent) => {
    const all = [...box.current!.querySelectorAll<HTMLButtonElement>("button:not(:disabled)")];
    const here = all.indexOf(document.activeElement as HTMLButtonElement);
    const to = { ArrowDown: here + 1, ArrowUp: here - 1, Home: 0, End: all.length - 1 }[e.key];
    if (e.key === "Escape" || e.key === "Tab") pick(null);
    else if (to !== undefined) all[to]?.focus();
    else return;
    e.preventDefault();
    e.stopPropagation();
  };
  return (
    <div ref={box} className="web-list" role="listbox" aria-label="Choose" style={{ left: list.x, top, minWidth: list.w }} onKeyDown={walk}
      onBlur={(e) => { if (!e.currentTarget.contains(e.relatedTarget)) pick(null); }}>
      {list.items.map(([label, off], i) => (
        <button key={i} type="button" role="option" aria-selected={i === list.at} tabIndex={-1} disabled={off} onClick={() => pick(i)}>{label || "\u00a0"}</button>
      ))}
    </div>
  );
}

/** What a page asks or says, which stops it until it is answered. */
function Said({ dialog: d, host, answer }: { dialog: Dialog; host: string; answer: (yes: boolean, text: string) => void }) {
  const [text, setText] = useState(d.text ?? "");
  const leaving = d.kind === "beforeunload";
  const first = useRef<HTMLButtonElement>(null);
  useEffect(() => { if (d.kind !== "prompt") first.current?.focus(); }, [d]);
  return (
    <form className="web-ask" role="alertdialog" aria-label={leaving ? "Leave the page" : `${host || "The page"} says`} onSubmit={(e) => { e.preventDefault(); answer(true, text); }}
      onKeyDown={(e) => { if (e.key === "Escape") { e.preventDefault(); answer(d.kind === "alert", ""); } }}>
      <h2>{leaving ? "Leave this page?" : `${host || "The page"} says`}</h2>
      <p>{leaving ? "What was changed on it may not be saved." : d.message}</p>
      {d.kind === "prompt" && <input className="field" aria-label="Answer" autoFocus value={text} onChange={(e) => setText(e.target.value)} />}
      <div>
        {d.kind !== "alert" && <Button type="button" look="edged" onClick={() => answer(false, "")}>{leaving ? "Stay" : "Cancel"}</Button>}
        <Button ref={first} type="submit" look="filled">{leaving ? "Leave" : "OK"}</Button>
      </div>
    </form>
  );
}

/** A page asks for a file. It is on this computer, and the page may be on another. */
function Files({ several, machine, give }: { several: boolean; machine: string; give: (files: File[]) => void }) {
  const input = useRef<HTMLInputElement>(null);
  const first = useRef<HTMLButtonElement>(null);
  const [over, setOver] = useState(false);
  const what = several ? "files" : "a file";
  useEffect(() => { first.current?.focus(); }, []);
  const take = (all: FileList | null) => { const files = [...(all ?? [])]; if (files.length) give(several ? files : files.slice(0, 1)); };
  return (
    <div className="web-ask" role="dialog" aria-label={`The page asks for ${what}`} data-over={over || undefined}
      onKeyDown={(e) => { if (e.key === "Escape") give([]); }}
      onDragOver={(e) => { e.preventDefault(); setOver(true); }} onDragLeave={() => setOver(false)}
      onDrop={(e) => { e.preventDefault(); e.stopPropagation(); setOver(false); take(e.dataTransfer.files); }}>
      <h2>The page asks for {what}</h2>
      <p>Choose from this computer, or drop {several ? "them" : "it"} here.{machine !== "this machine" && ` A copy is sent to ${machine} for the page.`}</p>
      <input ref={input} type="file" multiple={several} hidden onChange={(e) => take(e.currentTarget.files)} />
      <div>
        <Button look="edged" onClick={() => give([])}>Cancel</Button>
        <Button ref={first} look="filled" onClick={() => input.current?.click()}>Choose {what}</Button>
      </div>
    </div>
  );
}

