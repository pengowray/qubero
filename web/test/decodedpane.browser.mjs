// The decoded pane beside the hex view, in the real page: that what is picked
// on one side marks the range it goes with on the other, that keys go to the
// side that has the keyboard and never to the file from the pane, and that
// the pane follows edits, loading, resizing and other tabs.
//
// Run like the other browser tests, with TEST_URL and PLAYWRIGHT_MODULE. The
// ranges are worked out here from the samples' own bytes: the ZIP by the
// inflate in tracing.inflate.mjs, the database by its cell pointers, and the
// PNG by the size of its rows. SEED repeats one random run.
import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import { readFileSync } from "node:fs";
import { crc32, deflateRawSync, gzipSync, inflateRawSync, inflateSync } from "node:zlib";
import { tracingInflate } from "./tracing.inflate.mjs";
const { chromium } = await import(process.env.PLAYWRIGHT_MODULE || "playwright");
const url = process.env.TEST_URL || "http://127.0.0.1:17272";
const only = process.env.ONLY?.split(",") ?? null;
const browser = await chromium.launch({ headless: true });
const sample = (name) => readFileSync(new URL(`../public/samples/${name}`, import.meta.url));

const helpers = () => {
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

const made = new Map();
const serve = (name, bytes) => { made.set(name, bytes); return `/made/${name}`; };
const open = async (path, { width = 1440, height = 900} = {}) => {
  const page = await browser.newPage({ viewport: { width, height } });
  await page.route((u) => u.pathname.startsWith("/made/"), (route) => {
    const bytes = made.get(new URL(route.request().url()).pathname.split("/").pop());
    return bytes === undefined ? route.fulfill({ status: 404 }) : route.fulfill({ status: 200, contentType: "application/octet-stream", body: bytes });
  });
  page.errors = [];
  page.on("pageerror", (e) => page.errors.push(String(e)));
  await page.addInitScript(helpers);
  await page.goto(`${url}/?url=${path}`);
  await page.waitForFunction(() => (window.__qubero?.view?.zones.parts.length ?? 0) > 0);
  await page.waitForTimeout(500);
  return page;
};
const done = async (page) => { assert.deepEqual(page.errors, []); await page.close(); };
const state = (page) => page.evaluate(() => T.state());
const settle = (page, ms = 60) => page.evaluate((ms) => T.wait(ms), ms);
/** Bring a byte on screen by scrolling, without moving the cursor. */
const bring = (page, off) => page.evaluate(async (off) => { const v = __qubero.view; if (T.cell(v, off) === null || T.cell(v, off).getBoundingClientRect().bottom > innerHeight - 60 || T.cell(v, off).getBoundingClientRect().top < 150) v.scrollToY(v.anchorY({ byte: off, key: null, y: 0 }) - 250); await T.wait(40); }, off);
const cellAt = (page, off) => page.evaluate((off) => { const r = T.cell(__qubero.view, off).getBoundingClientRect(); return { x: r.x + 5, y: r.y + r.height / 2 }; }, off);
const clickByte = async (page, off) => { await bring(page, off); const c = await cellAt(page, off); await page.mouse.click(c.x, c.y); await settle(page); };
const clickChar = async (page, at) => { const c = await page.evaluate((at) => T.char(at), at); assert.ok(c, `character ${at} is on screen`); await page.mouse.click(c.x, c.y); await settle(page); };

/** The entries of a ZIP, from its local headers. */
const entries = (zip) => {
  const out = [];
  for (let at = 0; zip.readUInt32LE(at) === 0x04034b50; ) {
    const size = zip.readUInt32LE(at + 18), nameLength = zip.readUInt16LE(at + 26), data = at + 30 + nameLength + zip.readUInt16LE(at + 28);
    out.push({ name: zip.toString("latin1", at + 30, at + 30 + nameLength), method: zip.readUInt16LE(at + 8), data, size });
    at = data + size;
  }
  return out;
};
/** A ZIP of [name, bytes, stored?]. */
const makeZip = (files) => {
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
const merge = (ranges) => {
  const out = [];
  for (const [a, b] of [...ranges].sort((p, q) => p[0] - q[0])) {
    const last = out.at(-1);
    if (last !== undefined && a <= last[1]) last[1] = Math.max(last[1], b); else out.push([a, b]);
  }
  return out;
};
/** What a deflate run at byte `data` of a file links, both ways. */
const links = (run, data) => {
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
const bytesOf = (bits) => bits.flatMap(([a, b]) => Array.from({ length: Math.ceil(b / 8) - Math.floor(a / 8) }, (_, i) => Math.floor(a / 8) + i));

const section = async (name, run) => {
  if (only !== null && !only.includes(name)) return;
  const t = Date.now();
  await run();
  console.log(`ok ${name} (${Date.now() - t} ms)`);
};

const zip = sample("notes.zip");
const [readme] = entries(zip);
const readmeLinks = links(zip.subarray(readme.data, readme.data + readme.size), readme.data);

try {
  await section("text", async () => {
    assert.ok(readmeLinks.bytes.equals(inflateRawSync(zip.subarray(readme.data, readme.data + readme.size))));
    const page = await open("/samples/notes.zip");
    await clickByte(page, 0x54);
    let s = await state(page);
    assert.deepEqual([s.shown, s.showing], [true, "stream:0.0.1.14"]);
    const builtAs = s.made;
    // From the stored side: every byte of the run.
    for (let b = readme.data; b < readme.data + readme.size; b++) {
      await bring(page, b);
      const top = (await state(page)).hexTop;
      await clickByte(page, b);
      s = await state(page);
      // By the first bit of the byte, which is the one At cursor names the
      // code of. A byte can hold parts of several codes.
      const want = readmeLinks.bit(b * 8);
      assert.deepEqual(s.link, { origin: "stored", stored: [[b * 8, b * 8 + 1]], decoded: want, row: null }, `byte ${b}`);
      assert.equal(s.text, want.length === 0 ? "" : readmeLinks.bytes.toString("latin1", ...want[0]).replace(/\n$/, " "), `the text marked for byte ${b}`);
      assert.equal(s.hexTop, top, `a click on byte ${b} does not scroll its own side`);
      assert.equal(s.focus, "hex");
      assert.equal(s.bands, want.length > 0 ? 2 : 0, `byte ${b} has its band, or none where it made no text`);
      if (want.length > 0) assert.ok(s.bandOff < 6, `the band ends ${s.bandOff}px from the mark`);
    }
    // From the pane: every character, with the stored side scrolled away.
    let hidden = 0;
    for (let c = 0; c < readmeLinks.bytes.length - 1; c++) {
      // The space a line wraps at can hang past the edge of the text, where
      // there is nothing to press.
      if (!(await page.evaluate((c) => T.char(c).over, c))) { assert.equal(readmeLinks.bytes[c], 0x20); hidden++; continue; }
      if (c % 10 === 0) await page.evaluate(() => __qubero.view.scrollToY(Infinity));
      const top = (await state(page)).paneTop;
      await clickChar(page, c);
      s = await state(page);
      const want = readmeLinks.drawn(c, c + 1);
      assert.deepEqual(s.link, { origin: "decoded", stored: want, decoded: [[c, c + 1]], row: null }, `character ${c}`);
      assert.deepEqual(s.marked, bytesOf(want), `the bytes marked for character ${c}`);
      assert.equal(s.cursor, Math.floor(want[0][0] / 8));
      assert.equal(s.paneTop, top, "a click does not scroll its own side");
      assert.equal(s.focus, "pane");
    }
    assert.ok(hidden < 6, `${hidden} characters were not drawn`);
    assert.equal(s.made, builtAs, "one content, never built again");
    // The At cursor panel names the code that made the character, and not the
    // one in the other bits of the same byte.
    for (const c of [0, 3, 18, 19, 20, 21, 60]) {
      await clickChar(page, c);
      const name = await page.evaluate(() => { const d = __qubero.doc; return d.templateNode(d.locate(__qubero.view.cursorState.bitOffset).node).node.name; });
      assert.equal(name, `literal '${readmeLinks.bytes.toString("latin1", c, c + 1)}'`, `character ${c}`);
    }
    // The chip that is lit, the field in At cursor and the text marked in the
    // pane are one code: at every bit of the first bytes, and after a press on
    // each of the chips there.
    const three = () => page.evaluate(() => {
      const v = __qubero.view, p = __qubero.decoded, d = __qubero.doc;
      const path = d.locate(v.cursorState.bitOffset).node;
      return {
        chips: [...v.el.querySelectorAll(".hv-val-at")].filter(T.drawn).map((e) => `${e.dataset.path},${e.dataset.index}`),
        path: path.join(","), name: d.templateNode(path).node.name,
        panel: document.querySelector(".insp-struct > .insp-crumbs").lastElementChild.textContent,
        pane: p.link.decoded.map((r) => [r.start, r.end]),
      };
    });
    const agree = async (where) => {
      const t = await three();
      assert.deepEqual(t.chips, [t.path], `${where}: the chip that is lit is ${t.name}`);
      assert.equal(t.panel, t.name, `${where}: At cursor says ${t.panel}, not ${t.name}`);
      const one = /^literal '(.)'$/.exec(t.name);
      if (one !== null) assert.equal(readmeLinks.bytes.toString("latin1", ...t.pane[0]), one[1], `${where}: the pane marks ${t.name}`);
      else if (t.name.startsWith("match")) assert.equal(t.pane[0][1] - t.pane[0][0], Number(/\d+/.exec(t.name)[0]), `${where}: the pane marks ${t.name}`);
      return t;
    };
    await bring(page, 0x54);
    for (let b = 0x54 * 8; b < 0x5c * 8; b++) {
      await page.evaluate((b) => { const v = __qubero.view; v.el.focus(); v.setBitCursor(b, { pane: "hex" }); }, b); await settle(page, 20);
      await agree(`bit ${b}`);
    }
    const chips = await page.evaluate(() => [...__qubero.view.el.querySelectorAll(".hv-val[data-index]")].filter((e) => T.drawn(e) && e.getBoundingClientRect().bottom < innerHeight - 60).slice(0, 24).map((e) => [e.dataset.path, e.dataset.index]));
    assert.ok(chips.length > 10, `${chips.length} chips to press`);
    for (const [path, index] of chips) {
      await page.locator(`.hexview .hv-val[data-path="${path}"][data-index="${index}"]:visible`).first().click(); await settle(page);
      assert.equal((await agree(`the chip ${index}`)).path, `${path},${index}`, "a press on a chip goes to its own code");
    }
    // Alt+↓ goes from code to code and leaves none out, and Alt+↑ goes back.
    await page.evaluate(() => { const v = __qubero.view; v.el.focus(); v.setCursor(0x54); }); await settle(page);
    const steps = [(await agree("before Alt+↓")).pane[0]];
    for (let i = 0; i < 20; i++) {
      await page.keyboard.press("Alt+ArrowDown"); await settle(page);
      steps.push((await agree(`Alt+↓ ${i}`)).pane[0]);
      assert.equal(steps.at(-1)[0], steps.at(-2)[1], `Alt+↓ ${i} goes to the next code`);
    }
    for (let i = 19; i >= 0; i--) {
      await page.keyboard.press("Alt+ArrowUp"); await settle(page);
      assert.deepEqual((await agree(`Alt+↑ ${i}`)).pane[0], steps[i], `Alt+↑ goes back to code ${i}`);
    }
    // One bit at a time.
    for (let b = 0x54 * 8; b < 0x58 * 8; b++) {
      await page.evaluate((b) => { const v = __qubero.view; v.el.focus(); v.setBitCursor(b, { pane: "hex" }); v.setSelection(b, b + 1); v.render(); v.onSelectionChange(v.selectionRange); }, b); await settle(page);
      s = await state(page);
      assert.deepEqual([s.link.stored, s.link.decoded], [[[b, b + 1]], readmeLinks.bit(b)], `bit ${b}`);
    }
    await page.evaluate(() => { const v = __qubero.view; v.setCursor(0x54); });
    // A drag over several characters, and a selection of bytes.
    const [a, b] = await page.evaluate(() => [T.char(7), T.char(30)]);
    await page.mouse.move(a.x, a.y); await page.mouse.down(); await page.mouse.move(b.x, b.y, { steps: 5 }); await page.mouse.up(); await settle(page);
    s = await state(page);
    assert.equal(s.link.origin, "decoded");
    assert.deepEqual(s.link.stored, readmeLinks.drawn(...s.link.decoded[0]));
    assert.ok(s.link.decoded[0][0] === 7 && s.link.decoded[0][1] >= 30, JSON.stringify(s.link.decoded));
    assert.deepEqual(s.marked, bytesOf(s.link.stored));
    await bring(page, 0x60);
    const [p, q] = [await cellAt(page, 0x5a), await cellAt(page, 0x66)];
    await page.mouse.move(p.x, p.y); await page.mouse.down(); await page.mouse.move(q.x, q.y, { steps: 5 }); await page.mouse.up(); await settle(page);
    s = await state(page);
    assert.deepEqual(s.link, { origin: "stored", stored: [[0x5a * 8, 0x67 * 8]], decoded: readmeLinks.decoded(0x5a * 8, 0x67 * 8).slice(0, 1), row: null });
    // Arrow keys in the pane move its caret and the file's cursor with it.
    await clickChar(page, 20);
    await page.keyboard.press("ArrowRight"); await settle(page);
    s = await state(page);
    assert.deepEqual(s.link, { origin: "decoded", stored: readmeLinks.drawn(21, 22), decoded: [[21, 22]], row: null });
    // The second entry has its own content; the header has none.
    const second = entries(zip)[1];
    await clickByte(page, second.data + 5);
    s = await state(page);
    const other = links(zip.subarray(second.data, second.data + second.size), second.data);
    assert.notEqual(s.showing, "stream:0.0.1.14");
    assert.deepEqual(s.link.decoded, other.bit((second.data + 5) * 8));
    await done(page);
  });

  await section("table", async () => {
    const db = sample("notes.sqlite");
    const varint = (at) => { let v = 0, n = 0; for (;;) { const b = db[at + n++]; v = v * 128 + (b & 127); if (b < 128) return [v, n]; } };
    const rows = [0, 1].map((i) => {
      const at = db.readUInt16BE(108 + 2 * i);
      const [size, n] = varint(at);
      return [at, at + n + varint(at + n)[1] + size];
    });
    const page = await open("/samples/notes.sqlite");
    for (const [i, [from, to]] of rows.entries()) for (const b of [from, from + 9, to - 1]) {
      await bring(page, b);
      const top = (await state(page)).hexTop;
      await clickByte(page, b);
      const s = await state(page);
      assert.deepEqual([s.showing, s.link.row, s.row, s.hexTop], ["table:24.6", i, String(i), top], `byte ${b} is in row ${i}`);
    }
    for (const i of [0, 1, 0]) {
      await page.evaluate(() => __qubero.view.scrollToY(0));
      await page.locator(`.decoded .tbl-row[data-index="${i}"] .tbl-cell[data-column="1"]`).click(); await settle(page);
      const s = await state(page);
      const [from, to] = rows[i];
      assert.deepEqual(s.link, { origin: "decoded", stored: [[from * 8, to * 8]], decoded: [], row: i });
      assert.deepEqual([s.row, s.focus, s.cursor], [String(i), "pane", from]);
      assert.ok(s.marked.length > 0 && s.marked.every((b) => b >= from && b < to) && s.marked[0] === from, "the row's bytes are marked, from its first");
    }
    await done(page);
  });

  await section("picture", async () => {
    const png = sample("tiny.png");
    let at = 8;
    while (png.toString("latin1", at + 4, at + 8) !== "IDAT") at += 12 + png.readUInt32BE(at);
    const size = png.readUInt32BE(at), data = at + 8;
    const [w, h] = [png.readUInt32BE(16), png.readUInt32BE(20)];
    // The deflate run is inside a zlib wrapper of two bytes at the front.
    const link = links(png.subarray(data + 2, data + size), data + 2);
    assert.ok(link.bytes.equals(inflateSync(png.subarray(data, data + size))));
    // One filter byte in front of each row, and four bytes to a pixel.
    const raw = (x, y) => y * (1 + 4 * w) + 1 + 4 * x;
    const page = await open("/samples/tiny.png");
    await clickByte(page, 0x78);
    assert.equal((await state(page)).showing, "picture");
    for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
      // The pixel's place, found by its colour. Every filter is 0, so the raw
      // bytes are the colours.
      const rgb = [...link.bytes.subarray(raw(x, y), raw(x, y) + 3)];
      const p = await page.evaluate((rgb) => {
        const c = document.querySelector(".decoded canvas"), g = c.getContext("2d"), d = g.getImageData(0, 0, c.width, c.height).data;
        let n = 0, sx = 0, sy = 0;
        for (let i = 0; i < d.length; i += 4) if (d[i] === rgb[0] && d[i + 1] === rgb[1] && d[i + 2] === rgb[2]) { n++; sx += (i / 4) % c.width; sy += Math.floor(i / 4 / c.width); }
        const r = c.getBoundingClientRect();
        return { n, x: r.x + (sx / n) * (r.width / c.width), y: r.y + (sy / n) * (r.height / c.height) };
      }, rgb);
      assert.ok(p.n > 100, `pixel ${x},${y} is drawn`);
      await page.mouse.click(p.x, p.y); await settle(page);
      const s = await state(page);
      const want = link.drawn(raw(x, y), raw(x, y) + 4);
      assert.deepEqual([s.link.origin, s.link.stored], ["decoded", want], `pixel ${x},${y}`);
      assert.deepEqual(s.marked, bytesOf(want));
      assert.equal(s.focus, "pane");
    }
    // The other way: the first pixel a byte made, named by its own field.
    for (let b = data + 2; b < data + size - 4; b++) {
      await clickByte(page, b);
      const lit = await page.evaluate(() => __qubero.decoded.selectionOverride());
      const first = link.bit(b * 8).flatMap(([p, q]) => Array.from({ length: q - p }, (_, i) => p + i)).find((i) => i % (1 + 4 * w) !== 0);
      const pixel = first === undefined ? null : Math.floor(first / (1 + 4 * w)) * w + Math.floor(((first % (1 + 4 * w)) - 1) / 4);
      assert.equal(lit === null ? null : lit.path.at(-1), pixel, `byte ${b}`);
    }
    await done(page);
  });

  await section("keys", async () => {
    const page = await open("/samples/notes.zip");
    await clickByte(page, 0x54);
    const was = await page.evaluate(() => T.bytes());
    const keys = ["a", "7", "Delete", "Backspace", "Insert", "Enter", "Control+z", "Control+y", "Control+Shift+z", "Control+x", "Control+v", "Escape", "Tab", "Shift+Tab"];
    const inPane = async (page, focus, typed = keys) => {
      const start = await page.evaluate(() => T.bytes());
      const s0 = await state(page);
      for (const key of typed) {
        await focus();
        await page.keyboard.press(key); await settle(page, 10);
        const s = await state(page);
        assert.deepEqual([await page.evaluate(() => T.bytes()), s.edits, s.undo], [start, s0.edits, s0.undo], `${key} in the pane changes nothing`);
      }
    };
    await inPane(page, () => clickChar(page, 30));
    assert.match((await state(page)).status, /./);
    await clickChar(page, 30);
    assert.match((await state(page)).status, /read-only/);
    assert.doesNotMatch((await state(page)).status, /Overwrite/);
    // Typing on the stored side: both digits of one byte, each refreshing the
    // pane, then undone one at a time.
    const at = 0x70;
    await clickByte(page, at);
    assert.match((await state(page)).status, /Overwrite/);
    const texts = () => page.evaluate(() => [...__qubero.decoded.el.querySelectorAll(".tv-rows .tv-text")].map((e) => e.textContent).join(""));
    const plain = await texts();
    const expected = async () => {
      const now = Buffer.from(await page.evaluate(() => T.bytes()), "base64");
      try { return links(now.subarray(readme.data, readme.data + readme.size), readme.data).bytes.toString("latin1"); } catch { return null; }
    };
    for (const key of ["4", "f", "Control+z", "Control+z"]) {
      await page.keyboard.press(key); await settle(page, 250);
      const now = Buffer.from(await page.evaluate(() => T.bytes()), "base64"), before = Buffer.from(was, "base64");
      assert.deepEqual([...now.keys()].filter((i) => now[i] !== before[i] && i !== at), [], `${key} changes only the byte at the cursor`);
      const want = await expected(), s = await state(page);
      if (want !== null && s.says === null && /^[\x20-\x7e\n]*$/.test(want)) assert.equal(await texts(), want.replaceAll("\n", ""), `the pane shows the text after ${key}`);
      else console.log(`   after ${key}: ${s.says ?? s.head}`);
    }
    assert.equal(await page.evaluate(() => T.bytes()), was);
    await settle(page, 300);
    assert.equal(await texts(), plain, "undone, the text is as it was");
    await inPane(page, () => clickChar(page, 30));
    // Undo is there to take back something now, and still not from the pane.
    await clickByte(page, 3); await page.keyboard.type("0405"); await settle(page, 200);
    await clickByte(page, 0x54);
    await inPane(page, () => clickChar(page, 30));
    // The keyboard stays in the pane through Escape and refused keys, with no
    // click between them.
    await clickChar(page, 30);
    const still = await page.evaluate(() => T.bytes());
    for (const key of ["Escape", "a", "Delete", "Escape", "7", "Control+z", "Insert", "b"]) {
      await page.keyboard.press(key); await settle(page, 10);
      assert.deepEqual([(await state(page)).focus, await page.evaluate(() => T.bytes()) === still], ["pane", true], `${key} leaves the keyboard in the pane`);
    }
    // Buttons and gutters have no key that edits either.
    await inPane(page, () => page.evaluate(() => __qubero.dock.handle.focus()));
    await inPane(page, () => page.locator(".dp-open").focus(), keys.filter((k) => k !== "Enter"));
    await done(page);

    for (const [file, byte, target] of [["notes.sqlite", 0xfb0, ".decoded .tbl-row"], ["tiny.png", 0x78, ".decoded canvas"]]) {
      const page = await open(`/samples/${file}`);
      await clickByte(page, byte); await page.keyboard.press("0"); await settle(page, 300);
      await inPane(page, () => page.locator(target).first().click({ position: { x: 60, y: 8 } }));
      await done(page);
    }
  });

  await section("zoom", async () => {
    // Heading only, Bytes and Fields, for a structure the picks are in.
    for (const level of ["heading", "bytes", "fields"]) {
      const page = await open("/samples/notes.zip");
      await clickByte(page, 0x54);
      const set = () => page.evaluate(async (level) => {
        const v = __qubero.view, z = [...v.zones.parts, ...v.zones.inner].find((z) => z.head.name.endsWith("readme.txt"));
        v.setCursor(v.doc.lengthBytes - 1);
        v.levels.clear();
        if (level === "heading") v.changeLevels(null, null, () => v.levels.outAll([z]));
        else if (level === "fields") v.changeLevels(null, null, () => v.levels.list([...v.zones.inner].filter((i) => i.from >= z.from && i.to <= z.to).at(-1) ?? z));
        else { v.rezone(); v.render(); }
        await T.wait(60);
      }, level);
      // The content stays while the cursor is in the run's own fields only, so
      // come back to it from the pane after changing the level.
      await clickChar(page, 12);
      await page.evaluate(() => { __qubero.view.onCursorChange = ((f) => (c) => { if (!window.quiet) f(c); })(__qubero.view.onCursorChange); window.quiet = true; });
      await set();
      await page.evaluate(() => { window.quiet = false; });
      for (const c of [3, 50, 90]) {
        await clickChar(page, c);
        const s = await state(page), want = readmeLinks.drawn(c, c + 1);
        assert.deepEqual(s.link.stored, want, `${level}: character ${c}`);
        assert.equal(s.cursor, Math.floor(want[0][0] / 8));
        assert.ok(s.marked.includes(s.cursor), `${level}: the byte at the cursor is drawn and marked`);
        assert.equal(await page.evaluate((c) => { const e = T.cell(__qubero.view, c); const r = e?.getBoundingClientRect(); const b = __qubero.view.el.getBoundingClientRect(); return !!r && r.top >= b.top && r.bottom <= b.bottom; }, s.cursor), true, `${level}: on screen`);
      }
      const s = await state(page);
      await clickByte(page, s.cursor);
      assert.deepEqual((await state(page)).link.decoded, readmeLinks.bit(s.cursor * 8));
      await done(page);
    }
  });

  await section("room", async () => {
    const page = await open("/samples/notes.zip", { width: 1920 });
    await clickByte(page, 0x54);
    const now = () => page.evaluate(() => { const q = __qubero, w = (e) => e.getBoundingClientRect().width; return { shown: q.dock.shown, fold: w(q.dock.folded), pane: w(q.decoded.el), hex: w(q.view.el), row: q.view.bytesPerRow, fits: q.view.fitsBytesPerRow(q.view.bytesPerRow), over: document.documentElement.scrollWidth - innerWidth, right: Math.max(...[q.decoded.el, q.dock.folded].map((e) => e.getBoundingClientRect().right)) }; });
    const seen = new Map();
    for (const down of [true, false]) for (let i = 0; i <= 50; i++) {
      const width = down ? 1950 - i * 20 : 950 + i * 20;
      await page.setViewportSize({ width, height: 900 }); await settle(page, 60);
      const r = await now();
      await settle(page, 60);
      assert.deepEqual(await now(), r, `at ${width} px the layout is still`);
      assert.ok(r.over <= 0 && r.right <= width + 0.5, `at ${width} px nothing is past the edge: ${JSON.stringify(r)}`);
      if (r.shown) assert.ok(r.row === 16 && r.fits && r.pane >= 300, `at ${width} px: ${JSON.stringify(r)}`);
      if (seen.has(width)) assert.equal(r.shown, seen.get(width), `at ${width} px it is the same on the way down and up`);
      seen.set(width, r.shown);
    }
    console.log("   shown from", Math.min(...[...seen].filter(([, s]) => s).map(([w]) => w)), "px");
    await page.setViewportSize({ width: 1440, height: 900 }); await settle(page, 100);
    // Drag the handle, use its keys, and fold and open the pane.
    const before = (await now()).pane, h = await page.locator(".dp-gutter-handle").boundingBox();
    await page.mouse.move(h.x + 12, 400); await page.mouse.down(); await page.mouse.move(h.x + 52, 400, { steps: 4 }); await page.mouse.up(); await settle(page);
    const dragged = (await now()).pane;
    assert.ok(dragged < before, `${before} to ${dragged}`);
    await page.keyboard.press("Tab");
    await page.locator(".dp-gutter-handle").focus(); await page.keyboard.press("ArrowLeft"); await settle(page);
    assert.equal((await now()).pane, Math.min(before, dragged + 16));
    await page.getByRole("button", { name: "Collapse", exact: true }).last().click(); await settle(page);
    let r = await now();
    assert.deepEqual([r.shown, r.fold > 0], [false, true]);
    assert.equal((await state(page)).focus, "hex");
    await clickByte(page, 0x60);
    await page.locator(".dp-folded button").click(); await settle(page, 150);
    r = await now();
    assert.equal(r.shown, true);
    assert.deepEqual((await state(page)).link.decoded, readmeLinks.bit(0x60 * 8), "opened, it shows what the cursor is on");
    // Another view and back.
    await page.getByRole("button", { name: "Listing", exact: true }).first().click(); await settle(page, 100);
    assert.equal((await now()).shown, false);
    await page.getByRole("button", { name: "Hex", exact: true }).first().click(); await settle(page, 200);
    assert.equal((await now()).shown, true);
    await done(page);
  });

  await section("tabs", async () => {
    const page = await open("/samples/notes.zip");
    await clickByte(page, 0x54); await clickChar(page, 25);
    const was = await state(page);
    await page.evaluate(() => { window.first = __qubero; });
    await page.locator(".dp-open").click(); await page.waitForTimeout(600);
    const inTab = await page.evaluate(() => ({ space: __qubero.doc.space, shown: __qubero.dock.shown, tabs: __qubero.tabs.all.length, text: String.fromCharCode(...__qubero.doc.read(0, 6).bytes) }));
    assert.deepEqual([inTab.shown, inTab.tabs, inTab.text], [false, 2, "Qubero"]);
    assert.notEqual(inTab.space, 0);
    // Back: the same content, the same pick, and the keys are still right.
    await page.evaluate(() => { window.__qubero = window.first; });
    await page.locator("[role=tab]").first().click(); await page.waitForTimeout(400);
    const back = await state(page);
    assert.deepEqual([back.showing, back.made, back.cursor], [was.showing, was.made, was.cursor]);
    await clickChar(page, 40);
    assert.deepEqual((await state(page)).link.stored, readmeLinks.drawn(40, 41));
    // Another file over it: the pane is the new file's own.
    const chooser = page.waitForEvent("filechooser");
    await page.locator("button", { hasText: /^Open$/ }).first().click();
    await (await chooser).setFiles({ name: "notes.sqlite", mimeType: "application/octet-stream", buffer: sample("notes.sqlite") });
    await page.waitForFunction(() => __qubero.doc.name === "notes.sqlite"); await page.waitForTimeout(800);
    await clickByte(page, 0xfb0);
    assert.equal((await state(page)).showing, "table:24.6");
    await done(page);
  });

  await section("damaged", async () => {
    const good = makeZip([["a.txt", Buffer.from("The quick brown fox jumps over the lazy dog. ".repeat(12) + "Pack my box with five dozen liquor jugs, then sphinx of black quartz judge my vow.\n")], ["b.txt", Buffer.from("second file\n".repeat(9))]]);
    const [a] = entries(good);
    const bad = Buffer.from(good);
    // A block of the reserved type 3.
    bad[a.data] = good[a.data] | 0x06;
    const page = await open(serve("bad.zip", bad));
    await clickByte(page, a.data);
    let s = await state(page);
    console.log("   it says:", s.says);
    assert.match(s.says, /a\.txt/);
    assert.ok(s.says.length > 15);
    // Typing the right value over it unpacks it, undo takes that back, and
    // redo gives it again.
    await page.keyboard.type(good[a.data].toString(16).padStart(2, "0")); await settle(page, 400);
    s = await state(page);
    assert.equal(s.says, null, `it is shown once mended: ${s.says}`);
    await clickChar(page, 4);
    const link = links(good.subarray(a.data, a.data + a.size), a.data);
    assert.deepEqual((await state(page)).link.stored, link.drawn(4, 5));
    await clickByte(page, a.data);
    const undos = await page.evaluate(() => { let n = 0; while (__qubero.doc.canUndo) { __qubero.doc.undo(); n++; } return n; }); await settle(page, 400);
    assert.match((await state(page)).says ?? "", /a\.txt/, `after ${undos} undos it says why again`);
    await done(page);
  });

  await section("loading", async () => {
    // Text that packs to more than the 64 KiB the page reads at a time, and
    // behind it more than the 32 MiB of the file the page keeps.
    let seed = 7;
    const rnd = () => (seed = (seed * 1103515245 + 12345) & 0x7fffffff) / 0x7fffffff;
    const words = Array.from({ length: 60000 }, () => Math.floor(rnd() * 1e9).toString(36)).join(" ");
    const slow = makeZip([["slow.txt", Buffer.from(words)], ["pad.bin", Buffer.alloc(40 * 1024 * 1024, 0x55), true]]);
    const [e, pad] = entries(slow), deep = e.data + 150000;
    assert.ok(deep < e.data + e.size - 1000);
    const page = await open(serve("slow.zip", slow));
    // Reading the rest of the file puts the front of it out of memory, with
    // the view down there so that it does not ask for the front again. From
    // here on nothing of the front is answered.
    await page.evaluate((b) => { T.hold(0, b); __qubero.view.setCursor(__qubero.doc.lengthBytes - 1); }, e.data + e.size); await settle(page, 200);
    // The pane may still be reading the text through, which keeps the front in
    // memory, so the rest is read again until the front has gone.
    const gone = await page.evaluate(async ([from, to, deep]) => {
      const d = __qubero.doc;
      for (let i = 0; i < 30; i++) {
        for (let at = from; at < to; at += 1 << 20) await d.ensureRange(at, Math.min(1 << 20, to - at));
        if (!d.editor.has_chunk(d.space, Math.floor(deep / 65536))) return true;
        await T.wait(300);
      }
      return false;
    }, [pad.data + (4 << 20), pad.data + pad.size, deep]);
    assert.ok(gone, "the bytes the cursor goes to are out of memory");
    await page.evaluate((b) => __qubero.view.setCursor(b), deep);
    await page.waitForFunction(() => T.held > 0, null, { timeout: 15000 }).catch(() => {});
    await settle(page, 200);
    let s = await state(page);
    const held = await page.evaluate(() => T.held);
    console.log("   held", held, "reads; the pane says:", s.says ?? s.head);
    assert.ok(held > 0, "reads are being held");
    const link = links(slow.subarray(e.data, e.data + e.size), e.data);
    // The part of the run the core has read already can be marked. What may
    // not be there is a wrong mark.
    if (s.link !== null && s.link.decoded.length > 0) assert.deepEqual(s.link.decoded, link.bit((deep) * 8));
    assert.equal(s.edits, 0);
    // Nothing is typed into bytes that are not there, from either side.
    await page.evaluate(() => __qubero.decoded.el.focus()); await page.keyboard.type("ab"); await settle(page);
    assert.equal((await state(page)).edits, 0);
    // The cursor goes elsewhere and back while it loads.
    await page.evaluate(() => __qubero.view.setCursor(0)); await settle(page);
    await page.evaluate((b) => __qubero.view.setCursor(b), deep); await settle(page);
    await page.evaluate(() => T.letGo()); await page.waitForFunction(() => __qubero.decoded.link?.decoded.length > 0, null, { timeout: 15000 });
    s = await state(page);
    assert.deepEqual(s.link.decoded, link.bit((deep) * 8));
    await done(page);

    // A file whose own bytes are held from the start: until they arrive the
    // pane says it is loading, and not that there is nothing at the cursor.
    const gz = gzipSync(Buffer.from(randomBytes(6 << 20).toString("base64")));
    assert.ok(gz.length > 5 << 20);
    const late = await browser.newPage({ viewport: { width: 1440, height: 900 } });
    late.errors = [];
    late.on("pageerror", (err) => late.errors.push(String(err)));
    await late.route((u) => u.pathname === "/made/slow.gz", (route) => route.fulfill({ status: 200, contentType: "application/octet-stream", body: gz }));
    await late.addInitScript(helpers);
    await late.addInitScript(() => T.hold(3 << 20));
    await late.goto(`${url}/?url=/made/slow.gz`);
    await late.waitForFunction(() => /^Loading/.test(document.querySelector(".decoded .dp-state")?.textContent ?? ""), null, { timeout: 15000 });
    await late.evaluate(() => { T.letGo(); __qubero.view.setCursor(5000); });
    await late.waitForFunction(() => __qubero.decoded.showing.startsWith("stream") && __qubero.decoded.link?.decoded.length > 0, null, { timeout: 20000 });
    await done(late);
  });

  await section("large", async () => {
    const line = (i) => `line ${String(i).padStart(9, "0")} of a text that is unpacked in parts\n`;
    const parts = []; let n = 0;
    for (let i = 0; n < 110 * 1024 * 1024; i++) { const l = line(i); parts.push(l); n += l.length; }
    const text = Buffer.from(parts.join(""));
    const big = makeZip([["big.txt", text], ["after.txt", Buffer.from("the file after it\n")]]);
    const [e] = entries(big);
    console.log(`   ${text.length} bytes packed in ${e.size}`);
    const page = await open(serve("big.zip", big));
    await page.evaluate(() => {
      window.gaps = 0;
      let last = performance.now();
      const tick = () => { const t = performance.now(); window.gaps = Math.max(window.gaps, t - last); last = t; requestAnimationFrame(tick); };
      requestAnimationFrame(tick);
    });
    const t = Date.now();
    await page.evaluate((b) => {
      window.said = new Set();
      new MutationObserver(() => { const p = __qubero.decoded.el.querySelector(".dp-state"); if (p) window.said.add(p.textContent); }).observe(__qubero.decoded.el, { subtree: true, childList: true, characterData: true });
      window.gaps = 0; __qubero.view.setCursor(b);
    }, e.data + 2000);
    await page.waitForFunction(() => __qubero.decoded.el.querySelector(".tv-row, .dp-state")?.matches(".tv-row") ?? false, null, { timeout: 120000 });
    console.log(`   shown after ${Date.now() - t} ms, longest frame ${Math.round(await page.evaluate(() => window.gaps))} ms`);
    await page.waitForFunction(() => __qubero.decoded.link?.decoded.length > 0, null, { timeout: 60000 });
    let s = await state(page);
    const [at] = s.link.decoded[0];
    // Every line is as long as the next, so the text at any offset is known.
    const shownText = await page.evaluate(() => [...__qubero.decoded.el.querySelectorAll(".tv-rows .is-sel")].map((e) => e.textContent).join(""));
    if (shownText !== "") assert.ok(text.toString("latin1", ...s.link.decoded[0]).replaceAll("\n", "").startsWith(shownText.slice(0, 20)), "the mark is on the right text");
    assert.ok(at > 0 && at < text.length);
    // Deep in it, from the stored side, and a key that edits it.
    await page.evaluate((b) => { window.gaps = 0; __qubero.view.setCursor(b); }, e.data + Math.floor(e.size * 0.9)); await page.waitForTimeout(1500);
    s = await state(page);
    assert.ok(s.link.decoded[0][0] > text.length * 0.8, JSON.stringify(s.link));
    console.log(`   a move to 90% of the run: longest frame ${Math.round(await page.evaluate(() => window.gaps))} ms`);
    console.log("   it said:", JSON.stringify(await page.evaluate(() => [...window.said])));
    // Two digits typed into a byte near the end, with the pane showing the
    // stream. Until it has been read again its offsets are of the old bytes,
    // so nothing in it is marked or can be picked.
    const at90 = e.data + Math.floor(e.size * 0.9);
    const old = await page.evaluate((b) => { __qubero.view.setCursor(b); __qubero.view.el.focus(); return __qubero.doc.read(b, 1).bytes[0]; }, at90);
    await page.waitForTimeout(500);
    const first = (await page.evaluate(() => { const r = __qubero.decoded.el.querySelector(".tv-text").getBoundingClientRect(); return { x: r.x + 20, y: r.y + 8 }; }));
    await page.evaluate(() => { window.gaps = 0; });
    await page.keyboard.type((old ^ 0x11).toString(16).padStart(2, "0"));
    const during = await page.evaluate(async () => { return { stale: __qubero.decoded.stale, link: __qubero.decoded.link, cursor: __qubero.view.cursor }; });
    assert.equal(during.stale, true, "the pane knows it is out of date as soon as the key is pressed");
    {
      await page.mouse.click(first.x, first.y);
      const after = await page.evaluate(() => ({ link: __qubero.decoded.link, cursor: __qubero.view.cursor, stale: __qubero.decoded.stale }));
      if (after.stale) assert.deepEqual([after.link?.origin === "decoded", after.cursor], [false, during.cursor], "a pick in content that is out of date is not taken");
    }
    await page.waitForFunction(() => !__qubero.decoded.stale, null, { timeout: 30000 }); await page.waitForTimeout(1500);
    s = await page.evaluate(() => ({ says: T.state().says, link: T.state().link }));
    console.log(`   an edit at 90%: longest frame ${Math.round(await page.evaluate(() => window.gaps))} ms, now ${s.says ?? JSON.stringify(s.link)}`);
    // Undone, it is as it was. The cursor moves on while the stream is still
    // being unpacked again, at several moments of that, and each time the text
    // it goes to is brought on screen once it is there.
    for (const [i, wait] of [0, 300, 700, 1200].entries()) {
      if (i > 0) { await page.evaluate((b) => { __qubero.view.setCursor(b); __qubero.view.el.focus(); }, at90); await page.keyboard.type((old ^ 0x11).toString(16).padStart(2, "0")); await page.waitForFunction(() => !__qubero.decoded.stale, null, { timeout: 30000 }); }
      const to = i % 2 === 0 ? at90 - 100 : e.data + Math.floor(e.size * 0.3);
      await page.evaluate(() => { while (__qubero.doc.canUndo) __qubero.doc.undo(); __qubero.view.el.focus(); });
      await page.waitForTimeout(wait);
      await page.evaluate((b) => __qubero.view.setCursor(b), to);
      await page.waitForFunction((b) => { const l = __qubero.decoded.link; return l?.origin === "stored" && l.stored[0].startBit === b * 8 && l.decoded.length > 0 && T.state().text !== ""; }, to, { timeout: 30000 }).catch(() => {});
      const { link, text: marked } = await state(page);
      const [start, end] = link.decoded[0];
      assert.ok(i % 2 === 0 ? start > text.length * 0.8 : start < text.length * 0.5, JSON.stringify(link));
      assert.ok(marked.length > 0 && text.toString("latin1", start, end).replaceAll("\n", " ").startsWith(marked.slice(0, 20)), `moved ${wait} ms after an undo, the mark is on its text: ${JSON.stringify(marked.slice(0, 40))}`);
    }
    await done(page);
  });

  await section("bytes", async () => {
    // A stream that is no text: hex rows in the pane, with offsets of its own.
    const raw = Buffer.from(Array.from({ length: 900 }, (_, i) => (i * i * 7 + (i >> 3)) & 255));
    const file = makeZip([["x.txt", Buffer.from("hello, hello, hello\n")], ["raw.bin", raw]]);
    const e = entries(file)[1], link = links(file.subarray(e.data, e.data + e.size), e.data);
    const page = await open(serve("raw.zip", file));
    await clickByte(page, e.data + 60);
    const inner = () => page.evaluate(() => { const v = __qubero.decoded.el.querySelector(".hexview"); return { offs: [...v.querySelectorAll(".hv-hex [data-off]")].filter((c) => T.drawn(c) && (c.matches(".hv-hl, .hv-hlbits"))).map((c) => Number(c.dataset.off)) }; });
    let s = await state(page);
    const want = link.bit((e.data + 60) * 8);
    assert.deepEqual(s.link.decoded, want);
    assert.ok(s.bandOff !== null && s.bandOff < 6, `the band ends ${s.bandOff}px from the mark`);
    assert.deepEqual((await inner()).offs, want.flatMap(([a, b]) => Array.from({ length: b - a }, (_, i) => a + i)));
    const was = await page.evaluate(() => T.bytes());
    for (const at of [0, 17, 40]) {
      await page.evaluate(() => { const v = __qubero.decoded.el.querySelector(".hexview"); v.dispatchEvent(new WheelEvent("wheel", { deltaY: -5000, bubbles: true, cancelable: true })); }); await settle(page);
      const c = await page.evaluate((at) => { const r = [...__qubero.decoded.el.querySelectorAll(`.hv-hex [data-off="${at}"]`)].find(T.drawn)?.getBoundingClientRect(); return r ? { x: r.x + 5, y: r.y + 8 } : null; }, at);
      assert.ok(c, `byte ${at} of the stream is drawn`);
      await page.mouse.click(c.x, c.y); await settle(page);
      s = await state(page);
      assert.deepEqual(s.link, { origin: "decoded", stored: link.drawn(at, at + 1), decoded: [[at, at + 1]], row: null });
      await page.keyboard.type("ab"); await page.keyboard.press("Delete"); await page.keyboard.press("Control+z"); await settle(page);
      assert.equal(await page.evaluate(() => T.bytes()), was);
    }
    await done(page);
  });

  await section("random", async () => {
    const seeds = process.env.SEED ? [Number(process.env.SEED)] : [1, 2];
    const steps = Number(process.env.STEPS) || 60;
    const two = makeZip([["one.txt", Buffer.from("alpha beta gamma delta alpha beta gamma\n".repeat(6))], ["two.bin", Buffer.from(Array.from({ length: 300 }, (_, i) => (i * 37) & 255))], ["three.txt", Buffer.from("x,y\n1,2\n3,4\n")]]);
    for (const [file, isZip] of [["/samples/notes.zip", true], [serve("two.zip", two), true], ["/samples/notes.sqlite", false], ["/samples/tiny.png", false]]) for (const seed of seeds) {
      let x = seed * 7919;
      const rnd = (n) => (x = (x * 1103515245 + 12345) & 0x7fffffff) % n;
      const name = file.split("/").pop(), whole = made.get(name) ?? sample(name);
      // Where most of the clicks go: what the pane has something to show for.
      const spans = isZip ? entries(whole).map((e) => [e.data, e.data + e.size]) : name === "tiny.png" ? [[75, 158]] : [[3936, 4096], [7856, 8192], [12200, 12288]];
      const page = await open(file);
      let lost = 0;
      const tally = {}; let linked = 0;
      const log = [];
      for (let i = 0; i < steps; i++) {
        const before = await state(page), bytes = Buffer.from(await page.evaluate(() => T.bytes()), "base64");
        const pick = rnd(10);
        const say = (what) => { log.push(what); return `${file} seed ${seed} step ${i}: ${log.slice(-6).join(", ")}`; };
        let where = "";
        if (pick < 3) { const [from, to] = spans[rnd(spans.length)], b = rnd(4) === 0 ? rnd(before.length) : Math.min(before.length - 1, from + rnd(to - from)); where = say(`byte ${b}`); await bring(page, b); if (await page.evaluate((b) => T.cell(__qubero.view, b) !== null, b)) await clickByte(page, b); }
        else if (pick < 5) {
          const spot = await page.evaluate((r) => {
            const list = [...__qubero.decoded.el.querySelectorAll(".tv-rows .tv-text, .tbl-row .tbl-cell:not(button), canvas, .hv-hex [data-off]")].filter((e) => T.drawn(e) && e.getBoundingClientRect().bottom < innerHeight - 40);
            if (list.length === 0) return null;
            const b = list[r % list.length].getBoundingClientRect();
            return { x: Math.min(innerWidth - 4, b.x + 2 + (r % Math.max(1, b.width - 4))), y: b.y + 2 + (r % Math.max(1, b.height - 4)) };
          }, rnd(1e6));
          where = say(`pane ${JSON.stringify(spot)}`);
          if (spot !== null) { await page.mouse.click(spot.x, spot.y); await settle(page); }
        } else {
          const keys = ["ArrowRight", "ArrowLeft", "ArrowDown", "ArrowUp", "3", "f", "Delete", "Backspace", "Control+z", "Control+y", "Shift+ArrowRight", "Insert", "PageDown"];
          const key = keys[rnd(keys.length)];
          where = say(`${key} (${before.focus})`);
          const drawn = await page.evaluate(() => { const v = __qubero.view, e = T.cell(v, v.cursor); if (e === null) return false; const r = e.getBoundingClientRect(), b = v.el.getBoundingClientRect(); return r.bottom > b.top && r.top < b.bottom; });
          const insert = await page.evaluate(() => __qubero.view.insertMode);
          await page.keyboard.press(key); await settle(page);
          const after = Buffer.from(await page.evaluate(() => T.bytes()), "base64");
          if (before.focus !== "hex") { const s = await state(page); assert.deepEqual([after.equals(bytes), s.edits, s.undo], [true, before.edits, before.undo], where); }
          else if (key.startsWith("Arrow") || key.startsWith("Shift") || ["PageDown", "Insert"].includes(key)) assert.ok(after.equals(bytes), where);
          else if (!key.startsWith("Control") && !after.equals(bytes)) {
            assert.ok(drawn || before.selection !== null, `${where}: the byte it changed was on screen`);
            const [from, to] = before.selection !== null ? [before.selection.startBit >> 3, Math.ceil(before.selection.endBit / 8)] : key === "Backspace" ? [before.cursor - 1, before.cursor] : [before.cursor, before.cursor + (insert && key !== "Delete" ? 0 : 1)];
            // What is in front of and behind the cursor's byte is as it was.
            // In insert mode the second digit goes into the byte the first put
            // in, so that byte may differ too.
            assert.ok(after.subarray(0, Math.max(0, from)).equals(bytes.subarray(0, Math.max(0, from))), `${where}: in front`);
            const tail = bytes.length - to - (insert ? 1 : 0);
            assert.ok(tail <= 0 || after.subarray(after.length - tail).equals(bytes.subarray(bytes.length - tail)), `${where}: behind`);
          }
        }
        await settle(page, 120);
        // The two sides correspond.
        const s = await state(page), now = Buffer.from(await page.evaluate(() => T.bytes()), "base64");
        tally[s.showing] = (tally[s.showing] ?? 0) + 1;
        // An edit that took the structure apart leaves nothing to link. Put
        // the file back after a few steps of that.
        lost = s.link === null || (s.link.decoded.length === 0 && s.link.row === null) ? lost + 1 : 0;
        if (lost > 6) { lost = 0; log.push("undo all"); await page.evaluate(() => { while (__qubero.doc.canUndo) __qubero.doc.undo(); __qubero.view.insertMode = false; }); await settle(page, 150); continue; }
        if (s.link === null) continue;
        if (s.link.origin === "stored") {
          const want = s.selection !== null ? [[s.selection.startBit, s.selection.endBit]] : s.cursor < s.length ? [[s.bit, s.bit + 1]] : [];
          assert.deepEqual(s.link.stored, want, `${where}: the stored side of the link is its cursor`);
        } else assert.ok(s.link.stored.length > 0 && s.cursor === Math.floor(s.link.stored[0][0] / 8), `${where}: the cursor is at the pick`);
        if (s.showing.startsWith("table") && s.link.row !== null) { assert.equal(s.row, String(s.link.row), where); linked++; }
        if (s.showing === "picture" && s.link.origin === "stored" && s.link.stored.length > 0) {
          // The zlib header is two bytes, and each row of the picture has one
          // byte in front of its pixels that says how it is filtered.
          let link;
          const at = now.indexOf("IDAT", "latin1") + 4;
          try { link = links(now.subarray(at + 2, at + now.readUInt32BE(at - 8)), at + 2); } catch { continue; }
          const row = 1 + 4 * now.readUInt32BE(16);
          if (at < 4 || link.bytes.length !== row * now.readUInt32BE(20)) continue;
          const px = link.decoded(...s.link.stored[0]).flatMap(([a, b]) => Array.from({ length: b - a }, (_, i) => a + i)).filter((i) => i % row !== 0).map((i) => i - Math.floor(i / row) - 1);
          const filters = Array.from({ length: now.readUInt32BE(20) }, (_, y) => link.bytes[y * row]);
          // PNG has filters 0 to 4. A row an edit gave another has no pixels.
          assert.deepEqual(s.link.decoded, filters.some((f) => f > 4) ? [] : merge(px.map((i) => [i, i + 1])), `${where}: pixels, filters ${filters}`);
          linked++;
        }
        if (isZip && s.showing.startsWith("stream") && s.says === null) {
          const run = await page.evaluate(() => { const c = __qubero.decoded.choice.node; return [c.offset_bits / 8, c.size_bits / 8, c.held?.name ?? null]; });
          let link;
          try { link = links(now.subarray(run[0], run[0] + run[1]), run[0]); } catch { continue; }
          const got = s.link.origin === "stored" ? s.link.decoded : s.link.stored;
          const want = s.link.origin === "stored" ? link.decoded(...s.link.stored[0]) : link.drawn(...s.link.decoded[0]);
          if (s.link.origin === "stored") assert.deepEqual(got, s.head.includes("text") ? want.slice(0, 1) : want, `${where}: decoded`);
          else assert.deepEqual(got, want, `${where}: stored`);
          linked++;
        }
      }
      console.log("  ", file, "seed", seed, JSON.stringify(tally), "links checked", linked);
      assert.ok(linked > steps / 10, "enough links were checked");
      await done(page);
    }
  });
} finally {
  await browser.close();
}
