/** The shell beside a session: the button that shows and hides it, and where it is. */
import { useContext, useEffect, useRef, useState, useSyncExternalStore, type ClipboardEvent, type DragEvent, type KeyboardEvent, type PointerEvent } from "react";
import { filesIn, LIMIT, upload } from "./attach";
import type { Deck } from "./deck";
import { Elsewhere, outOfReach, pathsIn } from "./elsewhere";
import { messageOf } from "./host";
import { Button, Icon } from "./parts";
import type { Drawn } from "./Screen";
import { shellOf, type Beside } from "./shell";

const HEIGHT = "cowork.shell";
const LEAST = 120;
const STEP = 24;

const useShell = (deck: Deck, id: string) => useSyncExternalStore(deck.shells.watch, () => deck.shells.stateOf(id));

/** Give the keyboard back to what is written, where something is. */
const leave = (from: Element | null | undefined) =>
  from?.closest(".session")?.querySelector<HTMLElement>("textarea[aria-label=Message]")?.focus();

export function ShellToggle({ deck, beside }: { deck: Deck; beside: Beside }) {
  const state = useShell(deck, beside.id);
  const { known } = useSyncExternalStore(deck.watch, deck.read);
  // One that was opened before this window was may still run.
  const runs = state ? state.at === "open" : !!known?.sessions.some((s) => s.session === shellOf(beside.id) && !s.exit);
  const button = useRef<HTMLButtonElement>(null);
  const last = useRef(beside);
  last.current = beside;
  useEffect(() => {
    const key = (e: globalThis.KeyboardEvent) => {
      if (!e.ctrlKey || e.metaKey || e.altKey || e.shiftKey || e.code !== "Backquote") return;
      e.preventDefault();
      if (deck.shells.stateOf(last.current.id)?.shown) leave(button.current);
      deck.shells.toggle(last.current);
    };
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, [deck]);
  const hidden = runs && !state?.shown;
  return (
    <Button ref={button} className={`square ${hidden ? "running" : ""}`} aria-label="Shell" aria-pressed={!!state?.shown}
      title={hidden ? "Shell, still open (Ctrl+`)" : "Shell (Ctrl+`)"} onClick={() => deck.shells.toggle(beside)}><Icon name="shell" /></Button>
  );
}

export function ShellPanel({ deck, beside }: { deck: Deck; beside: Beside }) {
  const state = useShell(deck, beside.id);
  return state?.shown ? <Panel key={beside.id} deck={deck} id={beside.id} /> : null;
}

/** Paths as one shell word each, with a space after them. */
const quoted = (paths: string[]) =>
  paths.map((p) => (/^[\w@%+=:,./-]+$/.test(p) ? p : `'${p.replace(/'/g, "'\\''")}'`)).join(" ") + " ";

function Panel({ deck, id }: { deck: Deck; id: string }) {
  const shell = deck.shells.of(id)!;
  const { at, problem } = shell.read();
  const around = useRef<HTMLElement>(null);
  const place = useRef<HTMLDivElement>(null);
  const [height, setHeight] = useState(() => Number(localStorage.getItem(HEIGHT)) || 280);
  const [jobs, ask] = useState(0);
  const [refused, setRefused] = useState<string | null>(null);

  useEffect(() => {
    let left = false;
    const settle = (screen: Drawn) => {
      if (shell.wanted) screen.focus();
      shell.wanted = false;
    };
    const drawn = shell.screen as Drawn | null;
    if (drawn) {
      place.current!.append(drawn.element);
      settle(drawn);
    } else {
      import("./Screen").then(({ draw }) => {
        const into = place.current;
        // Looked away from before it was there, it is begun when it is looked at again.
        return left || !into ? undefined : draw(shell, into).then((screen) => {
          if (left || shell.screen) return;
          settle(screen);
          return shell.begin(screen);
        });
      }).catch((why) => { if (!left) setRefused(messageOf(why)); });
    }
    return () => { left = true; };
  }, [shell]);

  const hide = () => {
    leave(around.current);
    shell.show(false);
  };
  const end = () => void shell.end().catch((why) => setRefused(messageOf(why)));
  const close = async () => {
    const running = at === "open" ? await shell.jobs().catch(() => 0) : 0;
    if (running > 0) ask(running);
    else end();
  };

  const most = () => (around.current?.parentElement?.clientHeight ?? 800) * 0.7;
  const size = (to: number) => {
    const fits = Math.round(Math.max(LEAST, Math.min(most(), to)));
    setHeight(fits);
    localStorage.setItem(HEIGHT, String(fits));
  };
  const drag = (e: PointerEvent<HTMLDivElement>) => {
    const grip = e.currentTarget;
    const from = around.current!.clientHeight + e.clientY;
    grip.setPointerCapture(e.pointerId);
    const move = (to: globalThis.PointerEvent) => size(from - to.clientY);
    grip.addEventListener("pointermove", move);
    grip.addEventListener("lostpointercapture", () => grip.removeEventListener("pointermove", move), { once: true });
  };
  const step = (e: KeyboardEvent) => {
    const by = { ArrowUp: STEP, ArrowDown: -STEP }[e.key];
    if (!by) return;
    e.preventDefault();
    size(height + by);
  };

  // A command reads a file by its path, and a path of this computer is one only here.
  // So a file from elsewhere is carried over first, and what is typed is where it is.
  const elsewhere = useContext(Elsewhere);
  const [over, setOver] = useState(false);
  const [coming, setComing] = useState<string | null>(null);
  const put = async (data: DataTransfer) => {
    const paths = elsewhere ? [] : pathsIn(data);
    const { files, folders } = filesIn(data);
    setRefused(null);
    if (paths.length > 0) return shell.type(quoted(paths));
    const large = files.filter((f) => f.size > LIMIT);
    const why = [
      ...folders.map((name) => `${name} is a folder. Only files can be carried over.`),
      ...large.map((f) => `${f.name} is larger than ${LIMIT / 2 ** 20} MB.`),
    ];
    const there: string[] = [];
    for (const file of files.filter((f) => f.size <= LIMIT)) {
      try {
        const kept = await upload(shell.host, file, (part) => {
          setComing(`Copying ${file.name}, ${Math.round(part * 100)}%`);
          return true;
        });
        there.push(kept.path);
      } catch (e) {
        why.push(`${file.name} could not be copied: ${messageOf(e)}`);
      }
    }
    setComing(null);
    if (there.length > 0) {
      shell.type(quoted(there));
      shell.screen?.focus();
    }
    if (why.length > 0) setRefused(why.join(" "));
  };
  const holds = (e: DragEvent) => at === "open" && e.dataTransfer.types.includes("Files");
  const dragged = (e: DragEvent) => {
    if (!holds(e)) return;
    // Not for the message beside it, which takes what is dropped anywhere else.
    e.preventDefault();
    e.stopPropagation();
    e.dataTransfer.dropEffect = "copy";
    setOver(true);
  };
  const dropped = (e: DragEvent) => {
    if (!holds(e)) return;
    e.preventDefault();
    e.stopPropagation();
    setOver(false);
    void put(e.dataTransfer);
  };
  const pasted = (e: ClipboardEvent) => {
    if (at !== "open") return;
    const { files, folders } = filesIn(e.clipboardData);
    const words = e.clipboardData.getData("text/plain");
    const paths = elsewhere && files.length === 0 ? pathsIn(e.clipboardData) : [];
    // Text that came with a picture of itself is text, and a file on this machine
    // already has its path as its text.
    const itself = words && (!elsewhere || !files.every((f) => words.includes(f.name)));
    if (paths.length === 0 && (files.length + folders.length === 0 || itself)) return;
    e.preventDefault();
    e.stopPropagation();
    if (paths.length > 0) setRefused(outOfReach(paths, elsewhere!, "Drop the file here to copy it there."));
    else void put(e.clipboardData);
  };

  const why = refused ?? problem;
  return (
    <section className="shellbox" ref={around} aria-label="Shell" style={{ height }}
      onDragOver={dragged} onDragLeave={() => setOver(false)} onDrop={dropped} onPasteCapture={pasted}>
      <div className="grip" role="separator" aria-orientation="horizontal" aria-label="Height of the shell" aria-valuenow={height} aria-valuemin={LEAST}
        tabIndex={0} onPointerDown={drag} onKeyDown={step} />
      <header>
        <h3>Shell</h3>
        <span className="mono dim cut" title={shell.beside.cwd}>{shell.beside.cwd}</span>
        {jobs > 0 ? <>
          <span role="alert">{jobs === 1 ? "A command is" : `${jobs} commands are`} still running.</span>
          <Button look="edged" className="bad" onClick={end}>End it</Button>
          <Button look="edged" onClick={() => ask(0)}>Keep it</Button>
        </> : <>
          <Button className="square" aria-label="Hide the shell" title="Hide. What runs in it goes on (Ctrl+`)" onClick={hide}><Icon name="down" /></Button>
          <Button className="square" aria-label="End the shell" title="End the shell" onClick={() => void close()}><Icon name="close" /></Button>
        </>}
      </header>
      {why && <p className="bad" role="alert">{why}</p>}
      {coming && <p className="dim" role="status">{coming}</p>}
      {at === "ended" && <p className="dim" role="status">It ended by itself.</p>}
      <div className="screen" ref={place} hidden={at === "failed"} />
      {over && <p className="drop" role="status">Drop to type its path{elsewhere && `, once it is copied to ${elsewhere}`}</p>}
    </section>
  );
}
