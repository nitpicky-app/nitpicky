// SHA-256 of a file read a piece at a time. The browser's own (crypto.subtle) needs the whole file in memory, and a file over 2 GB doesn't fit.
const K = new Int32Array(64), START = new Uint32Array(8);
for (let n = 2, i = 0; i < 64; n++) {
  let prime = true;
  for (let d = 2; d * d <= n; d++) if (n % d === 0) { prime = false; break; }
  if (!prime) continue;
  const bits = (root: number) => ((root - Math.floor(root)) * 2 ** 32) >>> 0;
  if (i < 8) START[i] = bits(Math.sqrt(n));
  K[i++] = bits(Math.cbrt(n));
}

const w = new Int32Array(64);
// `| 0` after every addition keeps the numbers 32-bit integers, which the browser runs several times quicker.
function blocks(h: Uint32Array, data: Uint8Array, from: number, to: number) {
  let A = h[0]! | 0, B = h[1]! | 0, C = h[2]! | 0, D = h[3]! | 0, E = h[4]! | 0, F = h[5]! | 0, G = h[6]! | 0, H = h[7]! | 0;
  for (let at = from; at < to; at += 64) {
    for (let i = 0, p = at; i < 16; i++, p += 4) w[i] = (data[p]! << 24) | (data[p + 1]! << 16) | (data[p + 2]! << 8) | data[p + 3]!;
    for (let i = 16; i < 64; i++) {
      const x = w[i - 15]! | 0, y = w[i - 2]! | 0;
      const s0 = ((x >>> 7) | (x << 25)) ^ ((x >>> 18) | (x << 14)) ^ (x >>> 3), s1 = ((y >>> 17) | (y << 15)) ^ ((y >>> 19) | (y << 13)) ^ (y >>> 10);
      w[i] = (((w[i - 16]! + s0) | 0) + ((w[i - 7]! + s1) | 0)) | 0;
    }
    let a = A, b = B, c = C, d = D, e = E, f = F, g = G, k = H;
    for (let i = 0; i < 64; i++) {
      const s1 = ((e >>> 6) | (e << 26)) ^ ((e >>> 11) | (e << 21)) ^ ((e >>> 25) | (e << 7)), s0 = ((a >>> 2) | (a << 30)) ^ ((a >>> 13) | (a << 19)) ^ ((a >>> 22) | (a << 10));
      const s = (((((k + s1) | 0) + (g ^ (e & (f ^ g)))) | 0) + ((K[i]! + w[i]!) | 0)) | 0, t = (s0 + ((a & b) | (c & (a | b)))) | 0;
      k = g; g = f; f = e; e = (d + s) | 0; d = c; c = b; b = a; a = (s + t) | 0;
    }
    A = (A + a) | 0; B = (B + b) | 0; C = (C + c) | 0; D = (D + d) | 0; E = (E + e) | 0; F = (F + f) | 0; G = (G + g) | 0; H = (H + k) | 0;
  }
  h.set([A, B, C, D, E, F, G, H]);
}

/** The file's SHA-256 in hex. */
export async function sha256(file: Blob): Promise<string> {
  const h = START.slice(), rest = new Uint8Array(128);
  let kept = 0;  // bytes in `rest`: what didn't fill a block
  const reader = file.stream().getReader();
  for (;;) {
    const { value, done } = await reader.read();
    if (done) break;
    let from = 0;
    if (kept) {
      from = Math.min(64 - kept, value.length);
      rest.set(value.subarray(0, from), kept);
      kept += from;
      if (kept < 64) continue;
      blocks(h, rest, 0, 64);
      kept = 0;
    }
    const whole = from + Math.floor((value.length - from) / 64) * 64;
    blocks(h, value, from, whole);
    rest.set(value.subarray(whole));
    kept = value.length - whole;
  }
  const end = kept < 56 ? 64 : 128;
  rest.fill(0, kept);
  rest[kept] = 0x80;
  new DataView(rest.buffer).setBigUint64(end - 8, BigInt(file.size) * 8n);
  blocks(h, rest, 0, end);
  return [...h].map((n) => n.toString(16).padStart(8, "0")).join("");
}
