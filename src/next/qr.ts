/** A picture for a phone's camera: a QR code of level M, for up to 660 bytes. */

/** By version from 1: error correction bytes in a block, and how many blocks. */
const EC = [10, 16, 26, 18, 24, 16, 18, 22, 22, 26, 30, 22, 22, 24, 24, 28, 28, 26, 26, 26];
const BLOCKS = [1, 1, 1, 2, 2, 4, 4, 4, 5, 5, 5, 8, 9, 9, 10, 10, 11, 13, 14, 16];

const EXP: number[] = [];
const LOG: number[] = [];
for (let i = 0, x = 1; i < 255; i++) {
  EXP[i] = EXP[i + 255] = x;
  LOG[x] = i;
  x = (x << 1) ^ (x > 127 ? 0x11d : 0);
}
const times = (a: number, b: number) => (a && b ? EXP[LOG[a] + LOG[b]] : 0);

function correction(data: number[], length: number): number[] {
  let by = [1];
  for (let i = 0; i < length; i++) by = [...by, 0].map((c, at) => c ^ (at ? times(by[at - 1], EXP[i]) : 0));
  const left = new Array<number>(length).fill(0);
  for (const byte of data) {
    const lead = byte ^ left.shift()!;
    left.push(0);
    for (let i = 0; i < length; i++) left[i] ^= times(by[i + 1], lead);
  }
  return left;
}

/** Where the small squares are, both ways. */
function places(version: number, size: number): number[] {
  if (version === 1) return [];
  const many = Math.floor(version / 7) + 2;
  const step = Math.ceil((size - 13) / (many - 1) / 2) * 2;
  return [6, ...Array.from({ length: many - 1 }, (_, i) => size - 7 - step * (many - 2 - i))];
}

/** How many bytes one holds in all. */
function room(version: number): number {
  let bits = (16 * version + 128) * version + 64;
  if (version > 1) {
    const many = Math.floor(version / 7) + 2;
    bits -= (25 * many - 10) * many - 55;
    if (version > 6) bits -= 36;
  }
  return bits >> 3;
}

const MASKS: ((x: number, y: number) => boolean)[] = [
  (x, y) => (x + y) % 2 === 0, (_, y) => y % 2 === 0, (x) => x % 3 === 0, (x, y) => (x + y) % 3 === 0,
  (x, y) => (Math.floor(x / 3) + Math.floor(y / 2)) % 2 === 0, (x, y) => ((x * y) % 2) + ((x * y) % 3) === 0,
  (x, y) => (((x * y) % 2) + ((x * y) % 3)) % 2 === 0, (x, y) => (((x + y) % 2) + ((x * y) % 3)) % 2 === 0,
];

/** How hard a camera finds it, as the standard counts. */
function cost(rows: boolean[][]): number {
  const size = rows.length;
  let sum = 0, dark = 0;
  const line = (at: (i: number) => boolean) => {
    const text = Array.from({ length: size }, (_, i) => (at(i) ? "1" : "0")).join("");
    for (const run of text.match(/0{5,}|1{5,}/g) ?? []) sum += run.length - 2;
    // What looks like the corner of another code.
    for (const like of ["10111010000", "00001011101"]) for (let i = text.indexOf(like); i >= 0; i = text.indexOf(like, i + 1)) sum += 40;
  };
  for (let y = 0; y < size; y++) {
    line((x) => rows[y][x]);
    line((x) => rows[x][y]);
    for (let x = 0; x < size; x++) {
      if (rows[y][x]) dark++;
      if (x && y && rows[y][x] === rows[y - 1][x] && rows[y][x] === rows[y][x - 1] && rows[y][x] === rows[y - 1][x - 1]) sum += 3;
    }
  }
  return sum + Math.floor(Math.abs((dark * 20) / (size * size) - 10)) * 10;
}

