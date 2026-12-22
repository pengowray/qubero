// What the browser tests of the decoded pane share: opening a file in the
// page, reading the state of both sides, clicking a byte or a character, and
// working out from a deflate run's own bytes which bits made which bytes.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { crc32, deflateRawSync } from "node:zlib";
import { tracingInflate } from "./tracing.inflate.mjs";
const { chromium } = await import(process.env.PLAYWRIGHT_MODULE || "playwright");
export const url = process.env.TEST_URL || "http://127.0.0.1:17272";
const only = process.env.ONLY?.split(",") ?? null;
export const browser = await chromium.launch({ headless: true });
export const sample = (name) => readFileSync(new URL(`../public/samples/${name}`, import.meta.url));

export const helpers = () => {
  const T = (window.T = {});
  T.wait = (ms) => new Promise((r) => requestAnimationFrame(() => setTimeout(r, ms)));
  T.drawn = (e) => e !== null && e.getClientRects().length > 0;
  T.cell = (v, off) => [...v.el.querySelectorAll(`.hv-hex [data-off="${off}"]`)].find(T.drawn) ?? null;
  /** Bytes with the field mark drawn on them, whole or in part. */
  T.marked = (v) => [...new Set([...v.el.querySelectorAll(".hv-hex [data-off]")].filter((e) => T.drawn(e) && (e.matches(".hv-hl, .hv-hl-weak, .hv-hlbits"))).map((e) => Number(e.dataset.off)))].sort((a, b) => a - b);
  T.bytes = () => { const d = __qubero.doc; return btoa(String.fromCharCode(...d.read(0, d.lengthBytes).bytes)); };
  T.state = () => {
    const q = __qubero, v = q.view, p = q.decoded, l = p.link;
    return {
      link: l === null ? null : { origin: l.origin, stored: l.stored.map((r) => [r.startBit, r.endBit]), decoded: l.decoded.map((r) => [r.start, r.end]), row: l.row },
      showing: p.showing, made: p.made, cursor: v.cursor, bit: v.cursorState.bitOffset, selection: v.selectionRange, marked: T.marked(v),
      hexTop: v.scrollY, paneTop: p.el.querySelector(".tv-scroll, .tbl-scroll, .dp-picture")?.scrollTop ?? p.el.querySelector(".hv-rows")?.scrollTop ?? 0,
      text: [...p.el.querySelectorAll(".tv-rows .is-sel")].map((e) => e.textContent).join(""),
      row: p.el.querySelector(".tbl-row.is-on")?.dataset.index ?? null,
      says: p.el.querySelector(".dp-state, .dp-empty")?.textContent ?? null, head: p.el.querySelector(".dp-bar").textContent,
      edits: q.doc.editCount, undo: q.doc.canUndo, length: q.doc.lengthBytes,
      focus: p.hasFocus ? "pane" : v.el.contains(document.activeElement) ? "hex" : "other",
      shown: q.dock.shown, bands: [...document.querySelectorAll(".dp-band path")].filter((e) => T.drawn(e.closest(".dp-gutter")) && e.hasAttribute("d")).length,
      // How far the end of the band is from the mark it is drawn to.
      bandOff: (() => {
        const path = document.querySelector(".dp-gutter-handle .dp-band path"), d = path?.getAttribute("d"), box = p.markBox();
        if (!d || box === null) return null;
        const [, top, bottom] = /[\d.]+,(-?[\d.]+)L[\d.]+,(-?[\d.]+)C/.exec(d).map(Number), y = path.closest(".dp-gutter").getBoundingClientRect().top;
        const mark = [...p.el.querySelectorAll(".tv-rows .is-sel, .tbl-row.is-on, .hv-hex .hv-hl, .hv-hex .hv-hlbits, .hv-hex .hv-cur")].filter(T.drawn).map((e) => e.getBoundingClientRect());
        const from = Math.min(...mark.map((r) => r.top)), to = Math.max(...mark.map((r) => r.bottom));
        return mark.length === 0 ? null : Math.max(Math.abs(y + top - from), Math.abs(y + bottom - to));
      })(),
      status: document.querySelector(".statusbar")?.textContent ?? "",
    };
  };
  /** Where a character of the pane's text is on screen. ASCII text only. */
  T.char = (at) => {
    let left = at;
    for (const row of __qubero.decoded.el.querySelectorAll(".tv-rows .tv-row[data-line-at]")) {
      const from = Number(row.dataset.lineAt);
      const spans = [...row.querySelectorAll(".tv-text")];
      const n = spans.reduce((s, e) => s + e.textContent.length, 0);
      left = at - from;
      if (left < 0 || left >= n) continue;
      for (const s of spans) {
        if (left < s.textContent.length) {
          const r = document.createRange();
          r.setStart(s.firstChild, left); r.setEnd(s.firstChild, left + 1);
          const b = r.getClientRects()[0];
          return { x: b.x + b.width / 4, y: b.y + b.height / 2, over: document.elementFromPoint(b.x + b.width / 4, b.y + b.height / 2)?.closest(".tv-text") != null };
        }
        left -= s.textContent.length;
      }
    }
    return null;
  };
  /** After `hold(from, to)`, reads of any of those bytes of the file are
   *  answered only once `letGo` is called. */
  const real = Blob.prototype.arrayBuffer, slice = Blob.prototype.slice, starts = new WeakMap();
  let open, from = Infinity, to = Infinity;
  const gate = new Promise((r) => (open = r));
  T.hold = (a, b = Infinity) => { from = a; to = b; };
  T.letGo = () => open();
  T.held = 0;
  Blob.prototype.slice = function (a = 0, ...rest) { const b = slice.call(this, a, ...rest); starts.set(b, a); return b; };
  Blob.prototype.arrayBuffer = async function () { const at = starts.get(this) ?? 0; if (at + this.size > from && at < to) { T.held++; await gate; } return real.call(this); };
};

