/** Dictating on a phone (ADR-0037): its own microphone, sent piece by piece as it is said
 *  over the encrypted connection to the machine that is looked at, which writes it down. */
import type { Ear, Hearing } from "../src/next/dictation";
import { codeOf, type Host } from "../src/next/host";
import worklet from "./ear-worklet.js?url&no-inline";

/** Samples in a second, as the model has them. */
export const RATE = 16_000;
/** How long a recording holds out without its connection, and how long one answer may take
 *  before it is asked for again. */
const PATIENCE = 90_000;
const ANSWER = 15_000;

/** Down from what the microphone gives to what the model hears, without what is too high for
 *  it: left in, that would come back as noise. */
export class Slower {
  private kept = new Float32Array(0);
  /** Where the next sample is, in those kept. */
  private at = 0;
  private readonly step: number;
  private readonly half: number;
  constructor(from: number) {
    this.step = from / RATE;
    this.half = Math.ceil(12 * Math.max(1, this.step));
    this.kept = new Float32Array(this.half);
    this.at = this.half;
  }

  take(samples: Float32Array): Int16Array {
    const all = new Float32Array(this.kept.length + samples.length);
    all.set(this.kept);
    all.set(samples, this.kept.length);
    const out: number[] = [];
    const cut = 0.92 / Math.max(1, this.step);
    for (; this.at + this.half < all.length; this.at += this.step) {
      const middle = Math.floor(this.at);
      let sum = 0, weight = 0;
      for (let k = middle - this.half + 1; k <= middle + this.half; k++) {
        const x = k - this.at;
        const w = (x === 0 ? cut : Math.sin(Math.PI * cut * x) / (Math.PI * x)) * (0.5 + 0.5 * Math.cos((Math.PI * x) / (this.half + 1)));
        sum += w * all[k];
        weight += w;
      }
      out.push(Math.max(-32768, Math.min(32767, Math.round((sum / weight) * 32767))));
    }
    const from = Math.max(0, Math.floor(this.at) - this.half);
    this.kept = all.slice(from);
    this.at -= from;
    return Int16Array.from(out);
  }
}

/** What records. `take` is given all of it in order, and `broke` is told when it is over by
 *  itself, as when the phone rings. */
export interface Microphone {
  open(take: (samples: Float32Array, rate: number) => void, broke: () => void): Promise<void>;
  close(): void;
}

/** The phone's own. Made while the person's finger is on the button, or a browser does not
 *  let it run. */
export function microphone(): Microphone {
  const context = new AudioContext();
  void context.resume().catch(() => {});
  let stream: MediaStream | null = null;
  let closed = false;
  const close = () => {
    closed = true;
    for (const track of stream?.getTracks() ?? []) track.stop();
    if (context.state !== "closed") void context.close().catch(() => {});
  };
  return {
    close,
    async open(take, broke) {
      if (!navigator.mediaDevices) throw new Error("This browser gives a page no microphone.");
      try {
        stream = await navigator.mediaDevices.getUserMedia({ audio: { channelCount: 1, echoCancellation: false, noiseSuppression: true, autoGainControl: true } });
      } catch (why) {
        const name = (why as { name?: string }).name;
        throw new Error(name === "NotAllowedError" ? "The microphone is not allowed for this page. Allow it in the browser's settings for the site."
          : name === "NotFoundError" ? "There is no microphone here." : `The microphone could not be opened: ${(why as Error).message}`);
      }
      // Given up on while the person was asked.
      if (closed) return close();
      await context.audioWorklet.addModule(worklet);
      await context.resume();
      const node = new AudioWorkletNode(context, "ear", { channelCount: 1, channelCountMode: "explicit" });
      node.port.onmessage = ({ data }) => take(data as Float32Array, context.sampleRate);
      context.createMediaStreamSource(stream).connect(node);
      // It gives silence there, and is not run without it.
      node.connect(context.destination);
      const [track] = stream.getAudioTracks();
      track.onended = broke;
      track.onmute = broke;
    },
  };
}

const wait = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));

export class PhoneEar implements Ear {
  private id: string | null = null;
  private seconds = 0;
  private level = 0;
  private ended = false;
  private closed = false;
  private rest: number[] = [];
  /** Pieces that are not there yet, the first of them with the number `sent`. */
  private pieces: Int16Array[] = [];
  private sent = 0;
  private sending: Promise<void> | null = null;
  private lost: unknown = null;
  private slower: Slower | null = null;