/** The rows of the code, `true` for dark. `mask` is chosen unless it is given. */
export function qr(text: string, mask?: number): boolean[][] {
  const bytes = [...new TextEncoder().encode(text)];
  const holds = (v: number) => room(v) - EC[v - 1] * BLOCKS[v - 1];
  let version = 1;
  while (version <= 20 && holds(version) < bytes.length + (version > 9 ? 3 : 2)) version++;
  if (version > 20) throw new Error("It is too long for a picture.");

  const bits = ["0100", bytes.length.toString(2).padStart(version > 9 ? 16 : 8, "0"), ...bytes.map((b) => b.toString(2).padStart(8, "0")), "0000"].join("");
  const data = (bits.match(/.{1,8}/g) ?? []).map((b) => parseInt(b.padEnd(8, "0"), 2)).slice(0, holds(version));
  for (let pad = 0xec; data.length < holds(version); pad ^= 0xec ^ 0x11) data.push(pad);

  // The last blocks are a byte longer where it does not come out even.
  const count = BLOCKS[version - 1];
  const short = Math.floor(data.length / count);
  const long = data.length % count;
  const blocks = Array.from({ length: count }, (_, i) => {
    const from = i * short + Math.max(0, i - (count - long));
    return data.slice(from, from + short + (i >= count - long ? 1 : 0));
  });
  const ends = blocks.map((b) => correction(b, EC[version - 1]));
  const across = (of: number[][]) => Array.from({ length: Math.max(...of.map((b) => b.length)) }, (_, i) => of.flatMap((b) => (i < b.length ? [b[i]] : []))).flat();
  const all = [...across(blocks), ...across(ends)];

  const size = version * 4 + 17;
  const rows = Array.from({ length: size }, () => new Array<boolean>(size).fill(false));
  const taken = rows.map((r) => r.map(() => false));
  const put = (x: number, y: number, dark: boolean) => {
    if (x < 0 || y < 0 || x >= size || y >= size) return;
    rows[y][x] = dark;
    taken[y][x] = true;
  };
  for (let i = 0; i < size; i++) { put(6, i, i % 2 === 0); put(i, 6, i % 2 === 0); }
  for (const [cx, cy] of [[3, 3], [size - 4, 3], [3, size - 4]]) {
    for (let y = -4; y <= 4; y++) for (let x = -4; x <= 4; x++) { const far = Math.max(Math.abs(x), Math.abs(y)); put(cx + x, cy + y, far !== 2 && far !== 4); }
  }
  const small = places(version, size);
  for (const cy of small) for (const cx of small) {
    if ((cx === 6 && cy === 6) || (cx === 6 && cy === size - 7) || (cx === size - 7 && cy === 6)) continue;
    for (let y = -2; y <= 2; y++) for (let x = -2; x <= 2; x++) put(cx + x, cy + y, Math.max(Math.abs(x), Math.abs(y)) !== 1);
  }
  const code = (value: number, by: number, length: number) => {
    let left = value << length;
    for (let i = left.toString(2).length - 1; i >= length; i--) if ((left >> i) & 1) left ^= by << (i - length);
    return (value << length) | left;
  };
  if (version > 6) {
    const info = code(version, 0x1f25, 12);
    for (let i = 0; i < 18; i++) {
      const [a, b] = [size - 11 + (i % 3), Math.floor(i / 3)];
      put(a, b, !!((info >> i) & 1));
      put(b, a, !!((info >> i) & 1));
    }
  }
  const format = (which: number) => {
    // Level M is 00.
    const info = code(which, 0x537, 10) ^ 0x5412;
    const bit = (i: number) => !!((info >> i) & 1);
    for (let i = 0; i < 6; i++) put(8, i, bit(i));
    put(8, 7, bit(6));
    put(8, 8, bit(7));
    put(7, 8, bit(8));
    for (let i = 9; i < 15; i++) put(14 - i, 8, bit(i));
    for (let i = 0; i < 8; i++) put(size - 1 - i, 8, bit(i));
    for (let i = 8; i < 15; i++) put(8, size - 15 + i, bit(i));
    put(8, size - 8, true);
  };
  format(0);

  let at = 0;
  for (let right = size - 1; right > 0; right -= 2) {
    if (right === 6) right = 5;
    const up = ((right + 1) & 2) === 0;
    for (let i = 0; i < size; i++) for (const x of [right, right - 1]) {
      const y = up ? size - 1 - i : i;
      if (taken[y][x]) continue;
      rows[y][x] = !!((all[at >> 3] >> (7 - (at & 7))) & 1);
      at++;
    }
  }
  const turn = (which: number) => {
    for (let y = 0; y < size; y++) for (let x = 0; x < size; x++) if (!taken[y][x] && MASKS[which](x, y)) rows[y][x] = !rows[y][x];
  };
  let best = mask ?? 0;
  if (mask === undefined) {
    let least = Infinity;
    for (let which = 0; which < 8; which++) {
      turn(which);
      format(which);
      const its = cost(rows);
      if (its < least) [least, best] = [its, which];
      turn(which);
    }
  }
  turn(best);
  format(best);
  return rows;
}