export const made = new Map();
export const serve = (name, bytes) => { made.set(name, bytes); return `/made/${name}`; };
export const open = async (path, { width = 1440, height = 900, parts = true } = {}) => {
  const page = await browser.newPage({ viewport: { width, height } });
  await page.route((u) => u.pathname.startsWith("/made/"), (route) => {
    const bytes = made.get(new URL(route.request().url()).pathname.split("/").pop());
    return bytes === undefined ? route.fulfill({ status: 404 }) : route.fulfill({ status: 200, contentType: "application/octet-stream", body: bytes });
  });
  page.errors = [];
  page.on("pageerror", (e) => page.errors.push(String(e)));
  await page.addInitScript(helpers);
  await page.goto(`${url}/?url=${path}`);
  // A file no template reads has no parts to wait for.
  await page.waitForFunction((parts) => (parts ? (window.__qubero?.view?.zones.parts.length ?? 0) > 0 : (window.__qubero?.doc.lengthBytes ?? 0) > 0), parts);
  await page.waitForTimeout(500);
  return page;
};
export const done = async (page) => { assert.deepEqual(page.errors, []); await page.close(); };
export const state = (page) => page.evaluate(() => T.state());
export const settle = (page, ms = 60) => page.evaluate((ms) => T.wait(ms), ms);
/** Bring a byte on screen by scrolling, without moving the cursor. */
export const bring = (page, off) => page.evaluate(async (off) => { const v = __qubero.view; if (T.cell(v, off) === null || T.cell(v, off).getBoundingClientRect().bottom > innerHeight - 60 || T.cell(v, off).getBoundingClientRect().top < 150) v.scrollToY(v.anchorY({ byte: off, key: null, y: 0 }) - 250); await T.wait(40); }, off);
export const cellAt = (page, off) => page.evaluate((off) => { const r = T.cell(__qubero.view, off).getBoundingClientRect(); return { x: r.x + 5, y: r.y + r.height / 2 }; }, off);
export const clickByte = async (page, off) => { await bring(page, off); const c = await cellAt(page, off); await page.mouse.click(c.x, c.y); await settle(page); };
export const clickChar = async (page, at) => { const c = await page.evaluate((at) => T.char(at), at); assert.ok(c, `character ${at} is on screen`); await page.mouse.click(c.x, c.y); await settle(page); };

