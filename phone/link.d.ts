/** `crates/cowork-phone`, which `scripts/phone-link.sh` builds. Said here as well, so that
 *  the page is checked where it was not built. */
declare module "*/pkg/cowork_phone.js" {
  export default function init(): Promise<unknown>;
  export function new_key(): Uint8Array;
  export class Phone {
    static open(key: Uint8Array, relay: string, token: string): Promise<Phone>;
    pair(host: string, code: string, name: string): Promise<string>;
    attach(host: string, version: string, heard: (said: string) => void): Promise<Line>;
    close(): Promise<void>;
  }
  export class Line {
    core(): string;
    call(method: string, params: string): Promise<string>;
    close(): void;
  }
}
