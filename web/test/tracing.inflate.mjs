// An inflate that says which bits of its input made which bytes of its output,
// written apart from the editor's own so that a browser test can check the
// editor's answer against it (decodedpane.browser.mjs). Bits count from the low
// bit of each byte, which is the order deflate reads them in and the order the
// editor's maps count in for a deflate run.

const LEN = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LEN_X = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DIST = [1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577];
const DIST_X = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];
const ORDER = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

/** The unpacked bytes, and one entry per code that wrote any: input bits
 *  `from` to `to`, output bytes `at` to `end`. */
export function tracingInflate(input) {
  let bit = 0;
  const out = [];
  const codes = [];
  const take = (n) => {
    let v = 0;
    if (bit + n > input.length * 8) throw new Error("past the end");
    for (let i = 0; i < n; i++, bit++) v |= ((input[bit >> 3] >> (bit & 7)) & 1) << i;
    return v;
  };
  const table = (lengths) => {
    const map = new Map();
    let code = 0;
    for (let len = 1; len <= 15; len++) {
      for (const [s, l] of lengths.entries()) if (l === len) map.set(`${len}:${code++}`, s);
      code <<= 1;
    }
    return map;
  };
  const symbol = (map) => {
    let code = 0;
    for (let len = 1; len <= 15; len++) {
      code = (code << 1) | take(1);
      const s = map.get(`${len}:${code}`);
      if (s !== undefined) return s;
    }
    throw new Error("no such code");
  };
  for (let last = 0; !last; ) {
    last = take(1);
    const kind = take(2);
    if (kind === 0) {
      bit = (bit + 7) & ~7;
      const n = take(16);
      take(16);
      for (let i = 0; i < n; i++) {
        codes.push({ from: bit, to: bit + 8, at: out.length, end: out.length + 1 });
        out.push(take(8));
      }
      continue;
    }
    let lit, dist;
    if (kind === 1) {
      lit = table(Array.from({ length: 288 }, (_, i) => (i < 144 ? 8 : i < 256 ? 9 : i < 280 ? 7 : 8)));
      dist = table(Array(30).fill(5));
    } else {
      const [nl, nd, nc] = [take(5) + 257, take(5) + 1, take(4) + 4];
      const first = Array(19).fill(0);
      for (let i = 0; i < nc; i++) first[ORDER[i]] = take(3);
      const lens = [];
      for (const t = table(first); lens.length < nl + nd; ) {
        const s = symbol(t);
        if (s < 16) lens.push(s);
        else {
          const v = s === 16 ? lens.at(-1) : 0;
          for (let n = s === 16 ? 3 + take(2) : s === 17 ? 3 + take(3) : 11 + take(7); n > 0; n--) lens.push(v);
        }
      }
      lit = table(lens.slice(0, nl));
      dist = table(lens.slice(nl));
    }
    for (;;) {
      const from = bit;
      const at = out.length;
      const s = symbol(lit);
      if (s === 256) break;
      if (s < 256) out.push(s);
      else {
        const n = LEN[s - 257] + take(LEN_X[s - 257]);
        const d = symbol(dist);
        const back = DIST[d] + take(DIST_X[d]);
        for (let i = 0; i < n; i++) out.push(out[out.length - back]);
      }
      codes.push({ from, to: bit, at, end: out.length });
    }
  }
  return { bytes: Buffer.from(out), codes };
}