/** The entries of a ZIP, from its local headers. */
export const entries = (zip) => {
  const out = [];
  for (let at = 0; zip.readUInt32LE(at) === 0x04034b50; ) {
    const size = zip.readUInt32LE(at + 18), nameLength = zip.readUInt16LE(at + 26), data = at + 30 + nameLength + zip.readUInt16LE(at + 28);
    out.push({ name: zip.toString("latin1", at + 30, at + 30 + nameLength), method: zip.readUInt16LE(at + 8), data, size });
    at = data + size;
  }
  return out;
};
/** A ZIP of [name, bytes, stored?]. */
export const makeZip = (files) => {
  const body = [], dir = [];
  let at = 0;
  for (const [title, data, stored = false] of files) {
    const name = Buffer.from(title), packed = stored ? data : deflateRawSync(data), same = Buffer.alloc(26);
    same.writeUInt16LE(20, 0); same.writeUInt16LE(stored ? 0 : 8, 4); same.writeUInt32LE(crc32(data), 10); same.writeUInt32LE(packed.length, 14); same.writeUInt32LE(data.length, 18); same.writeUInt16LE(name.length, 22);
    body.push(Buffer.from("PK\x03\x04", "latin1"), same, name, packed);
    const tail = Buffer.alloc(14); tail.writeUInt32LE(at, 10);
    dir.push(Buffer.from("PK\x01\x02\x14\x00", "latin1"), same, tail, name);
    at += 30 + name.length + packed.length;
  }
  const d = Buffer.concat(dir), end = Buffer.alloc(22);
  end.write("PK\x05\x06", "latin1"); end.writeUInt16LE(files.length, 8); end.writeUInt16LE(files.length, 10); end.writeUInt32LE(d.length, 12); end.writeUInt32LE(at, 16);
  return Buffer.concat([...body, d, end]);
};
export const merge = (ranges) => {
  const out = [];
  for (const [a, b] of [...ranges].sort((p, q) => p[0] - q[0])) {
    const last = out.at(-1);
    if (last !== undefined && a <= last[1]) last[1] = Math.max(last[1], b); else out.push([a, b]);
  }
  return out;
};
/** What a deflate run at byte `data` of a file links, both ways. */
export const links = (run, data) => {
  const { bytes, codes } = tracingInflate(run);
  const base = data * 8;
  /** What one drawn bit went into. */
  const bit = (b) => { const i = b - (b % 8) + 7 - (b % 8) - base; const c = codes.find((c) => i >= c.from && i < c.to); return c === undefined ? [] : [[c.at, c.end]]; };
  return {
    bit,
    bytes,
    stored: (from, to) => merge(codes.filter((c) => c.at < to && c.end > from).map((c) => [base + c.from, base + c.to])),
    /** The same bits numbered from the high end of each byte, which is how
     *  the hex view numbers them, one bit at a time. */
    drawn: (from, to) => merge(codes.filter((c) => c.at < to && c.end > from).flatMap((c) => Array.from({ length: c.to - c.from }, (_, i) => base + c.from + i)).map((b) => [b - (b % 8) + 7 - (b % 8), b - (b % 8) + 8 - (b % 8)])),
    /** What a stretch of drawn bits went into: one bit, or whole bytes, for
     *  which the order in a byte does not matter. */
    decoded: (from, to) => to - from === 1 ? bit(from) : merge(codes.filter((c) => base + c.from < to && base + c.to > from).map((c) => [c.at, c.end])),
  };
};
export const bytesOf = (bits) => bits.flatMap(([a, b]) => Array.from({ length: Math.ceil(b / 8) - Math.floor(a / 8) }, (_, i) => Math.floor(a / 8) + i));

export const section = async (name, run) => {
  if (only !== null && !only.includes(name)) return;
  const t = Date.now();
  await run();
  console.log(`ok ${name} (${Date.now() - t} ms)`);
};
