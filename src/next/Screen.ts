/** What a shell is drawn with. Loaded when the first one is opened. */
import { FitAddon } from "@xterm/addon-fit";
import { Unicode11Addon } from "@xterm/addon-unicode11";
import { Terminal, type ITheme } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import type { Screen, Shell } from "./shell";

const FONT = '"Geist Mono", ui-monospace, monospace';
/** How long a size has to hold before the shell is told: each one makes whatever runs
 *  in it draw itself again. */
const QUIET = 100;
/** What was printed before comes in one go, and after this much silence it is over. */
const REPLAYED = 300;
/** Answers to what a program asked its terminal, such as where the cursor is. */
// eslint-disable-next-line no-control-regex
const ANSWER = /^\x1b(\[[?>]?[\d;]*[cRn]|[\]P][^]*)$/;

const MAC = /Mac/.test(navigator.platform);

/** The window's own ground, and colours that `minimumContrastRatio` makes legible on
 *  it, in the light as well. */
function theme(): ITheme {
  const style = getComputedStyle(document.documentElement);
  const token = (name: string) => style.getPropertyValue(`--${name}`).trim();
  const [background, foreground] = [token("raised"), token("fg")];
  return {
    background, foreground, cursor: foreground, cursorAccent: background,
    selectionBackground: `${token("accent-fill")}59`,
    black: "#3b3f46", red: "#e06c75", green: "#7fb661", yellow: "#d9a94f",
    blue: "#5b9ee6", magenta: "#c678dd", cyan: "#4fb0bd", white: "#c9ccd2",
    brightBlack: token("dim"), brightRed: "#f0848c", brightGreen: "#98c379", brightYellow: "#e5c07b",
    brightBlue: "#7db7f5", brightMagenta: "#d79aea", brightCyan: "#74c8d3", brightWhite: foreground,
  };
}

export class Drawn implements Screen {
  /** Moves from page to page with what is on it. */
  readonly element = document.createElement("div");
  private readonly term: Terminal;
  private readonly fitting = new FitAddon();
  private readonly sized = new ResizeObserver(() => this.fit());
  private readonly themed = new MutationObserver(() => { this.term.options.theme = theme(); });
  private replayed: ReturnType<typeof setTimeout> | undefined;
  private telling: ReturnType<typeof setTimeout> | undefined;

  constructor(private readonly shell: Shell, into: HTMLElement) {
    this.term = new Terminal({
      fontFamily: FONT, fontSize: 13, lineHeight: 1.25, scrollback: 10_000,
      allowProposedApi: true, minimumContrastRatio: 4.5, theme: theme(), screenReaderMode: false,
    });
    this.term.loadAddon(this.fitting);
    this.term.loadAddon(new Unicode11Addon());
    this.term.unicode.activeVersion = "11";
    // It measures its letters when it is opened, so it has to be in sight.
    into.append(this.element);
    this.term.open(this.element);
    this.term.attachCustomKeyEventHandler((e) => this.key(e));
    this.term.onData((data) => {
      // A program that asked has been answered long ago, and the shell would take a
      // second answer for typing.
      const answer = ANSWER.test(data);
      if (!answer || !this.replayed) shell.type(data, answer);
    });
    this.term.onResize((size) => {
      clearTimeout(this.telling);
      this.telling = setTimeout(() => shell.resize(size), QUIET);
    });
    this.sized.observe(this.element);
    this.themed.observe(document.documentElement, { attributeFilter: ["data-theme"] });
    this.fit();
  }

  get size() {
    return { cols: this.term.cols, rows: this.term.rows };
  }

  private fit(): void {
    if (this.element.clientHeight > 0) this.fitting.fit();
  }

  private key(e: KeyboardEvent): boolean {
    // The window's, which hides this and gives the keyboard back.
    if (e.ctrlKey && e.code === "Backquote") return false;
    // `Ctrl+C` is the shell's. A Mac has a key of its own for this.
    if (MAC || !e.ctrlKey || !e.shiftKey || e.type !== "keydown") return true;
    if (e.code === "KeyC") {
      e.preventDefault();
      if (this.term.hasSelection()) void navigator.clipboard.writeText(this.term.getSelection()).catch(() => {});
      return false;
    }
    // Left to the browser, which pastes.
    return e.code !== "KeyV";
  }

  write(bytes: Uint8Array, read: () => void): void {
    if (this.shell.found) {
      clearTimeout(this.replayed);
      this.replayed = setTimeout(() => {
        this.replayed = undefined;
        this.shell.found = false;
      }, REPLAYED);
    }
    this.term.write(bytes, read);
  }

  dispose(): void {
    clearTimeout(this.telling);
    clearTimeout(this.replayed);
    this.sized.disconnect();
    this.themed.disconnect();
    this.element.remove();
    this.term.dispose();
  }

  focus(): void {
    this.term.focus();
  }
}

/** Its letters are measured once, so they have to be there first. */
export async function draw(shell: Shell, into: HTMLElement): Promise<Drawn> {
  await document.fonts?.load(`13px ${FONT}`).catch(() => {});
  return new Drawn(shell, into);
}