  constructor(private readonly there: Host, private readonly mic: Microphone = microphone()) {}

  readonly read = async (): Promise<Hearing> => {
    if (this.lost) { this.drop(); throw this.lost; }
    if (this.id === null) {
      const now = await this.there.call<Hearing>("read_hearing").catch((why) => { this.mic.close(); throw why; });
      // It is asked for with the finger on the button again.
      if (now.unable || now.model?.state !== "present") this.mic.close();
      return now;
    }
    return { unable: null, model: null, fetching: null, problem: null, recording: { seconds: Math.floor(this.seconds), level: this.level, ended: this.ended } };
  };

  readonly fetch = async (): Promise<void> => { await this.there.call("fetch_hearing"); };

  readonly start = async (): Promise<void> => {
    try {
      // The model is loaded while the person speaks.
      const [id] = await Promise.all([this.there.call<string>("begin_sound"), this.mic.open(this.take, () => { this.ended = true; })]);
      if (this.closed) return void this.there.call("drop_sound", { id }).catch(() => {});
      this.id = id;
      this.send();
    } catch (why) {
      this.mic.close();
      throw why;
    }
  };

  private readonly take = (samples: Float32Array, rate: number): void => {
    if (this.ended || this.closed) return;
    this.slower ??= new Slower(rate);
    const slow = this.slower.take(samples);
    this.seconds += samples.length / rate;
    let sum = 0;
    for (const s of samples) sum += s * s;
    // As the core has it: from a quiet room at 0 to a loud voice at 1.
    this.level = Math.max(0, Math.min(1, (20 * Math.log10(Math.max(1e-6, Math.sqrt(sum / samples.length))) + 55) / 45));
    for (const s of slow) this.rest.push(s);
    if (this.rest.length >= RATE) this.cut();
  };
  private cut(): void {
    if (this.rest.length === 0) return;
    this.pieces.push(Int16Array.from(this.rest));
    this.rest = [];
    this.send();
  }

  /** One after the other, each until it has arrived. */
  private send(): void {
    if (this.sending || this.id === null) return;
    this.sending = (async () => {
      while (this.pieces.length > 0 && !this.closed) {
        await this.surely("add_sound", { id: this.id, n: this.sent, data: base64(this.pieces[0]) });
        this.pieces.shift();
        this.sent++;
      }
    })().catch((why) => { this.lost = why; }).finally(() => {
      this.sending = null;
      // One was cut in the moment between the last of them and this.
      if (this.pieces.length > 0 && !this.lost && !this.closed) this.send();
    });
  }

  /** A call that is made again when its connection was lost. The machine does it once. */
  private async surely<T>(method: string, params: Record<string, unknown>, patience = PATIENCE): Promise<T> {
    const began = Date.now();
    for (;;) {
      try {
        return await Promise.race([this.there.call<T>(method, params), wait(ANSWER).then(() => { throw { code: "closed", message: "The connection was lost, and what was said with it." }; })]);
      } catch (why) {
        if (codeOf(why) !== "closed" || this.closed || Date.now() - began > patience) throw why;
        await wait(700);
      }
    }
  }

  readonly end = async (words: string[]): Promise<string> => {
    // The last word goes on after the finger is off the button.
    if (!this.ended) await wait(250);
    this.ended = true;
    this.mic.close();
    this.cut();
    while (this.sending) await this.sending;
    if (this.lost) throw this.lost;
    // Ten minutes of it take one and a half to be written down.
    return this.surely<string>("end_sound", { id: this.id, pieces: this.sent, words }, 300_000);
  };

  readonly drop = (): void => {
    this.closed = true;
    this.mic.close();
    if (this.id !== null) this.there.call("drop_sound", { id: this.id }).catch(() => {});
  };
}

/** In the order of bytes the model has, which is that of every phone. */
function base64(samples: Int16Array): string {
  const bytes = new Uint8Array(samples.buffer, samples.byteOffset, samples.byteLength);
  let text = "";
  for (let at = 0; at < bytes.length; at += 8192) text += String.fromCharCode(...bytes.subarray(at, at + 8192));
  return btoa(text);
}
