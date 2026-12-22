// Structures of the hex view shown as their heading line alone, in the real
// page: that the place under the pointer does not move, that the cursor opens
// what it lands in, and that everything else a wheel, a drag and a key did
// before they still do.
//
// Run like the other browser tests, with TEST_URL and PLAYWRIGHT_MODULE, and
// run it twice: as it is, which is without the decoded pane, and with DECODED=1,
// which has the pane open and leaves the view narrower. Every distance is read
// off the document, not off the view's own reckoning.
import assert from "node:assert/strict";
import { crc32 } from "node:zlib";
const { chromium } = await import(process.env.PLAYWRIGHT_MODULE || "playwright");
const url = process.env.TEST_URL || "http://127.0.0.1:17272";
const browser = await chromium.launch({ headless: true });

/** What the checks in the page share. */
const helpers = () => {
  const T = (window.T = {});
  T.wait = (ms) => new Promise((r) => requestAnimationFrame(() => setTimeout(r, ms)));
  T.drawn = (e) => e !== null && e.getClientRects().length > 0;
  T.heads = (v) => [...v.el.querySelectorAll(".hv-heading")].filter(T.drawn);
  T.heading = (v, name) => T.heads(v).find((b) => b._head.name === name) ?? null;
  // A line a row no longer uses is kept, hidden, with what it last said.
  T.cell = (v, off) => [...v.el.querySelectorAll(`.hv-hex [data-off="${off}"]`)].find(T.drawn) ?? null;
  T.box = (v) => v.el.querySelector(".hv-rows").getBoundingClientRect();
  T.shut = (v) => v.shut.map((s) => s.zone.head.name);
  T.wheel = (v, x, y, deltaY, ctrlKey) => {
    const e = new WheelEvent("wheel", { deltaY, clientX: x, clientY: y, ctrlKey, bubbles: true, cancelable: true });
    (document.elementFromPoint(x, y) ?? v.el).dispatchEvent(e);
    return e.defaultPrevented;
  };
  /** The heading or the byte at a point, and the height it is at. */
  T.pick = (v, x, y) => {
    const e = document.elementFromPoint(x, y);
    const h = e?.closest(".hv-heading");
    if (h) return { key: h._head.key, byte: Math.floor(h._head.offsetBits / 8), top: h.getBoundingClientRect().top };
    const c = e?.closest(".hv-hex [data-off]");
    return c ? { key: null, byte: Number(c.dataset.off), top: c.getBoundingClientRect().top } : null;
  };
  /** Where that is now: itself, or the heading of the structure it is in when
   *  that is drawn as its heading alone. A byte of a structure drawn as its
   *  fields is on the row of one of them. */
  T.find = (v, p) => {
    const own = p.key === null ? null : T.heads(v).find((b) => b._head.key === p.key);
    if (own) return own.getBoundingClientRect().top;
    const s = v.shut.find((z) => !z.listed && p.byte >= z.from && p.byte < z.to);
    const e = s ? T.heads(v).find((b) => b._head.key === s.zone.head.key) : T.cell(v, p.byte);
    return e ? e.getBoundingClientRect().top : null;
  };
  /** The height nearest to `y` where a pointer is on a heading or a byte, or
   *  null. A line of values or of chips is neither, and in a narrow view there
   *  are many of them. */
  T.aim = (v, x, y) => {
    const b = T.box(v);
    for (let by = 0; by < b.height; by += 4) for (const at of by === 0 ? [y] : [y - by, y + by]) if (at > b.top && at < b.bottom && T.pick(v, x, at) !== null) return at;
    return null;
  };
  /** Zoom out twice and in twice at several heights on screen and several
   *  places down the file, and say how far what was under the pointer went. */
  T.sweep = async (v) => {
    const out = { steps: 0, held: 0, drift: 0, atFront: 0, missing: 0, changed: 0 };
    const x = Math.round(v.grid.byteLine().querySelector(".hv-hex").getBoundingClientRect().left + 60);
    for (const at of [0, 0.25, 0.5, 0.75, 1]) for (const down of [0.2, 0.5, 0.85]) {
      v.scrollToY(at === 1 ? Infinity : at * v.maxScrollY);
      await T.wait(20);
      const b = T.box(v);
      const y = T.aim(v, x, Math.round(b.top + b.height * down));
      if (y === null) continue;
      const p = T.pick(v, x, y);
      for (const way of [100, 100, -100, -100]) {
        await T.wait(30);
        const was = v.shut.length;
        T.wheel(v, x, y, way, true);
        if (v.shut.length !== was) out.changed++;
        // Straight after the event, and again once late chips have come in.
        for (const ms of [null, 20]) {
          if (ms !== null) await T.wait(ms);
          const top = T.find(v, p);
          out.steps++;
          if (top === null) out.missing++;
          // With the front of the file at the top edge there is nothing above
          // to bring down, and the place can only be higher than it was.
          else if (v.scrollY === 0 && top < p.top - 0.5) out.atFront++;
          else { out.held++; out.drift = Math.max(out.drift, Math.abs(top - p.top)); }
        }
      }
    }
    return out;
  };
  /** Give the view a width of its own, whatever room the page has for it. */
  T.widen = async (v, px) => {
    v.el.style.boxSizing = "border-box";
    v.el.style.width = v.el.style.minWidth = v.el.style.maxWidth = `${px}px`;
    await T.wait(200);
  };
  T.zones = (v) => [...v.zones.parts, ...v.zones.inner];
  T.zone = (v, name) => T.zones(v).find((z) => z.head.name === name);
  /** Every row element on screen is as tall as the ledger has it. */
  T.heights = (v) => {
    const bad = [];
    for (const [i, el] of v.grid.rows.entries()) {
      const n = v.grid.rowNumber(i);
      if (el.offsetHeight > 0 && Math.abs(el.offsetHeight - v.ledger.heightOf(n)) > 0.5) bad.push(`row ${n} is ${el.offsetHeight}px, the ledger has ${v.ledger.heightOf(n)}px`);
    }
    return bad;
  };
  /**
   * Scroll through a structure drawn as its fields and count where each of its
   * bytes is drawn: on the row of a field or on an address row. `none` is the
   * bytes drawn nowhere that the rows do not say they leave out, `both` the
   * ones on a field's row and on an address row too, and `twice` the ones on
   * the rows of two fields, which bit fields that share a byte are.
   */
  T.account = async (v, z) => {
    const plan = v.planFor(z);
    const out = { rows: plan.rows.length, blocks: plan.blocks.length, none: 0, both: 0, twice: 0, left: 0, heights: [], screens: 0 };
    const to = Math.min(z.to, v.doc.lengthBytes);
    const seen = new Map();
    v.scrollToY(Math.max(0, v.anchorY({ byte: z.from, key: z.head.key, y: 0 }) - 50));
    for (let last = -1; out.screens < 200; out.screens++) {
      await T.wait(10);
      if (v.scrollY === last || v.topRow * v.bytesPerRow >= to) break;
      last = v.scrollY;
      const box = T.box(v);
      for (const c of v.el.querySelectorAll(".hv-hex [data-off]")) {
        if (!T.drawn(c)) continue;
        const r = c.getBoundingClientRect();
        if (r.bottom <= box.top || r.top >= box.bottom) continue;
        const off = Number(c.dataset.off);
        if (off < z.from || off >= to) continue;
        const row = c.closest(".hv-frow");
        if (!seen.has(off)) seen.set(off, new Set());
        seen.get(off).add(row ? `f${row.dataset.row}` : "a");
      }
      out.heights.push(...T.heights(v));
      v.scrollToY(v.scrollY + v.viewH - 80);
    }
    const left = new Set();
    for (const u of plan.undrawn(v.doc.lengthBytes)) for (let b = u.from; b < u.to; b++) left.add(b);
    out.left = left.size;
    for (let b = z.from; b < to; b++) {
      const on = seen.get(b) ?? new Set();
      if (on.size === 0 && !left.has(b)) out.none++;
      if (on.has("a") && on.size > 1) out.both++;
      if (on.size - (on.has("a") ? 1 : 0) > 1) out.twice++;
    }
    out.heights = out.heights.slice(0, 3);
    return out;
  };
};

/** A ZIP of stored files of these sizes, named f0, f1 and so on. */
const makeZip = (sizes) => {
  const files = [], entries = [];
  let at = 0;
  for (const [i, n] of sizes.entries()) {
    const name = Buffer.from(`f${i}`), data = Buffer.alloc(n, i + 1);
    const same = Buffer.alloc(26);
    same.writeUInt16LE(20, 0); same.writeUInt32LE(crc32(data), 10); same.writeUInt32LE(n, 14); same.writeUInt32LE(n, 18); same.writeUInt16LE(name.length, 22);
    files.push(Buffer.from("PK\x03\x04", "latin1"), same, name, data);
    const tail = Buffer.alloc(14);
    tail.writeUInt32LE(at, 10);
    entries.push(Buffer.from("PK\x01\x02\x14\x00", "latin1"), same, tail, name);
    at += 30 + name.length + n;
  }
  const directory = Buffer.concat(entries), end = Buffer.alloc(22);
  end.write("PK\x05\x06", "latin1"); end.writeUInt16LE(sizes.length, 8); end.writeUInt16LE(sizes.length, 10); end.writeUInt32LE(directory.length, 12); end.writeUInt32LE(at, 16);
  return Buffer.concat([...files, directory, end]);
};

/** A query that opens bytes made here. */
const made = new Map();
const serve = (name, bytes) => { made.set(name, bytes); return `url=/made/${name}`; };

const open = async (query, viewport = { width: 1440, height: 900 }, touch = false) => {
  const page = await browser.newPage({ viewport, ...(touch ? { hasTouch: true, isMobile: true } : {}) });
  await page.route((u) => u.pathname.startsWith("/made/"), (route) => {
    const bytes = made.get(new URL(route.request().url()).pathname.split("/").pop());
    return bytes === undefined ? route.fulfill({ status: 404 }) : route.fulfill({ status: 200, contentType: "application/octet-stream", body: bytes });
  });
  const errors = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  await page.addInitScript(helpers);
  await page.addInitScript((open) => localStorage.setItem("qubero.decoded.open", open), process.env.DECODED ?? "0");
  await page.goto(`${url}/?${query}`);
  await page.waitForFunction(() => (window.__qubero?.view?.zones.parts.length ?? 0) > 0);
  await page.waitForTimeout(500);
  return { page, errors };
};

const good = (name, r) => {
  console.log(name, JSON.stringify(r));
  assert.equal(r.missing, 0, `${name}: what was under the pointer went off screen`);
  assert.ok(r.changed > 0 && r.held > 0, `${name}: nothing was zoomed`);
  assert.ok(r.drift < 1, `${name}: it moved ${r.drift}px`);
};

try {
  for (const f of ["notes.zip", "notes.sqlite", "hello.exe", "bat.wav"]) {
    const { page, errors } = await open(`url=/samples/${f}`, f === "notes.zip" ? { width: 1440, height: 2400 } : undefined);
    if (f === "notes.zip") {
      // Two files, then their two directory entries, then the end record.
      const lanes = await page.evaluate(() => [...__qubero.view.el.querySelectorAll(".hv-lane-1")].filter(T.drawn).map((e) => e.style.color));
      assert.equal(lanes.length, 5);
      assert.deepEqual([lanes[2], lanes[3]], [lanes[0], lanes[1]], "a directory entry has the lane colour of the file it describes");
      assert.equal(new Set(lanes).size, 3, "and different files have different ones");
      const squares = await page.evaluate(() => T.heads(__qubero.view).filter((h) => h._head.level === 0).map((h) => h.querySelector(".hv-swatch").style.backgroundColor));
      assert.deepEqual(squares, lanes, "the square on a heading has the colour of its lane");
    }
    good(f, await page.evaluate(() => T.sweep(__qubero.view)));
    assert.deepEqual(errors, []);
    await page.close();
  }

  // The same in narrower views: the width the decoded pane leaves in a window
  // of 1440, where a row still has 16 bytes but the row of a field is two
  // lines, and one with room for only 8.
  for (const f of ["notes.zip", "notes.sqlite", "many.zip"]) {
    const { page, errors } = await open(f === "many.zip" ? serve(f, makeZip(Array.from({ length: 3000 }, (_, i) => 5 + ((i * 37) % 400)))) : `url=/samples/${f}`);
    const left = await page.evaluate(() => __qubero.view.widthFor(16));
    if (process.env.DECODED === "1") assert.equal(await page.evaluate(() => __qubero.view.el.clientWidth), left, "the pane leaves the view room for 16 bytes and no more");
    for (const [px, bytes] of [[left, 16], [500, 8]]) {
      const r = await page.evaluate(async (px) => {
        const v = __qubero.view;
        await T.widen(v, px);
        v.levels.clear();
        v.rezone();
        v.render();
        return { ...(await T.sweep(v)), width: v.el.clientWidth, bytes: v.bytesPerRow, two: v.fields.bytesTop > 0 };
      }, px);
      good(`${f}, ${px}px wide`, r);
      assert.deepEqual([r.width, r.bytes, r.two], [px, bytes, true]);
    }
    assert.deepEqual(errors, []);
    await page.close();
  }

  // On the row of a field in two lines, the pointer is on the name or on a
  // byte, and each of them stays where it is.
  {
    const { page, errors } = await open("url=/samples/bat.wav");
    const r = await page.evaluate(async () => {
      const v = __qubero.view;
      await T.widen(v, v.widthFor(16));
      // One with enough of the file above it, so that nothing is stopped by the
      // front of the file.
      const zone = T.zone(v, "fields");
      const out = [];
      for (const on of [".hv-fbytes > [data-off]", ".rp-field"]) {
        v.levels.clear();
        v.changeLevels(null, null, () => v.levels.list(zone));
        v.scrollToY(v.anchorY({ byte: zone.from, key: zone.head.key, y: 0 }) - 100);
        await T.wait(50);
        const box = T.box(v);
        const row = [...v.el.querySelectorAll(".hv-frow")].find((e) => T.drawn(e) && e.getBoundingClientRect().top > box.top + 140 && e.querySelector(".hv-fbytes > [data-off]") !== null);
        const byte = Number(row.querySelector("[data-off]").dataset.off), height = row.offsetHeight;
        const at = row.querySelector(on).getBoundingClientRect();
        const line = on === ".rp-field" ? row.getBoundingClientRect().top : at.top;
        const [x, y] = [Math.round(at.left + 4), Math.round(at.top + at.height / 2)];
        // Out to the address rows, where either is the byte, and in again.
        T.wheel(v, x, y, 100, true);
        await T.wait(30);
        const cell = T.cell(v, byte);
        const shown = cell.closest(".hv-frow") === null;
        const moved = cell.getBoundingClientRect().top - line;
        T.wheel(v, x, y, -100, true);
        await T.wait(30);
        const back = T.cell(v, byte).closest(".hv-frow");
        out.push({ on, byte, height, shown, moved, back: back.querySelector(on).getBoundingClientRect().top - at.top });
      }
      return out;
    });
    console.log("two-line rows", JSON.stringify(r));
    for (const o of r) {
      assert.equal(o.height, 44, "the row is two lines");
      assert.ok(o.shown, `${o.on}: the zoom went to the address rows`);
      assert.ok(Math.abs(o.moved) < 1 && Math.abs(o.back) < 1, `${o.on}: it moved ${o.moved}px, and ${o.back}px after going back`);
    }
    assert.deepEqual(errors, []);
    await page.close();
  }

  // Two files of more than four gigabytes, in a view of their own: one whose
  // structures are 16 bytes to 3 GB with the fields read, and one with no
  // template, five gigabytes long, with headings made up here.
  {
    const { page, errors } = await open("url=/samples/notes.zip");
    const big = await page.evaluate(async () => {
      const { Doc } = await import("/src/doc.ts");
      const { HexView } = await import("/src/hexview.ts");
      const { syntheticFile } = await import("/src/synthetic.ts");
      const GB = 1024 ** 3;
      const head = (name, level, from, size) => ({ key: name, section: 0, level, path: [0], name, offsetBits: from * 8, sizeBits: size * 8, color: "teal" });
      const run = async (doc, sections, width = 1100) => {
        const v = new HexView(doc);
        document.body.replaceChildren(v.el);
        v.el.style.cssText = `height:800px;width:${width}px;flex:none`;
        v.setRightColumn("both");
        v.setSections(sections);
        await T.wait(200);
        const r = await T.sweep(v);
        // Scrolling with the middle of the file closed.
        const rows = [];
        T.wheel(v, 0, 0, 0, false);
        v.changeLevels(null, null, () => v.levels.outAll(v.zones.inner));
        v.scrollToY(0);
        for (let i = 0; i < 40; i++) {
          const b = T.box(v);
          T.wheel(v, b.left + 300, b.top + 300, 120, false);
          await T.wait(5);
          rows.push(v.topRow);
        }
        return { ...r, bytes: doc.lengthBytes, neverBack: rows.every((n, i) => i === 0 || n >= rows[i - 1]), height: v.maxScrollY };
      };
      const sizes = [16, 3 * GB, 1000, 1.5 * GB, 40, 70000];
      let at = 0;
      const table = {};
      for (const [i, n] of sizes.entries()) table[`t${i}`] = { dtype: "U8", shape: [n], data_offsets: [at, (at += n)] };
      let json = JSON.stringify(table);
      while (json.length % 8 !== 0) json += " ";
      const front = new Uint8Array(8 + json.length);
      new DataView(front.buffer).setUint32(0, json.length, true);
      front.set(new TextEncoder().encode(json), 8);
      const tensors = await Doc.open({
        name: "big.safetensors",
        size: front.length + at,
        slice: (from, to) => ({ arrayBuffer: async () => { const b = new Uint8Array(to - from); b.set(front.subarray(from, to)); return b.buffer; } }),
      });
      await tensors.ensureRange(0, front.length);
      tensors.setTemplate("safetensors");
      let off = front.length;
      const inside = sizes.map((n, i) => { const h = head(`t${i}`, 1, off, n); off += n; return h; });
      const tensorHeads = [head("header", 0, 0, front.length), head("tensors", 0, front.length, at), ...inside];
      const first = await run(tensors, tensorHeads);
      const five = await Doc.open(syntheticFile(5 * GB));
      const fiveHeads = [
        head("a", 0, 0, 1000), head("b", 0, 1000, 2 * GB), head("b1", 1, 5000, GB), head("b2", 1, GB + 5000, 300), head("c", 0, 2 * GB + 1000, 3 * GB - 2000),
        head("c1", 1, 2.5 * GB, 700), head("c2", 1, 2.5 * GB + 700, 2 * GB), head("d", 0, 5 * GB - 1000, 1000),
      ];
      const second = await run(five, fiveHeads);
      // The width the decoded pane leaves in a window of 1440.
      return { first, second, "first at 673px": await run(tensors, tensorHeads, 673), "second at 673px": await run(five, fiveHeads, 673) };
    });
    for (const [name, r] of Object.entries(big)) {
      good(`${name} (${r.bytes} bytes)`, r);
      assert.ok(r.neverBack, "a scroll down never goes back up");
    }
    assert.ok(big.first.height < 10000, `closed structures take no rows, but the file is still ${big.first.height}px long`);
    assert.deepEqual(errors, []);
    await page.close();
  }

  // Edits that move the structures, on an archive of files of several sizes.
  {
    const { page, errors } = await open(serve("vary.zip", makeZip([500, 100, 3000, 700])));
    const names = () => page.evaluate(() => ({ shut: T.shut(__qubero.view), cursor: __qubero.view.cursor, drawn: T.cell(__qubero.view, __qubero.view.cursor) !== null, sel: __qubero.view.selectionRange, count: __qubero.view.zones.parts.length }));
    const close = (...n) => page.evaluate((n) => { const v = __qubero.view; v.setCursor(0); v.changeLevels(null, null, () => v.levels.outAll(n.map((i) => v.zones.parts[i]))); v.el.focus(); }, n);
    const open1 = () => page.evaluate(() => { const v = __qubero.view; v.levels.clear(); v.rezone(); v.render(); });
    const settle = () => page.waitForTimeout(700);
    const byteAt = (n) => page.evaluate((n) => __qubero.view.doc.read(n, 1).bytes[0], n);
    const click = async (n) => { const c = await page.evaluate((n) => { const r = T.cell(__qubero.view, n).getBoundingClientRect(); return { x: r.x + 4, y: r.y + 6 }; }, n); await page.mouse.click(c.x, c.y); };
    const size = await page.evaluate(() => __qubero.view.zones.parts[0].to);
    const [, , f2] = await page.evaluate(() => __qubero.view.zones.parts.map((z) => z.head.name.replace(/^\[\d+\] /, "")));

    // The same structure stays closed when the one before it is deleted, both
    // before the file has been read again and after, and when that is undone.
    const only = async (name, count, when) => {
      for (const late of [false, true]) {
        if (late) await settle();
        const s = await names();
        assert.deepEqual(s.shut.map((n) => n.replace(/^\[\d+\] /, "")), [name], `${when}${late ? ", once the file is read again" : ""}`);
        if (late) assert.equal(s.count, count, when);
      }
    };
    await close(2);
    await page.evaluate((n) => __qubero.view.selectRange(0, n * 8), size);
    await page.keyboard.press("Delete");
    await only(f2, 8, "deleting an entry leaves the one that was closed closed");
    await page.keyboard.press("Control+z");
    await only(f2, 9, "and so does undoing it");
    await page.keyboard.press("Control+y");
    await only(f2, 8, "and doing it again");
    await page.keyboard.press("Control+z"); await settle();
    // An insert in front of it, one byte at a time and then taken back.
    await page.evaluate(() => { __qubero.view.setCursor(100); __qubero.view.insertMode = true; });
    await page.keyboard.type("aabbcc"); await only(f2, 9, "typing in front of it");
    for (let i = 0; i < 3; i++) await page.keyboard.press("Backspace");
    await only(f2, 9, "and taking that out");
    await page.evaluate(() => { __qubero.view.insertMode = false; });
    // Deleting the closed one itself, and undoing that.
    await page.evaluate(() => { const v = __qubero.view, z = v.zones.parts[2]; v.setCursor(0); v.setSelection(z.from * 8, z.to * 8); v.render(); });
    await page.keyboard.press("Delete"); await settle();
    assert.deepEqual((await names()).shut, []);
    await page.keyboard.press("Control+z"); await page.evaluate(() => __qubero.view.setCursor(0)); await settle();
    await only(f2, 9, "one deleted while it was closed comes back closed");

    // An undo that brings a closed structure to the cursor opens it, so what is
    // typed next changes a byte that is on screen.
    await close(2);
    await page.evaluate(() => __qubero.view.selectRange(100 * 8, 120 * 8));
    await page.keyboard.press("Delete"); await settle();
    const under = await page.evaluate(() => { const v = __qubero.view, n = v.zones.parts[2].to + 5; v.scrollToY(v.ledger.heightBefore(Math.floor(n / v.bytesPerRow)) - 100); return n; });
    await click(under);
    assert.deepEqual((await names()).shut.length, 1);
    await page.keyboard.press("Control+z");
    let s = await names();
    assert.deepEqual([s.shut, s.drawn], [[], true], "the structure the cursor is now in opens with the undo");
    await settle();
    s = await names();
    assert.deepEqual([s.cursor, s.shut, s.drawn], [under, [], true], "and is open once the file is read again");

    // A key that would change a hidden byte shows it and changes nothing.
    await open1();
    await page.evaluate(() => { const v = __qubero.view; v.setCursor(v.zones.parts[2].from + 100); v.el.focus(); });
    for (const key of ["a", "Delete"]) {
      await page.keyboard.press("-");
      s = await names();
      assert.deepEqual([s.shut.length, s.drawn], [1, false]);
      const was = [await byteAt(s.cursor), await page.evaluate(() => __qubero.view.doc.lengthBytes)];
      await page.keyboard.press(key);
      s = await names();
      assert.deepEqual([s.shut, s.drawn], [[], true], `${key} shows the byte at the cursor`);
      assert.deepEqual([await byteAt(s.cursor), await page.evaluate(() => __qubero.view.doc.lengthBytes)], was, "and does not change it");
    }
    await close(2);
    await page.evaluate(() => { const v = __qubero.view; v.setCursor(v.zones.parts[3].from); });
    const before = await page.evaluate(() => __qubero.view.doc.lengthBytes);
    await page.keyboard.press("Backspace");
    s = await names();
    assert.deepEqual([s.shut, s.drawn, await page.evaluate(() => __qubero.view.doc.lengthBytes)], [[], true, before], "Backspace does not take a byte out of a closed structure");

    // Typing over the first byte of a structure and undoing it keep it closed
    // for when the cursor leaves.
    await close(2);
    await page.evaluate(() => { const v = __qubero.view; v.setCursor(v.zones.parts[2].from); });
    await page.keyboard.type("51"); await page.keyboard.press("Control+z"); await settle();
    await page.evaluate(() => __qubero.view.setCursor(0));
    await only(f2, 9, "a structure whose first byte was typed over and put back");

    // A drag let go over a lane keeps what it selected.
    await open1();
    await page.evaluate(() => { const v = __qubero.view; v.setCursor(0); v.scrollToY(0); });
    const at = await page.evaluate(() => { const v = __qubero.view, r = T.cell(v, 36).getBoundingClientRect(), b = T.box(v); return { x: r.x + 4, y: r.y + 6, lanes: [b.left + 3, b.left + 15] }; });
    for (const x of at.lanes) {
      await page.mouse.move(at.x, at.y); await page.mouse.down();
      await page.mouse.move(x, at.y, { steps: 5 }); await page.mouse.up();
      s = await names();
      assert.deepEqual(s.sel, { startBit: 32 * 8, endBit: 37 * 8 }, "a drag let go over a lane keeps its selection");
    }

    // With Shift held an arrow key takes the selection on from where a drag
    // onto a closed heading left it.
    await close(2);
    const onto = await page.evaluate(() => {
      const v = __qubero.view, z = v.zones.parts[2];
      v.scrollToY(v.ledger.heightBefore(Math.floor(z.from / v.bytesPerRow)) - 200);
      const mid = (e) => { const r = e.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; };
      return { byte: z.from - 20, from: z.from, to: z.to, at: mid(T.cell(v, z.from - 20)), line: mid(T.heading(v, z.head.name)), below: mid(T.cell(v, z.to + 40)) };
    });
    await page.mouse.move(onto.at.x, onto.at.y); await page.mouse.down();
    await page.mouse.move(onto.at.x, onto.line.y, { steps: 4 }); await page.mouse.up();
    await page.keyboard.press("Shift+ArrowRight");
    assert.deepEqual((await names()).sel, { startBit: onto.byte * 8, endBit: (onto.to + 1) * 8 }, "Shift and an arrow key go on from the end of a closed structure");
    await page.mouse.move(onto.below.x, onto.below.y); await page.mouse.down();
    await page.mouse.move(onto.at.x, onto.line.y, { steps: 4 }); await page.mouse.up();
    await page.keyboard.press("Shift+ArrowLeft");
    assert.deepEqual((await names()).sel, { startBit: (onto.from - 1) * 8, endBit: (onto.to + 41) * 8 }, "and from the start of one, after a drag upwards");

    // A drag below the bottom edge never scrolls back up, also where closing
    // structures has left the view past the end of the file.
    await open1();
    const spot = await page.evaluate(async () => {
      const v = __qubero.view;
      v.setCursor(0); v.scrollToY(v.ledger.heightBefore(Math.floor((v.zones.parts[3].to - 40) / v.bytesPerRow)) - 100); await T.wait(50);
      const b = T.box(v);
      v.changeLevels(v.anchorOf({ byte: v.zones.parts[3].to - 40, key: null }), null, () => v.levels.outAll(v.zones.parts.slice(4)));
      await T.wait(50);
      const cells = [...v.el.querySelectorAll(".hv-hex [data-off]")].filter((e) => { const r = e.getBoundingClientRect(); return T.drawn(e) && document.elementFromPoint(r.x + 4, r.y + 6) === e; });
      const r = cells[cells.length >> 1].getBoundingClientRect();
      return { past: v.scrollY - v.maxScrollY, was: v.scrollY, x: r.x + 4, y: r.y + 6, bottom: b.bottom };
    });
    assert.ok(spot.past > 0, "the view is past the end");
    await page.mouse.move(spot.x, spot.y); await page.mouse.down();
    await page.mouse.move(spot.x, spot.bottom + 10, { steps: 3 }); await page.waitForTimeout(200);
    assert.ok(await page.evaluate(() => __qubero.view.scrollY) >= spot.was, "a drag below the view does not scroll back");
    await page.mouse.up();
    assert.deepEqual(errors, []);
    await page.close();
  }

  // The triangle in front of a heading, with a mouse, a finger and the keys.
  for (const touch of [false, true]) {
    const { page, errors } = await open("url=/samples/notes.sqlite", touch ? { width: 375, height: 812 } : undefined, touch);
    const pool = await page.evaluateHandle(() => new Set(__qubero.view.grid.rows));
    /** The triangle of the first heading on screen with room above it. */
    const twist = (n) => page.evaluate((n) => {
      const v = __qubero.view, b = T.box(v);
      const h = n === undefined ? T.heads(v).find((e) => e.getBoundingClientRect().top > b.top + 40) : T.heading(v, n);
      const t = h.querySelector(".hv-twist"), r = t.getBoundingClientRect();
      return { name: h._head.name, x: r.x + r.width / 2, y: r.y + r.height / 2, top: r.top, w: r.width, h: r.height, open: t.getAttribute("aria-expanded"), title: t.title, label: t.getAttribute("aria-label"), text: t.textContent, cursor: v.cursor, shut: T.shut(v) };
    }, n);
    for (const at of [0.2, 0.6]) {
      await page.evaluate((at) => { const v = __qubero.view; v.scrollToY(v.ledger.heightBefore(Math.floor(v.zones.parts[at < 0.5 ? 1 : 3].from / v.bytesPerRow)) - 90); }, at);
      await page.waitForTimeout(80);
      const was = await twist();
      assert.ok(was.w >= 24 && was.h >= 24, `the triangle is ${was.w} by ${was.h}`);
      assert.deepEqual([was.open, was.text, was.title, was.label], ["true", "▾", "Hide bytes (Ctrl + scroll out)", `Bytes of ${was.name}`]);
      for (const [open, text, title] of [["false", "▸", "Show bytes (Ctrl + scroll in)"], ["true", "▾", "Hide bytes (Ctrl + scroll out)"]]) {
        if (touch) await page.touchscreen.tap(was.x, was.y);
        else await page.mouse.click(was.x, was.y);
        await page.waitForTimeout(60);
        const now = await twist(was.name);
        assert.deepEqual([now.open, now.text, now.title, now.shut], [open, text, title, open === "true" ? [] : [was.name]]);
        assert.ok(Math.abs(now.top - was.top) < 0.5, `the triangle moved ${now.top - was.top}px`);
        assert.equal(now.cursor, was.cursor, "and the cursor stays where it was");
      }
    }
    assert.ok(await page.evaluate((p) => [...p].every((r) => r.isConnected), pool), "no row element was taken out");
    assert.equal(await page.locator(".tb-zoomhint").isVisible(), !touch, "the status bar names the shortcut where there is a wheel");
    if (!touch) {
      assert.equal(await page.evaluate(() => document.activeElement === __qubero.view.el), true, "after a click the keys are the view's");
      // By the keys, with the focus on it as on any button.
      const { name } = await twist();
      const byteBefore = await page.evaluate(() => __qubero.view.doc.editCount);
      for (const [key, open] of [["Enter", "false"], ["Space", "true"], ["Space", "false"], ["Enter", "true"]]) {
        await page.evaluate((n) => T.heading(__qubero.view, n).querySelector(".hv-twist").focus(), name);
        await page.keyboard.press(key);
        assert.equal((await twist(name)).open, open, `${key} turns it`);
      }
      assert.equal(await page.evaluate(() => __qubero.view.doc.editCount), byteBefore, "and types nothing");
      // The rest of the line goes to the structure, as before.
      await page.evaluate((n) => T.heading(__qubero.view, n).querySelector(".hv-heading-go").click(), name);
      assert.equal(await page.evaluate((n) => __qubero.view.cursor === __qubero.view.zones.parts.concat(__qubero.view.zones.inner).find((z) => z.head.name === n).from, name), true);
      // A drag that ends on the triangle selects, and does not press it.
      const t = await twist(name);
      const c = await page.evaluate((y) => { const v = __qubero.view, e = [...v.el.querySelectorAll(".hv-hex [data-off]")].filter(T.drawn).find((e) => e.getBoundingClientRect().top > y + 60); const r = e.getBoundingClientRect(); return { x: r.x + 4, y: r.y + 6 }; }, t.y);
      await page.mouse.move(c.x, c.y); await page.mouse.down(); await page.mouse.move(t.x, t.y, { steps: 5 }); await page.mouse.up();
      assert.deepEqual([(await twist(name)).open, await page.evaluate(() => __qubero.view.selectionRange !== null)], ["true", true], "a drag let go over it keeps its selection");
      await page.getByRole("button", { name: "Listing", exact: true }).first().click();
      assert.equal(await page.locator(".tb-zoomhint").isVisible(), false, "only with the bytes on screen");
    }
    assert.deepEqual(errors, []);
    await page.close();
  }

  // An archive of many more files than the listing names. Every one of them has
  // its heading, and its lane in one colour wherever the file is mentioned.
  {
    const N = 6000;
    const bytes = makeZip(Array.from({ length: N }, (_, i) => 5 + ((i * 37) % 400)));
    const many = serve("many.zip", bytes);
    const { page, errors } = await open(many);
    /** The records on screen as the first byte, the file, and the colour of the
     *  lane and of the square. The names are f0, f1 and so on. */
    const records = () => page.evaluate(() => {
      const v = __qubero.view, b = T.box(v);
      const on = (e) => { const r = e.getBoundingClientRect(); return r.bottom > b.top + v.band + 1 && r.top < b.bottom - 1; };
      const lanes = new Map([...v.el.querySelectorAll(".hv-lane-2")].filter(T.drawn).map((e) => [e._spot.zone.head.key, e.style.color]));
      const cells = [...v.el.querySelectorAll(".hv-hex [data-off]")].filter((e) => T.drawn(e) && on(e)).map((e) => Number(e.dataset.off));
      // Every signature among the bytes on screen starts a record.
      const heads = new Map(T.heads(v).map((h) => [h._head.offsetBits / 8, h]));
      const missing = cells.filter((o) => { const [p, k, c, d] = v.doc.read(o, 4).bytes; return p === 0x50 && k === 0x4b && ((c === 3 && d === 4) || (c === 1 && d === 2)) && !heads.has(o); });
      // The column beside the bytes names each file, under that file's heading.
      const files = T.heads(v).filter((h) => h._head.level === 1).map((h) => ({ y: h.getBoundingClientRect().top, name: h._head.name })).sort((p, q) => p.y - q.y);
      const astray = [...v.el.querySelectorAll(".hv-val")].filter((e) => T.drawn(e) && on(e)).flatMap((e) => {
        const says = /^f\d+/.exec(e.textContent)?.[0], over = files.filter((h) => h.y <= e.getBoundingClientRect().top).at(-1)?.name;
        return says === undefined || over === undefined || over.endsWith(` ${says}`) ? [] : [[says, over]];
      });
      return { missing, astray, all: T.heads(v).filter((h) => h._head.level === 1 && on(h)).map((h) => ({ at: h._head.offsetBits / 8, name: h._head.name, square: h.querySelector(".hv-swatch").style.backgroundColor, lane: lanes.get(h._head.key) })) };
    });
    const colour = new Map();
    let seen = 0;
    const dirAt = bytes.readUInt32LE(bytes.length - 6) / bytes.length;
    const places = Array.from({ length: 12 }, (_, i) => i / 12);
    for (const at of [0, 0.1, 0.37, 0.52, 0.8, ...places.map((x) => dirAt + (1 - dirAt) * x), 0.37, 0.1, 0]) {
      await page.evaluate((b) => { const v = __qubero.view; v.scrollTo(Math.floor((b * v.doc.lengthBytes) / v.bytesPerRow)); }, at); await page.waitForTimeout(40);
      const r = await records();
      assert.deepEqual(r.missing, [], `at ${at} every record on screen has a heading`);
      assert.deepEqual(r.astray, [], `at ${at} what names a file is under its heading`);
      for (const [i, h] of r.all.entries()) {
        const file = /f\d+$/.exec(h.name)?.[0];
        if (file === undefined) continue;
        seen++;
        assert.equal(h.square, h.lane, h.name);
        if (colour.has(file)) assert.equal(h.lane, colour.get(file), `${file} has one colour wherever it is`);
        colour.set(file, h.lane);
        const next = r.all[i + 1];
        if (next !== undefined && /f\d+$/.test(next.name)) assert.notEqual(next.lane, h.lane, "neighbours differ");
      }
    }
    assert.ok(seen > 60, `${seen} records`);
    // The directory entry of a file seen in the body, on purpose.
    const pair = await page.evaluate(async () => {
      const v = __qubero.view, d = v.doc, out = [];
      for (const i of [3, 2500, 5999]) {
        const two = [];
        for (const k of [i, 6000 + i]) {
          const n = d.templateNode([0, k]).node;
          v.setCursor(n.offset_bits / 8); await T.wait(20);
          const h = T.heads(v).find((e) => e._head.key === `h:0.${k}`);
          two.push([h._head.name.replace(/^.* /, ""), h.querySelector(".hv-swatch").style.backgroundColor]);
        }
        out.push(two);
      }
      return out;
    });
    for (const [body, entry] of pair) assert.deepEqual(entry, body, "a directory entry has the colour of its file");
    assert.ok(await page.evaluate(() => __qubero.view.listed.length) <= 201, "the listing still names the first two hundred");

    // A structure closed far away is closed when the view comes back to it, and
    // after an edit in front of it.
    const far = await page.evaluate(async () => {
      const v = __qubero.view; const n = v.doc.templateNode([0, 1000]).node;
      v.setCursor(0); v.scrollTo(Math.floor(n.offset_bits / 8 / v.bytesPerRow) - 5); await T.wait(30);
      const h = T.heads(v).find((e) => e._head.key === "h:0.1000"); h.querySelector(".hv-twist").click();
      const first = v.shut.length;
      for (let i = 1; i < 60; i++) { v.scrollTo(Math.floor((v.totalRows * i) / 60)); await T.wait(5); }
      const kept = v.records.size;
      const back = async (from) => { v.scrollTo(Math.floor(from / v.bytesPerRow) - 5); await T.wait(30); return v.shut.map((s) => [s.zone.head.name, s.from]); };
      const again = await back(n.offset_bits / 8);
      v.setCursor(40); v.insertMode = true;
      return { first, kept, again, at: n.offset_bits / 8 };
    });
    assert.deepEqual([far.first, far.again], [1, [["[1000] f1000", far.at]]]);
    assert.ok(far.kept <= 4096, `${far.kept} records are kept`);
    await page.evaluate(() => __qubero.view.el.focus());
    await page.keyboard.type("aabb"); await page.waitForTimeout(700);
    await page.evaluate(() => { __qubero.view.insertMode = false; });
    const after = await page.evaluate(async (at) => { const v = __qubero.view; v.setCursor(0); v.scrollTo(Math.floor(at / v.bytesPerRow) - 5); await T.wait(60); return v.shut.map((s) => s.from); }, far.at + 2);
    assert.deepEqual(after, [far.at + 2], "it moves with an insert in front of it");
    assert.deepEqual(errors, []);
    await page.close();

    // A finger dragged from places the view has just jumped to, up into records
    // not read before: what is on screen moves exactly as far as the finger.
    const phone = await open(many, { width: 390, height: 844 }, true);
    // Without the field column, whose chips can turn out taller than reckoned on
    // a row that comes in at the top. That is so with or without headings.
    await phone.page.evaluate(() => __qubero.view.setRightColumn("text"));
    const cdp = await phone.page.context().newCDPSession(phone.page);
    const touch = (type, x, y) => cdp.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x, y }] });
    const tops = () => phone.page.evaluate(() => { const v = __qubero.view, b = T.box(v); return Object.fromEntries([...v.el.querySelectorAll(".hv-hex [data-off]")].filter((e) => T.drawn(e) && Number(e.dataset.off) % 8 === 0).map((e) => [e.dataset.off, e.getBoundingClientRect().top]).filter(([, y]) => y > b.top && y < b.bottom)); });
    const box = await phone.page.evaluate(() => { const b = T.box(__qubero.view); return { x: b.left + 120, top: b.top + 60, bottom: b.bottom - 20 }; });
    /** Drag a finger up and down the view at several places in the file. How
     *  many steps there were, the furthest any byte on screen was from where
     *  the finger put it, and how many rows of fields were taken out of the
     *  page while the finger was down. */
    const drags = async () => {
      let steps = 0, worst = 0, detached = 0;
      for (const at of [0, 0.3, 0.6, 0.85, 0.95]) for (const way of [1, -1]) {
        await phone.page.evaluate((at) => { const v = __qubero.view; v.scrollToY(at * v.maxScrollY); }, at + (way > 0 ? 0.01 : 0));
        for (let sweep = 0; sweep < 3; sweep++) {
          let y = way > 0 ? box.top : box.bottom;
          await touch("touchStart", box.x, y); await touch("touchMove", box.x, (y += way * 12));
          await phone.page.evaluate(() => { window.__held = new Set(); });
          let was = await tops();
          while (way > 0 ? y + 40 < box.bottom : y - 40 > box.top) {
            y += way * 40;
            await touch("touchMove", box.x, y);
            const now = await tops();
            const moved = Object.keys(now).filter((k) => k in was).map((k) => now[k] - was[k]);
            if (moved.length > 0) { steps++; worst = Math.max(worst, ...moved.map((m) => Math.abs(m - way * 40))); }
            was = now;
            await phone.page.evaluate(() => { for (const r of __qubero.view.el.querySelectorAll(".hv-frow")) window.__held.add(r); });
          }
          detached += await phone.page.evaluate(() => [...window.__held].filter((r) => !r.isConnected).length);
          // Held still before it is lifted, so that nothing glides on.
          await phone.page.waitForTimeout(100); await touch("touchEnd");
        }
      }
      return { steps, worst, detached };
    };
    const { steps, worst } = await drags();
    console.log("many files", JSON.stringify({ seen, colours: new Set(colour.values()).size, kept: far.kept, steps, worst }));
    assert.ok(steps > 60 && worst <= 1, `${steps} steps, out by up to ${worst}px`);
    // The same with every file drawn as its fields. The rows of a file are
    // read as the view comes to it, and no row is taken out of the page while
    // the finger is down.
    const listed = await phone.page.evaluate(async () => {
      const v = __qubero.view, part = v.zones.parts[0];
      v.scrollToY(0);
      v.changeLevels(null, null, () => v.levels.step(-1, part, [part], v.zones.insideOf(part), true));
      await T.wait(60);
      return { level: v.levels.of(v.zones.inner[0]), rows: [...v.el.querySelectorAll(".hv-frow")].filter(T.drawn).length };
    });
    assert.ok(listed.level === 2 && listed.rows > 5, JSON.stringify(listed));
    const fields = await drags();
    await phone.page.waitForTimeout(100);
    const left = await phone.page.evaluate(() => ({ stale: __qubero.view.el.querySelectorAll(".hv-fields > [hidden]").length, rows: [...__qubero.view.el.querySelectorAll(".hv-frow")].filter(T.drawn).length, plans: __qubero.view.fields.size, heights: T.heights(__qubero.view) }));
    console.log("many files as fields", JSON.stringify({ ...fields, ...left }));
    assert.ok(fields.steps > 60 && fields.worst <= 1, `as fields: ${fields.steps} steps, out by up to ${fields.worst}px`);
    assert.equal(fields.detached, 0, "no row of a field was taken out of the page under the finger");
    assert.deepEqual([left.stale, left.heights], [0, []], "and the rows left in for the finger are gone once it is up");
    assert.ok(left.rows > 5 && left.plans <= 512);
    assert.deepEqual(phone.errors, []);
    await phone.page.close();
  }

  // The lane of the part that holds the files of that archive: one notch out
  // is every file as its heading, the next the part. In is the same steps
  // back, and one more shows the files as their fields. The files that have
  // not been read are at the level the lane gave the part.
  //
  // How long a notch takes is the best of up to eight times, since another
  // program can hold any one of them up. Each time is in a page opened anew, so
  // that a notch is timed with nothing read for it before. One time is enough
  // where no notch was slow.
  const many = serve("many.zip", makeZip(Array.from({ length: 6000 }, (_, i) => 5 + ((i * 37) % 400)))), best = [];
  for (let round = 0; round === 0 || (round < 8 && best.some((ms) => ms > 100)); round++) {
    const { page, errors } = await open(many);
    const where = await page.evaluate(() => { const v = __qubero.view, b = T.box(v); v.scrollToY(40000); return { x: Math.round(v.grid.byteLine().querySelector(".hv-hex").getBoundingClientRect().left + 60), y: Math.round(b.top + b.height / 2), lane: b.left + 15 }; });
    await page.waitForTimeout(100);
    /** One notch on the lane, and how far the byte beside the pointer moved. */
    const notch = (way) => page.evaluate(async ({ w, way }) => {
      const v = __qubero.view, p = T.pick(v, w.x, w.y);
      const t = performance.now();
      T.wheel(v, w.lane, w.y, way * 120, false);
      const ms = performance.now() - t;
      await T.wait(60);
      const top = p === null ? null : T.find(v, p), inner = v.zones.inner;
      const count = (l) => inner.filter((z) => v.levels.of(z) === l).length;
      const on = (e) => T.drawn(e) && e.getBoundingClientRect().bottom > T.box(v).top && e.getBoundingClientRect().top < T.box(v).bottom;
      return { ms, moved: top === null ? null : top - p.top, part: v.levels.of(v.zones.parts[0]), levels: [count(0), count(1), count(2)], known: inner.length, heads: T.heads(v).filter((h) => h._head.level === 1 && on(h)).length, open: T.heads(v).filter((h) => h._head.level === 1 && on(h) && h.querySelector(".hv-twist").getAttribute("aria-expanded") === "true").length, frows: [...v.el.querySelectorAll(".hv-frow")].filter(on).length, plans: v.fields.size, heights: T.heights(v), any: v.levels.any };
    }, { w: where, way });
    let steps = 0;
    const step = async (way) => { const r = await notch(way); best[steps] = Math.min(best[steps] ?? Infinity, r.ms); steps++; assert.deepEqual(r.heights, []); return r; };
    let r = await step(1);
    assert.deepEqual([r.part, r.levels[1], r.levels[2], r.open], [1, 0, 0, 0], "one notch out: every file is its heading alone");
    assert.ok(r.heads > 20 && r.moved !== null && Math.abs(r.moved) < 1, `${r.heads} files on screen, and the one beside the pointer moved ${r.moved}px`);
    // Files further down, read as the view comes to them, are headings too.
    const further = await page.evaluate(async () => {
      const v = __qubero.view, was = v.zones.inner.length;
      for (let i = 0; i < 6; i++) { v.scrollToY(v.scrollY + 4 * v.viewH); await T.wait(60); }
      const on = T.heads(v).filter((h) => h._head.level === 1);
      return { more: v.zones.inner.length - was, heads: on.length, open: on.filter((h) => h.querySelector(".hv-twist").getAttribute("aria-expanded") === "true").length, bytes: v.zones.inner.filter((z) => v.levels.of(z) !== 0).length, heights: T.heights(v) };
    });
    assert.ok(further.more > 0 && further.heads > 20, `${further.more} more files were read`);
    assert.deepEqual([further.open, further.bytes, further.heights], [0, 0, []], "the files read later are headings as well");
    r = await step(1);
    assert.deepEqual([r.part, r.heads], [0, 0], "the next notch out: the part is its heading alone");
    r = await step(1);
    assert.equal(r.part, 0, "and there is no further out");
    r = await step(-1);
    assert.deepEqual([r.part, r.levels[1], r.levels[2]], [1, 0, 0], "in: the part shows its files, as headings");
    r = await step(-1);
    assert.deepEqual([r.levels[0], r.levels[2], r.any, r.frows], [0, 0, false, 0], "in: every file shows its bytes, and nothing is kept about any of them");
    r = await step(-1);
    assert.deepEqual([r.levels[0], r.levels[1]], [0, 0], "in: every file is set to its fields");
    assert.ok(r.frows > 10 && r.plans > 0 && r.plans <= 512, `${r.frows} rows of fields on screen, and the rows of ${r.plans} files are known`);
    assert.ok(r.moved !== null && Math.abs(r.moved) < 1, `the byte beside the pointer moved ${r.moved}px`);
    // Files far from here have their rows when the view comes to them.
    const far = await page.evaluate(async () => {
      const v = __qubero.view;
      v.scrollToY(v.maxScrollY * 0.3);
      await T.wait(120);
      const z = v.zones.chainAt(v.topRow * v.bytesPerRow + 64).at(0);
      const on = (e) => T.drawn(e) && e.getBoundingClientRect().bottom > T.box(v).top && e.getBoundingClientRect().top < T.box(v).bottom;
      return { frows: [...v.el.querySelectorAll(".hv-frow")].filter(on).length, rowPx: v.fields.rowPx, plans: v.fields.size, level: z === undefined ? null : v.levels.of(z), heights: T.heights(v) };
    });
    // Ten rows of one line, or five of two.
    assert.ok(far.frows * far.rowPx > 220 && far.plans <= 512 && far.level === 2, JSON.stringify(far));
    assert.deepEqual(far.heights, []);
    r = await step(1);
    assert.deepEqual([r.levels[0], r.levels[2], r.any, r.frows], [0, 0, false, 0], "out of Fields is every file as its bytes");
    assert.deepEqual(errors, []);
    await page.close();
  }
  console.log("notches", JSON.stringify(best.map(Math.round)));
  assert.deepEqual(best.filter((ms) => ms > 100), [], "a notch on the lane takes under 100 ms");

  // Structures drawn as one row per field. Every byte of one is drawn once, on
  // the row of a field or on an address row, and every row is as tall as the
  // ledger has it.
  for (const [f, most] of [["tiny.png", 0], ["notes.zip", 0], ["hello.exe", 0], ["notes.sqlite", 0], ["bat.wav", 0], ["ember-dark.json", 4]]) {
    const { page, errors } = await open(`url=/samples/${f}`);
    const names = await page.evaluate(() => { const v = __qubero.view; return T.zones(v).filter((z) => v.canList(z)).slice(0, 8).map((z) => z.head.key); });
    assert.ok(names.length > 0, `${f} has a structure with fields`);
    let rows = 0;
    for (const key of names) {
      const r = await page.evaluate(async (key) => {
        const v = __qubero.view, z = T.zones(v).find((x) => x.head.key === key);
        const before = { shut: v.shut.length };
        v.changeLevels(null, null, () => v.levels.list(z));
        await T.wait(30);
        if (!v.levels.isListed(z)) return null;
        const r = await T.account(v, z);
        // Back at Bytes the view is as it was.
        v.changeLevels(null, null, () => v.levels.list(z));
        await T.wait(20);
        return { ...r, back: v.shut.length === before.shut && !v.levels.any && T.heights(v).length === 0 };
      }, key);
      if (r === null) continue;
      rows += r.rows;
      assert.deepEqual([r.none, r.both, r.heights, r.back], [0, 0, [], true], `${f} ${key}: ${JSON.stringify(r)}`);
      assert.ok(r.left <= most, `${f} ${key}: ${r.left} bytes are on no row`);
    }
    assert.ok(rows > 0, `${f}: no structure was drawn as its fields`);
    assert.deepEqual(errors, []);
    await page.close();
  }

  // The cursor, the selection and typing, in a structure drawn as its fields.
  {
    const { page, errors } = await open("url=/samples/notes.zip");
    const st = () => page.evaluate(() => {
      const v = __qubero.view, z = v.zones.inner[0];
      const cur = [...v.el.querySelectorAll(".hv-hex .hv-cur")].filter(T.drawn);
      return { cursor: v.cursor, sel: v.selectionRange, listed: z !== undefined && v.levels.isListed(z), inView: v.cursorInView(), on: cur.map((c) => [Number(c.dataset.off), c.closest(".hv-frow") !== null]), marked: [...v.el.querySelectorAll(".hv-frow-cur")].filter(T.drawn).length, length: v.doc.lengthBytes, bytes: [...v.doc.read(0, 16).bytes] };
    });
    const at = (sel) => page.evaluate((sel) => { const r = [...__qubero.view.el.querySelectorAll(sel)].find(T.drawn).getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; }, sel);
    const press = async (key) => { await page.keyboard.press(key); return st(); };
    // The button on the heading switches it, and says which it is showing.
    const button = () => page.evaluate(() => { const b = T.heading(__qubero.view, "local_header").querySelector(".hv-heading-list"), r = b.getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2, w: r.width, h: r.height, pressed: b.getAttribute("aria-pressed"), text: b.textContent, title: b.title, label: b.getAttribute("aria-label"), top: T.heading(__qubero.view, "local_header").getBoundingClientRect().top }; });
    let b = await button();
    assert.deepEqual([b.pressed, b.text, b.title, b.label], ["false", "Fields", "Show one row per field (Ctrl + scroll in)", "Fields of local_header"]);
    assert.ok(b.w >= 24 && b.h >= 24, `the button is ${b.w} by ${b.h}`);
    assert.equal(await page.evaluate(() => T.heading(__qubero.view, "[0] readme.txt").querySelector(".hv-heading-list").hidden), true, "a part that only holds other structures has no button");
    await page.mouse.click(b.x, b.y);
    await page.waitForTimeout(60);
    const pressed = await button();
    assert.deepEqual([pressed.pressed, pressed.title, pressed.top, (await st()).listed], ["true", "Show rows of bytes (Ctrl + scroll out)", b.top, true]);
    assert.equal(await page.evaluate(() => T.heading(__qubero.view, "local_header").querySelector(".hv-twist").title), "Hide fields");
    // By the keys.
    await page.evaluate(() => T.heading(__qubero.view, "local_header").querySelector(".hv-heading-list").focus());
    await page.keyboard.press("Enter");
    assert.equal((await st()).listed, false, "Enter on the button goes back to bytes");
    await page.keyboard.press("Space");
    assert.equal((await st()).listed, true);
    await page.evaluate(() => __qubero.view.el.focus());

    // A click on a byte of a row puts the cursor on it, there and nowhere else.
    let p = await at('.hv-frow [data-off="10"]');
    await page.mouse.click(p.x, p.y);
    let s = await st();
    assert.deepEqual([s.cursor, s.on, s.marked, s.listed], [10, [[10, true]], 1, true], "the cursor is on the byte of the field's row");
    // The arrows go through the bytes: along a row, and to the row above or
    // below.
    assert.deepEqual([(await press("ArrowRight")).cursor, (await press("ArrowRight")).cursor, (await press("ArrowDown")).cursor, (await press("ArrowUp")).cursor, (await press("ArrowLeft")).cursor], [11, 12, 14, 12, 11]);
    assert.deepEqual([(await press("End")).cursor, (await press("Home")).cursor], [11, 10], "Home and End are the ends of the field's bytes");
    s = await press("Shift+ArrowRight");
    assert.deepEqual([s.cursor, s.sel], [11, { startBit: 80, endBit: 88 }]);
    s = await press("Shift+ArrowDown");
    assert.deepEqual([s.sel.startBit, s.listed, s.inView], [80, true, true]);
    assert.ok(s.sel.endBit > 88);
    await page.keyboard.press("Escape");
    // A click on the name of a field goes to its first byte.
    await page.evaluate(() => [...__qubero.view.el.querySelectorAll(".hv-frow")].find((r) => T.drawn(r) && r.textContent.includes("crc32")).querySelector(".rp-item").dispatchEvent(new MouseEvent("click", { bubbles: true })));
    assert.equal((await st()).cursor, 14);
    // Typing changes the byte under the cursor, which is on screen, and undo
    // and redo leave the structure as its fields.
    await page.keyboard.press("a"); await page.keyboard.press("b");
    s = await st();
    assert.deepEqual([s.bytes[14], s.cursor, s.listed, s.on], [0xab, 15, true, [[15, true]]]);
    assert.equal(await page.evaluate(() => T.cell(__qubero.view, 14).textContent), "ab", "the row shows the byte as typed");
    s = await press("Control+z");
    assert.deepEqual([s.bytes[14], s.listed], [0xe9, true]);
    s = await press("Control+y");
    assert.deepEqual([s.bytes[14], s.listed], [0xab, true]);
    await press("Control+z");
    // Right through the structure and out of its end, then back to its front.
    await page.evaluate(() => __qubero.view.setCursor(0));
    for (let i = 1; i <= 44; i++) {
      s = await press("ArrowRight");
      assert.deepEqual([s.cursor, s.inView, s.on.length], [i, true, 1], `ArrowRight to byte ${i}`);
      assert.equal(s.on[0][1], i < 40, `byte ${i} is on ${i < 40 ? "the row of a field" : "an address row"}`);
    }
    for (let i = 43; i >= 0; i--) {
      s = await press("ArrowLeft");
      assert.deepEqual([s.cursor, s.inView, s.on.length, s.listed], [i, true, 1, true], `ArrowLeft to byte ${i}`);
    }
    // Down the rows and out of the last one, and back up to the first.
    const down = [];
    for (let i = 0; i < 16; i++) down.push((await press("ArrowDown")).cursor);
    assert.deepEqual(down.slice(0, 12), [4, 6, 8, 10, 12, 14, 18, 22, 26, 28, 30, 40], "ArrowDown is the first byte of the next field, then the bytes after the structure");
    const up = [];
    for (let i = 0; i < 16; i++) up.push((await press("ArrowUp")).cursor);
    assert.equal(up.at(-1), 0);
    assert.deepEqual(up.slice(-11), [30, 28, 26, 22, 18, 14, 12, 10, 8, 6, 4, 0].slice(1));
    // A drag from the row of a field to an address row of the next structure.
    const from = await at('.hv-frow [data-off="4"]'), to = await at('.hv-row .hv-hex [data-off="50"]');
    await page.mouse.move(from.x, from.y); await page.mouse.down(); await page.mouse.move(to.x, to.y, { steps: 6 }); await page.mouse.up();
    s = await st();
    assert.deepEqual([s.sel, s.listed], [{ startBit: 32, endBit: 408 }, true], "a drag selects across fields and bytes");
    assert.ok(await page.evaluate(() => [...__qubero.view.el.querySelectorAll(".hv-frow .hv-sel")].filter(T.drawn).length) >= 26, "and the bytes on the rows of fields are shown selected");
    await page.keyboard.press("Escape");
    // A delete that breaks the archive takes its headings away. Undo brings
    // them back, with the structure as its fields.
    await page.evaluate(() => __qubero.view.setCursor(6));
    s = await press("Delete");
    assert.equal(s.length, 346);
    s = await press("Control+z");
    await page.waitForTimeout(400);
    s = await st();
    assert.deepEqual([s.length, s.listed, s.on], [347, true, [[6, true]]], "undo of a delete");
    assert.deepEqual(await page.evaluate(async () => { const v = __qubero.view, r = await T.account(v, v.zones.inner[0]); return [r.rows, r.none, r.both, r.heights]; }), [13, 0, 0, []]);
    // Insert mode puts a byte in front of the cursor, and undo takes it out.
    await page.evaluate(() => { __qubero.view.scrollToY(0); __qubero.view.setCursor(6); });
    await page.keyboard.press("Insert");
    await page.keyboard.press("f"); await page.keyboard.press("f");
    s = await st();
    assert.deepEqual([s.length, s.bytes[6]], [348, 0xff]);
    await press("Control+z");
    await page.keyboard.press("Insert");
    await page.waitForTimeout(400);
    s = await st();
    assert.deepEqual([s.length, s.listed, s.inView], [347, true, true], "undo of an insert");
    // + and - step the structure with the cursor in it through the levels.
    const level = () => page.evaluate(() => { const v = __qubero.view; return v.levels.of(v.zones.inner[0]); });
    const seen = [await level()];
    for (const key of ["-", "-", "-", "+", "+", "+", "+"]) { await page.keyboard.press(key); seen.push(await level()); }
    assert.deepEqual(seen, [2, 1, 0, 0, 0, 1, 2, 2], "- goes from fields to bytes to the heading, and + back");
    // Rows of 8 bytes: the rows are worked out again for the width.
    await page.evaluate(() => { __qubero.view.el.style.cssText = "width:520px;flex:none"; });
    await page.waitForFunction(() => __qubero.view.bytesPerRow < 16);
    await page.waitForTimeout(300);
    const narrow = await page.evaluate(async () => { const v = __qubero.view, z = v.zones.inner[0]; return { bpr: v.bytesPerRow, listed: v.levels.isListed(z), r: await T.account(v, z) }; });
    assert.ok(narrow.bpr < 16 && narrow.listed, `rows of ${narrow.bpr} bytes`);
    assert.deepEqual([narrow.r.none, narrow.r.both, narrow.r.heights], [0, 0, []], JSON.stringify(narrow.r));
    // Another template: the rows of the old one are gone.
    await page.evaluate(() => { __qubero.view.el.style.cssText = ""; });
    await page.waitForTimeout(200);
    await page.evaluate(() => { __qubero.view.doc.setTemplate(null); });
    await page.waitForTimeout(300);
    assert.deepEqual(await page.evaluate(() => [__qubero.view.el.querySelectorAll(".hv-frow").length === 0 || [...__qubero.view.el.querySelectorAll(".hv-frow")].every((r) => !T.drawn(r)), T.heights(__qubero.view)]), [true, []], "with no template there are no rows of fields");
    assert.deepEqual(errors, []);
    await page.close();
  }

  // The fold markers and the row that draws more of a long list, pressed in
  // the rows of fields: the row pressed stays where it is, and the bytes are
  // all still drawn once.
  {
    const { page, errors } = await open("url=/samples/bat.wav");
    const press = (name, pick) => page.evaluate(async ({ name, pick }) => {
      const v = __qubero.view, z = T.zone(v, name);
      if (!v.levels.isListed(z)) { v.changeLevels(null, null, () => v.levels.list(z)); await T.wait(40); }
      const rows = v.planFor(z).rows;
      const index = pick === "more" ? rows.findIndex((r) => r.item.kind === "more") : rows.findIndex((r) => r.item.kind === "row" && r.item.open && r.level > 0 || (r.item.kind === "row" && r.item.open));
      if (index < 0) return null;
      // Bring the row on screen, then press it as a mouse does.
      v.scrollToY(Math.max(0, v.anchorY({ byte: z.from, key: z.head.key, y: 0 }) + index * v.fields.rowPx - 300));
      await T.wait(60);
      const el = [...v.el.querySelectorAll(".hv-frow")].find((r) => T.drawn(r) && Number(r.dataset.row) === index);
      const target = pick === "more" ? el.querySelector(".rp-item") : el.querySelector(".rp-twist");
      const top = el.getBoundingClientRect().top, text = el.querySelector(".rp-item").textContent.slice(0, 30);
      target.dispatchEvent(new MouseEvent("click", { bubbles: true }));
      await T.wait(60);
      const now = [...v.el.querySelectorAll(".hv-frow")].find((r) => T.drawn(r) && Number(r.dataset.row) === index);
      const moved = now.getBoundingClientRect().top - top;
      const r = await T.account(v, z);
      return { index, text, was: rows.length, rows: r.rows, moved, none: r.none, both: r.both, heights: r.heights, listed: v.levels.isListed(z) };
    }, { name, pick });
    let r = await press("samples", "more");
    assert.ok(r !== null && r.rows === r.was + 200, `the row for more draws 200 more: ${JSON.stringify(r)}`);
    assert.deepEqual([r.moved, r.none, r.both, r.heights, r.listed], [0, 0, 0, [], true]);
    r = await press("fields", "fold");
    assert.ok(r !== null && r.rows < r.was, `shutting ${r?.text} takes its rows away: ${JSON.stringify(r)}`);
    assert.deepEqual([r.moved, r.none, r.both, r.heights, r.listed], [0, 0, 0, [], true]);
    assert.deepEqual(errors, []);
    await page.close();
  }

  // An edit in front of a structure drawn as its fields moves it, and it is
  // still drawn as its fields: at once, when the file has been read again,
  // and after undo and redo.
  {
    const { page, errors } = await open(serve("vary2.zip", makeZip([500, 100, 3000, 700])));
    const which = await page.evaluate(async () => {
      const v = __qubero.view;
      const z = T.zones(v).find((x) => x.from > 600 && v.canList(x));
      v.changeLevels(null, null, () => v.levels.list(z));
      await T.wait(40);
      return { name: z.head.name, from: z.from, listed: v.levels.isListed(z) };
    });
    assert.ok(which.listed, JSON.stringify(which));
    const now = () => page.evaluate(async (w) => {
      const v = __qubero.view;
      const z = T.zones(v).find((x) => x.head.name === w.name && v.levels.of(x) === 2);
      if (z === undefined) return { from: null };
      // Its rows are read when the view is near it.
      v.scrollToY(Math.max(0, v.anchorY({ byte: z.from, key: z.head.key, y: 0 }) - 100));
      await T.wait(60);
      const r = v.planFor(z) !== null ? await T.account(v, z) : null;
      return { from: z.from, listed: v.levels.isListed(z), none: r?.none, both: r?.both, heights: r?.heights, length: v.doc.lengthBytes };
    }, which);
    const same = async (by, when) => {
      for (const late of [false, true]) {
        if (late) await page.waitForTimeout(700);
        const s = await now();
        assert.deepEqual([s.from, s.listed, s.none, s.both, s.heights], [which.from + by, true, 0, 0, []], `${when}${late ? ", once the file is read again" : ""}: ${JSON.stringify(s)}`);
      }
    };
    await page.evaluate(() => { const v = __qubero.view; v.setCursor(100); v.insertMode = true; v.el.focus(); });
    await page.keyboard.type("aabbcc");
    await same(3, "three bytes put in before it");
    for (let i = 0; i < 3; i++) await page.keyboard.press("Control+z");
    await same(0, "undo");
    for (let i = 0; i < 3; i++) await page.keyboard.press("Control+y");
    await same(3, "redo");
    await page.evaluate(() => { const v = __qubero.view; v.insertMode = false; v.setSelection(100 * 8, 103 * 8); v.render(); });
    await page.keyboard.press("Delete");
    await same(0, "the three bytes deleted");
    assert.deepEqual(errors, []);
    await page.close();
  }

  // Bit fields that share a byte, and the view set to show bits.
  {
    const { page, errors } = await open("url=/samples/tune.mid");
    const r = await page.evaluate(async () => {
      const v = __qubero.view, z = T.zones(v).find((x) => v.canList(x));
      v.changeLevels(null, null, () => v.levels.list(z));
      await T.wait(40);
      const plan = v.planFor(z), rows = plan.rows;
      // Two rows that show the same byte.
      const i = rows.findIndex((r, n) => r.shown !== null && rows.slice(n + 1).some((o) => o.shown !== null && o.shown.from === r.shown.from));
      const byte = rows[i].shown.from;
      const out = { byte, rows: [plan.rowAt(rows[i].item.offsetBits), plan.rowAt(rows[i].item.offsetBits + rows[i].item.sizeBits)], marks: [] };
      v.setCursor(byte);
      await T.wait(40);
      out.cells = [...v.el.querySelectorAll(`.hv-frow [data-off="${byte}"]`)].filter(T.drawn).length;
      out.cur = [...v.el.querySelectorAll(".hv-frow .hv-cur")].filter(T.drawn).length;
      out.inView = v.cursorInView();
      v.setMode("binary");
      await T.wait(200);
      out.binary = { listed: v.levels.isListed(z), heights: T.heights(v), inView: v.cursorInView(), cur: [...v.el.querySelectorAll(".hv-frow .hv-cur")].filter(T.drawn).length };
      return out;
    });
    assert.ok(r.rows[0] !== r.rows[1] && r.rows[0] >= 0 && r.rows[1] >= 0, `the bit says which of the two rows: ${JSON.stringify(r)}`);
    assert.ok(r.cells === 2 && r.cur >= 1 && r.inView, `the byte is on both rows, with the cursor: ${JSON.stringify(r)}`);
    assert.deepEqual([r.binary.listed, r.binary.heights, r.binary.inView], [true, [], true], JSON.stringify(r.binary));
    assert.ok(r.binary.cur >= 1, "the cursor is drawn on the row of the field with the view set to bits");
    // The row shows hex digits with the view set to bits, so a key typed
    // there is a hex digit of the byte at the cursor.
    await page.evaluate(() => __qubero.view.el.focus());
    const before = await page.evaluate((b) => __qubero.view.doc.read(b, 1).bytes[0], r.byte);
    await page.keyboard.press("7");
    const after = await page.evaluate((b) => ({ byte: __qubero.view.doc.read(b, 1).bytes[0], cell: [...__qubero.view.el.querySelectorAll(`.hv-frow [data-off="${b}"]`)].filter(T.drawn)[0]?.textContent }), r.byte);
    assert.equal(after.byte, 0x70 | (before & 0x0f), "7 typed on the row of a field is the first hex digit of its byte");
    assert.equal(parseInt(after.cell, 16), after.byte, "and the row of the field shows the byte as it is now");
    assert.deepEqual(errors, []);
    await page.close();
  }

  // Faults found by a review of the Fields level, one check each.
  {
    const fieldsOf = (page, name, nth = 0) => page.evaluate(async ({ name, nth }) => {
      const v = __qubero.view, z = T.zones(v).filter((x) => x.head.name === name)[nth];
      if (!v.levels.isListed(z)) v.changeLevels(null, null, () => v.levels.list(z));
      await T.wait(60);
      return { from: z.from, to: Math.min(z.to, v.doc.lengthBytes), rows: v.planFor(z)?.rows.length ?? 0 };
    }, { name, nth });
    const rowsOn = (page) => page.evaluate(() => [...__qubero.view.el.querySelectorAll(".hv-frow")].filter(T.drawn).length);
    /** What the view shows at the cursor, and every byte of the file. */
    const look = (page) => page.evaluate(() => {
      const v = __qubero.view, n = v.doc.lengthBytes;
      const cur = [...v.el.querySelectorAll(".hv-hex .hv-cur, .hv-bits .hv-cur, .hv-ascii .hv-cur")].filter(T.drawn);
      return { cursor: v.cursor, bit: v.cursorState.bitOffset % 8, drawn: [...new Set(cur.map((c) => Number(c.dataset.off)))], inView: v.cursorInView(), bytes: [...v.doc.read(0, n).bytes.subarray(0, n)], scrollY: v.scrollY };
    });
    /** Press a key that types, and check that it changed the byte that was
     *  drawn at the cursor, or nothing. */
    const type = async (page, key, what) => {
      const was = await look(page);
      await page.keyboard.press(key);
      const now = await look(page);
      const changed = was.bytes.length !== now.bytes.length ? ["length"] : was.bytes.flatMap((b, i) => (b === now.bytes[i] ? [] : [i]));
      if (changed.length > 0) assert.deepEqual([changed, was.drawn.includes(was.cursor), was.inView], [[was.cursor], true, true], `${what}: ${key} changed ${JSON.stringify(changed)} with the cursor at ${was.cursor}, drawn at ${JSON.stringify(was.drawn)}`);
      return { was, now, changed };
    };

    // 1. A row of the contents of a compressed run has no bytes of the file.
    // A click on it goes to the stored bytes of the run, on screen, and a key
    // typed there changes that byte and not the one its own offset names.
    {
      const { page, errors } = await open("url=/samples/notes.zip", { width: 1440, height: 600 });
      const z = await fieldsOf(page, "data", 1);
      const unpacked = await page.evaluate(async (from) => {
        const v = __qubero.view, z = T.zones(v).find((x) => x.from === from), plan = v.planFor(z);
        const index = plan.rows.findIndex((r) => !r.file);
        v.scrollToY(Math.max(0, v.anchorY({ byte: z.from, key: z.head.key, y: 0 }) + index * v.fields.rowPx - 100));
        await T.wait(60);
        const el = [...v.el.querySelectorAll(".hv-frow")].find((r) => T.drawn(r) && Number(r.dataset.row) === index);
        el.querySelector(".rp-item").dispatchEvent(new MouseEvent("click", { bubbles: true }));
        await T.wait(60);
        return { index, offset: plan.rows[index].item.offsetBits / 8, at: plan.rows[index].at, files: plan.rows.filter((r) => !r.file).length };
      }, z.from);
      assert.ok(unpacked.index >= 0 && unpacked.files > 0, JSON.stringify(unpacked));
      let s = await look(page);
      assert.ok(s.cursor >= z.from && s.cursor < z.to && s.cursor === unpacked.at, `the cursor is on the stored bytes of the run, at ${s.cursor}`);
      assert.deepEqual([s.inView, s.drawn.includes(s.cursor)], [true, true]);
      const t = await type(page, "7", "after a click on an unpacked row");
      assert.deepEqual([t.changed, t.now.bytes[0]], [[s.cursor], 0x50], "the first byte of the file is as it was");
      assert.deepEqual(errors, []);
      await page.close();
    }

    // 2. With the last structure of the file drawn as its fields, bytes can
    // still be added at the end of the file.
    {
      const { page, errors } = await open("url=/samples/notes.zip");
      const z = await fieldsOf(page, "[4] end of central directory");
      assert.ok(z.rows > 0);
      await page.evaluate(() => __qubero.view.el.focus());
      await page.keyboard.press("Control+End");
      let s = await look(page);
      assert.deepEqual([s.cursor, s.drawn, s.inView], [347, [347], true], "the place after the last byte is drawn, with the cursor on it");
      await page.keyboard.press("a"); await page.keyboard.press("b");
      s = await look(page);
      assert.deepEqual([s.bytes.length, s.bytes[347]], [348, 0xab], "and typing there adds a byte");
      assert.deepEqual(errors, []);
      await page.close();
    }

    // 3 and 4. The rows are read again after an edit and after the rows of
    // the view change width, and the view draws the new ones.
    {
      const { page, errors } = await open("url=/samples/tiny.png");
      await fieldsOf(page, "[0] IHDR");
      const value = () => page.evaluate(() => [...__qubero.view.el.querySelectorAll(".hv-frow")].find((r) => T.drawn(r) && r.querySelector('[data-off="19"]'))?.querySelector(".rp-value").textContent);
      const first = await value();
      assert.ok(first !== "119" && /^\d+$/.test(first), `the width is ${first}`);
      await page.evaluate(() => { __qubero.view.setCursor(19); __qubero.view.el.focus(); });
      await type(page, "7", "IHDR"); await type(page, "7", "IHDR");
      assert.equal(await value(), "119", "the value of a field is read again when its byte is typed over");
      await page.keyboard.press("Control+z"); await page.keyboard.press("Control+z");
      assert.equal(await value(), first, "and when that is undone");
      const before = await rowsOn(page);
      for (const n of [8, 16]) {
        await page.evaluate((n) => { __qubero.view.setBytesPerRow(n); }, n);
        await page.waitForTimeout(150);
        assert.deepEqual([await rowsOn(page), await page.evaluate(() => T.heights(__qubero.view))], [before, []], `with ${n} bytes a row the structure is still its fields`);
      }
      for (const w of [500, 1440]) {
        await page.setViewportSize({ width: w, height: 900 });
        await page.waitForTimeout(300);
        assert.ok((await rowsOn(page)) > 0, `at ${w}px wide the structure is still its fields`);
        assert.deepEqual(await page.evaluate(() => T.heights(__qubero.view)), []);
      }
      assert.equal(await rowsOn(page), before);
      assert.deepEqual(errors, []);
      await page.close();
    }
    {
      const { page, errors } = await open("url=/samples/hello.exe");
      const z = await fieldsOf(page, "optional");
      await page.evaluate((b) => { __qubero.view.setCursor(b); __qubero.view.el.focus(); }, z.from + 4);
      await type(page, "0", "optional"); await type(page, "1", "optional");
      // A fold marker still works on the rows as they are after the edit.
      const fold = await page.evaluate(async (from) => {
        const v = __qubero.view, z = T.zones(v).find((x) => x.from === from), was = v.planFor(z).rows.length;
        const el = [...v.el.querySelectorAll(".hv-frow")].find((r) => T.drawn(r) && r._item.kind === "row" && r._item.open && r.querySelector(".rp-twist") && r.getBoundingClientRect().top > T.box(v).top + 40);
        if (!el) return null;
        const top = el.getBoundingClientRect().top, index = Number(el.dataset.row);
        el.querySelector(".rp-twist").dispatchEvent(new MouseEvent("click", { bubbles: true }));
        await T.wait(60);
        const now = [...v.el.querySelectorAll(".hv-frow")].find((r) => T.drawn(r) && Number(r.dataset.row) === index);
        return { was, rows: v.planFor(z).rows.length, moved: now.getBoundingClientRect().top - top };
      }, z.from);
      assert.ok(fold !== null && fold.rows !== fold.was && fold.moved === 0, `a fold marker pressed after an edit: ${JSON.stringify(fold)}`);
      // Ctrl and the wheel over a row of fields, and the - key: the byte under
      // the pointer, and the cursor's byte, stay where they are.
      const held = await page.evaluate(async () => {
        const v = __qubero.view;
        const c = [...v.el.querySelectorAll(".hv-frow [data-off]")].filter(T.drawn).find((e) => e.getBoundingClientRect().top > T.box(v).top + 120);
        const r = c.getBoundingClientRect(), off = Number(c.dataset.off);
        const listed = () => T.zones(v).filter((z) => v.levels.isListed(z)).length;
        const was = listed();
        T.wheel(v, r.x + 4, r.y + 6, 120, true);
        await T.wait(60);
        const out = { wheel: [was, listed()], moved: T.cell(v, off).getBoundingClientRect().top - r.top };
        // Rows of two lines are twice as tall as the address rows, so without
        // them the front of the file can be at the top edge, and the byte is
        // then higher than it was.
        if (v.scrollY === 0 && out.moved < 0) out.moved = 0;
        T.wheel(v, r.x + 4, r.y + 6, -120, true);
        await T.wait(60);
        out.back = [listed(), T.cell(v, off).getBoundingClientRect().top - r.top];
        return out;
      });
      assert.deepEqual([held.wheel, held.moved, held.back], [[1, 0], 0, [1, 0]], "Ctrl and the wheel on a row of fields after an edit");
      const top = () => page.evaluate(() => T.cell(__qubero.view, __qubero.view.cursor).getBoundingClientRect().top);
      await page.evaluate(() => __qubero.view.el.focus());
      const y = await top();
      await page.keyboard.press("-");
      // With the front of the file at the top edge there is nothing above to
      // bring down, and the byte can only be higher than it was.
      const after = (await top()) - y, front = await page.evaluate(() => __qubero.view.scrollY === 0);
      assert.ok(Math.abs(after) < 1 || (front && after < 0), `- moved the cursor's byte ${after}px`);
      await page.keyboard.press("+");
      assert.ok(Math.abs((await top()) - y) < 1, `+ moved the cursor's byte ${(await top()) - y}px`);
      assert.deepEqual(errors, []);
      await page.close();
    }

    // 5. ArrowDown goes on through bit fields that are drawn with one byte.
    {
      const { page, errors } = await open("url=/samples/notes.zip");
      const z = await fieldsOf(page, "data", 0);
      await page.evaluate((b) => { __qubero.view.setCursor(b); __qubero.view.el.focus(); }, z.from);
      const row = () => page.evaluate(() => { const v = __qubero.view, e = [...v.el.querySelectorAll(".hv-frow-cur")].filter(T.drawn); const s = v.fieldAt(v.cursorState.bitOffset); return s === null ? -1 : s.row; });
      const seen = [await row()];
      for (let i = 0; i < 12; i++) { await page.keyboard.press("ArrowDown"); seen.push(await row()); }
      const steps = seen.filter((r) => r >= 0);
      assert.ok(steps.length >= 6 && steps.every((r, i) => i === 0 || r > steps[i - 1]), `ArrowDown is a row further each time: ${seen}`);
      const back = [];
      for (let i = 0; i < 12; i++) { await page.keyboard.press("ArrowUp"); back.push(await row()); }
      assert.equal(back.at(-1), seen[0], `and ArrowUp comes back the same way: ${back}`);
      assert.deepEqual(errors, []);
      await page.close();
    }

    // 6 and 7. PageDown is a screen of the rows of fields, and a narrower
    // window keeps the row that was at the top.
    {
      const { page, errors } = await open("url=/samples/bat.wav", { width: 1300, height: 900 });
      const z = await fieldsOf(page, "samples");
      await page.evaluate((b) => { __qubero.view.setCursor(b); __qubero.view.el.focus(); }, z.from);
      const where = () => page.evaluate(() => { const v = __qubero.view, s = v.fieldAt(v.cursorState.bitOffset); return { row: s === null ? -1 : s.row, y: v.scrollY, inView: v.cursorInView(), h: v.viewH }; });
      const a = await where();
      await page.keyboard.press("PageDown");
      const b = await where();
      assert.ok(b.row > a.row + 10 && b.row <= a.row + Math.ceil(a.h / 22) && b.inView && b.y - a.y <= a.h, `PageDown went from row ${a.row} to row ${b.row}, ${b.y - a.y}px`);
      await page.keyboard.press("PageDown");
      const c = await where();
      assert.ok(c.row > b.row + 10 && c.row <= b.row + Math.ceil(a.h / 22) && c.inView, `and then to row ${c.row}`);
      await page.keyboard.press("PageUp"); await page.keyboard.press("PageUp");
      assert.ok((await where()).row <= a.row + 2, "PageUp twice is back at the first rows");
      const topRow = () => page.evaluate(() => { const v = __qubero.view, b = T.box(v); const r = [...v.el.querySelectorAll(".hv-frow")].filter(T.drawn).map((e) => [Number(e.dataset.row), e.getBoundingClientRect().bottom]).filter(([, y]) => y > b.top + v.band + 1).sort((p, q) => p[0] - q[0])[0]; return r ? r[0] : -1; });
      await page.evaluate((from) => { const v = __qubero.view, z = T.zones(v).find((x) => x.from === from); v.scrollToY(v.anchorY({ byte: z.from, key: z.head.key, y: 0 }) + 66 * v.fields.rowPx + 40); }, z.from);
      await page.waitForTimeout(100);
      const was = await topRow();
      assert.ok(was > 50, `row ${was} is at the top`);
      for (const w of [1100, 1300, 1150]) {
        await page.setViewportSize({ width: w, height: 900 });
        await page.waitForTimeout(300);
        const now = await topRow();
        assert.ok(Math.abs(now - was) <= 1, `at ${w}px wide the top row is ${now}, and was ${was}`);
      }
      assert.deepEqual(errors, []);
      await page.close();
    }

    // 8. A drag down onto the heading of a structure drawn as its fields
    // selects as far as the byte the heading is in front of, as it does when
    // the structure is drawn as its bytes.
    {
      const { page, errors } = await open("url=/samples/notes.zip");
      const drag = async () => {
        const p = await page.evaluate(() => {
          const v = __qubero.view, h = T.heading(v, "data").getBoundingClientRect();
          const c = [...v.el.querySelectorAll(".hv-hex [data-off]")].filter(T.drawn).find((e) => Number(e.dataset.off) === 34).getBoundingClientRect();
          return { x: c.x + 4, y: c.y + 6, hx: c.x + 4, hy: h.y + h.height / 2 };
        });
        await page.mouse.move(p.x, p.y); await page.mouse.down(); await page.mouse.move(p.hx, p.hy, { steps: 6 }); await page.mouse.up();
        const sel = await page.evaluate(() => __qubero.view.selectionRange);
        await page.keyboard.press("Escape");
        return sel;
      };
      const asBytes = await drag();
      await fieldsOf(page, "data", 0);
      const asFields = await drag();
      assert.deepEqual(asFields, asBytes, "the same bytes are selected at Fields as at Bytes");
      assert.ok(asFields !== null && asFields.endBit - asFields.startBit <= 16 * 8, JSON.stringify(asFields));
      assert.deepEqual(errors, []);
      await page.close();
    }

    // 9. On the row of a field a key is a hex digit, whichever column the
    // cursor came from and whether the view is set to bits.
    {
      const { page, errors } = await open("url=/samples/notes.zip");
      await fieldsOf(page, "local_header", 0);
      await page.evaluate(() => { const v = __qubero.view; v.setCursor(14, { pane: "ascii" }); v.el.focus(); });
      let t = await type(page, "4", "from the text column");
      assert.deepEqual([t.changed, t.now.bytes[14]], [[14], 0x49], "4 is the first hex digit of the byte, and not the character 4");
      await page.keyboard.press("Escape");
      const edits = await page.evaluate(() => __qubero.view.doc.editCount);
      await page.evaluate(() => __qubero.view.setCursor(16, { pane: "ascii" }));
      await page.keyboard.press("+"); await page.keyboard.press("-");
      assert.equal(await page.evaluate(() => __qubero.view.doc.editCount), edits, "+ and - type nothing there");
      await page.evaluate(() => { const v = __qubero.view; v.changeLevels(null, null, () => v.levels.list(v.zones.inner[0]) || true); if (!v.levels.isListed(v.zones.inner[0])) v.changeLevels(null, null, () => v.levels.list(v.zones.inner[0])); v.setMode("binary"); v.setCursor(6); });
      await page.waitForTimeout(200);
      t = await type(page, "1", "with the view set to bits");
      assert.deepEqual([t.changed, t.now.bytes[6]], [[6], 0x10], "1 is the hex digit 1, as the row shows, and not the bit");
      assert.deepEqual(errors, []);
      await page.close();
    }

    // 10. A wheel event with every file of an archive drawn as its fields
    // costs at most twice what it does with them drawn as bytes.
    {
      const { page, errors } = await open(serve("many2.zip", makeZip(Array.from({ length: 6000 }, (_, i) => 5 + ((i * 37) % 400)))));
      const cost = (fields) => page.evaluate(async (fields) => {
        const v = __qubero.view, part = v.zones.parts[0];
        v.scrollToY(0);
        if (fields) v.changeLevels(null, null, () => v.levels.step(-1, part, [part], v.zones.insideOf(part), true));
        await T.wait(100);
        const b = T.box(v), x = b.left + 300, y = b.top + 300, t = [];
        for (let i = 0; i < 120; i++) {
          const t0 = performance.now();
          T.wheel(v, x, y, 120, false);
          void v.el.offsetHeight;
          t.push(performance.now() - t0);
          await T.wait(0);
        }
        t.sort((p, q) => p - q);
        return { median: t[60], plans: v.fields.size, rows: v.fields.keys().reduce((n, k) => n + v.fields.planOf(k).rows.length, 0), listed: T.zones(v).filter((z) => v.levels.isListed(z)).length };
      }, fields);
      const bytes = await cost(false), fields = await cost(true);
      console.log("wheel cost", JSON.stringify({ bytes: bytes.median, fields: fields.median, plans: fields.plans, rows: fields.rows }));
      assert.ok(fields.listed > 0 && fields.median <= 2 * bytes.median + 4, `a wheel event costs ${fields.median.toFixed(1)}ms at Fields and ${bytes.median.toFixed(1)}ms at Bytes`);
      assert.deepEqual(errors, []);
      await page.close();
    }
  }

  // The other ways to a byte, into a structure drawn as its fields: the Go to
  // offset box, a pick that names a bit (the Overview, the Listing and the At
  // cursor panel all call `setBitCursor`), a search hit (`selectRange`), and
  // copying a selection that covers rows of fields and address rows.
  {
    const { page, errors } = await open("url=/samples/notes.zip");
    await page.context().grantPermissions(["clipboard-read", "clipboard-write"]);
    const z = await page.evaluate(async () => { const v = __qubero.view, z = T.zones(v).filter((x) => x.head.name === "local_header")[1]; v.changeLevels(null, null, () => v.levels.list(z)); await T.wait(60); return { from: z.from, to: z.to }; });
    const st = () => page.evaluate(() => {
      const v = __qubero.view, b = T.box(v);
      const on = (e) => T.drawn(e) && e.getBoundingClientRect().top >= b.top && e.getBoundingClientRect().bottom <= b.bottom;
      return { cursor: v.cursor, bit: v.cursorState.bitOffset, inView: v.cursorInView(), cur: [...v.el.querySelectorAll(".hv-hex .hv-cur")].filter(on).map((c) => [Number(c.dataset.off), c.closest(".hv-frow") !== null]), sel: v.selectionRange, marked: [...v.el.querySelectorAll(".hv-hex .hv-sel")].filter(on).map((c) => [Number(c.dataset.off), c.closest(".hv-frow") !== null]) };
    });
    const away = () => page.evaluate(() => { const v = __qubero.view; v.setCursor(340); v.scrollToY(Infinity); });
    await away();
    const box = page.getByPlaceholder("Go to offset");
    await box.fill((z.from + 10).toString(16)); await box.press("Enter");
    await page.waitForTimeout(100);
    let s = await st();
    assert.deepEqual([s.cursor, s.cur, s.inView], [z.from + 10, [[z.from + 10, true]], true], "Go to offset lands on the row of the field");
    await away();
    await page.evaluate((b) => __qubero.view.setBitCursor(b * 8 + 3, { pane: "hex" }), z.from + 14);
    await page.waitForTimeout(100);
    s = await st();
    assert.deepEqual([s.bit, s.cur, s.inView], [(z.from + 14) * 8 + 3, [[z.from + 14, true]], true], "a pick of a bit lands on the row of the field");
    await away();
    await page.evaluate((b) => __qubero.view.selectRange((b - 8) * 8, (b + 12) * 8, (b - 8) * 8), z.from);
    await page.waitForTimeout(100);
    s = await st();
    assert.deepEqual(s.sel, { startBit: (z.from - 8) * 8, endBit: (z.from + 12) * 8 });
    assert.equal(s.marked.filter(([, field]) => field).length, 12, `a search hit is marked on the rows of fields: ${JSON.stringify(s.marked)}`);
    assert.equal(s.marked.filter(([, field]) => !field).length, 8, "and on the address rows before them");
    await page.evaluate(() => __qubero.view.el.focus());
    await page.keyboard.press("Control+c");
    await page.waitForTimeout(150);
    const want = await page.evaluate((b) => [...__qubero.view.doc.read(b - 8, 20).bytes.subarray(0, 20)].map((x) => x.toString(16).padStart(2, "0")).join(" "), z.from);
    assert.equal(await page.evaluate(() => navigator.clipboard.readText()), want, "copying takes the bytes of the selection, whichever rows they are on");
    await page.keyboard.press("Escape");
    // A field picked in the Listing tab, seen back in the hex view.
    await page.evaluate(async () => { const v = __qubero.view, first = T.zones(v).filter((x) => x.head.name === "local_header")[0]; v.changeLevels(null, null, () => v.levels.list(first)); await T.wait(60); });
    await page.getByRole("button", { name: "Listing", exact: true }).first().click();
    await page.waitForTimeout(400);
    const picked = await page.evaluate(() => { const r = [...document.querySelectorAll(".rp-item.rp-row")].filter((e) => T.drawn(e) && e.closest(".hv-frow") === null && e.textContent.startsWith("crc32"))[0]; r?.click(); return r !== undefined; });
    assert.ok(picked, "the Listing has a row for crc32");
    await page.getByRole("button", { name: "Hex", exact: true }).first().click();
    await page.waitForTimeout(400);
    s = await st();
    // Whichever entry's row the Listing had on screen.
    assert.ok([14, z.from + 14].includes(s.cursor), `the cursor is at ${s.cursor}`);
    assert.deepEqual([s.cur, s.inView], [[[s.cursor, true]], true], "a field picked in the Listing is on its row in the hex view");
    assert.deepEqual(errors, []);
    await page.close();
  }

  // An undo that shortens the file takes the cursor and the selection back
  // inside it. A key typed past the end stopped the editor for good, with
  // every structure at Bytes as well as at Fields.
  for (const fields of [false, true]) {
    const { page, errors } = await open("url=/samples/tiny.png");
    if (fields) await page.evaluate(async () => { const v = __qubero.view; v.changeLevels(null, null, () => v.levels.set(T.zones(v).filter((z) => z.to !== Infinity), 2)); await T.wait(60); });
    await page.evaluate(() => __qubero.view.el.focus());
    const state = () => page.evaluate(() => { const v = __qubero.view; return { length: v.doc.lengthBytes, cursor: v.cursor, selection: v.selectionRange }; });
    await page.keyboard.press("Insert");
    await page.keyboard.press("Control+Home");
    await page.keyboard.press("7");
    await page.keyboard.press("Control+End");
    const longer = await state();
    assert.equal(longer.cursor, longer.length);
    await page.keyboard.press("Control+z");
    await page.waitForTimeout(100);
    let now = await state();
    assert.deepEqual([now.length, now.cursor], [longer.length - 1, longer.length - 1], "the cursor is at the end of the shorter file");
    await page.keyboard.press("7");
    await page.waitForTimeout(100);
    assert.equal((await state()).length, longer.length, "a key at the end adds a byte");
    await page.evaluate(() => { const v = __qubero.view, end = v.doc.lengthBytes * 8; v.selectRange(end - 80, end, end - 80); });
    await page.keyboard.press("Control+z");
    await page.waitForTimeout(100);
    now = await state();
    assert.equal(now.selection?.endBit, now.length * 8, "the selection ends where the shorter file does");
    await page.keyboard.press("7");
    await page.waitForTimeout(100);
    assert.equal((await state()).length, now.length - (now.selection.endBit - now.selection.startBit) / 8 + 1, "a key over the selection replaces its bytes with one");
    assert.deepEqual(errors, []);
    await page.close();
  }

  // The structures above the cursor are read again after an edit, and their
  // rows can come out shorter. The cursor that a key put on screen stays on
  // screen through that, until the reader scrolls.
  {
    const { page, errors } = await open("url=/samples/hello.exe");
    const seen = await page.evaluate(async () => {
      const v = __qubero.view;
      const inner = T.zones(v).filter((z) => z.to !== Infinity && z.to <= 1024);
      v.changeLevels(null, null, () => v.levels.set(inner, 2));
      await T.wait(120);
      const tall = v.maxScrollY;
      v.setCursor(1040);
      await T.wait(60);
      const before = [v.cursorInView(), v.scrollY > v.viewH];
      // What a reading of the file after an edit does: other rows, and no
      // scroll by the reader.
      v.levels.set(inner, 1);
      v.fields.clear();
      v.rezone();
      v.render();
      await T.wait(60);
      const after = [v.cursorInView(), tall - v.maxScrollY > v.viewH];
      // After a turn of the wheel the view is the reader's again.
      v.changeLevels(null, null, () => v.levels.set(inner, 2));
      await T.wait(120);
      v.setCursor(1040);
      await T.wait(60);
      v.el.dispatchEvent(new WheelEvent("wheel", { deltaY: -300, bubbles: true, cancelable: true }));
      await T.wait(60);
      v.levels.set(inner, 1);
      v.fields.clear();
      v.rezone();
      v.render();
      await T.wait(60);
      return { before, after, left: v.cursorInView() };
    });
    assert.deepEqual(seen.before, [true, true], "the cursor is on screen, under more than a screen of rows of fields");
    assert.deepEqual(seen.after, [true, true], "and still is when those rows have gone");
    assert.equal(seen.left, false, "a view the reader scrolled is left where it is");
    assert.deepEqual(errors, []);
    await page.close();
  }

  // Another template reads other structures out of the same bytes, so no
  // structure is left at Fields and no row of the old template stays drawn.
  {
    const { page, errors } = await open("url=/samples/notes.zip");
    const seen = await page.evaluate(async () => {
      const v = __qubero.view;
      const rows = () => [...v.el.querySelectorAll(".hv-frow")].filter(T.drawn).length;
      v.changeLevels(null, null, () => v.levels.list(T.zones(v).find((x) => x.head.name === "local_header")));
      await T.wait(80);
      const out = [[v.doc.template, rows() > 0, v.levels.any]];
      for (const name of ["gzip", "zip"]) {
        v.doc.setTemplate(name);
        await T.wait(400);
        out.push([v.doc.template, rows(), v.levels.any, v.fields.size]);
      }
      return out;
    });
    assert.deepEqual(seen, [["zip", true, true], ["gzip", 0, false, 0], ["zip", 0, false, 0]]);
    assert.deepEqual(errors, []);
    await page.close();
  }

  // A byte that no row of a structure draws: the structure shows its address
  // rows while the cursor is on it, so the cursor is never on a byte that is
  // not on screen.
  {
    const { page, errors } = await open("url=/samples/ember-dark.json");
    const r = await page.evaluate(async () => {
      const v = __qubero.view, z = T.zone(v, "overrides");
      v.changeLevels(null, null, () => v.levels.list(z));
      await T.wait(30);
      const plan = v.planFor(z), left = plan.undrawn(v.doc.lengthBytes)[0];
      const out = { left, listed: [v.levels.isListed(z)], on: [], inView: [] };
      for (const b of [left.from - 1, left.from, left.from + 1, left.to]) {
        v.setCursor(b);
        await T.wait(30);
        out.listed.push(v.levels.isListed(z));
        out.on.push([...v.el.querySelectorAll(".hv-hex .hv-cur")].filter(T.drawn).map((c) => Number(c.dataset.off)));
        out.inView.push(v.cursorInView());
      }
      out.heights = T.heights(v);
      return out;
    });
    assert.deepEqual(r.listed, [true, true, false, false, true], JSON.stringify(r));
    assert.deepEqual(r.on, [[r.left.from - 1], [r.left.from], [r.left.from + 1], [r.left.to]], "the cursor is drawn on its byte each time");
    assert.deepEqual([r.inView, r.heights], [[true, true, true, true], []]);
    // Typing there changes that byte.
    await page.evaluate((b) => { __qubero.view.setCursor(b); __qubero.view.el.focus(); }, r.left.from);
    await page.keyboard.press("2"); await page.keyboard.press("0");
    assert.equal(await page.evaluate((b) => __qubero.view.doc.read(b, 1).bytes[0], r.left.from), 0x20);
    assert.deepEqual(errors, []);
    await page.close();
  }

  // Real input, on a file whose parts are several screens long.
  const { page, errors } = await open("url=/samples/notes.sqlite");
  const state = () => page.evaluate(() => {
    const v = __qubero.view;
    return { shut: T.shut(v), row: v.topRow, px: v.topPx, cursor: v.cursor, sel: v.selectionRange, scale: window.visualViewport.scale, ratio: devicePixelRatio, inView: v.cursorInView() };
  });
  const zones = await page.evaluate(() => __qubero.view.zones.parts.map((z) => ({ name: z.head.name, from: z.from, to: z.to === Infinity ? __qubero.view.doc.lengthBytes : z.to })));
  // Halfway down, or as far below that as the first byte of a part with
  // structures inside it.
  const where = await page.evaluate(() => {
    const v = __qubero.view, b = T.box(v), x = b.left + 200;
    let y = Math.round(b.top + b.height / 2);
    for (; y < b.bottom - 40; y += 4) {
      const p = T.pick(v, x, y);
      if (p !== null && p.key === null && v.zones.insideOf(v.zones.partAt(p.byte)).length > 0) break;
    }
    return { x, y, lane: b.left + 15, inner: b.left + 27, file: b.left + 3 };
  });
  const pause = () => page.waitForTimeout(60);
  const pool = await page.evaluateHandle(() => new Set(__qubero.view.grid.rows));

  // A plain wheel over the bytes scrolls, and changes no level.
  await page.mouse.move(where.x, where.y);
  const start = await state();
  await page.mouse.wheel(0, 120); await pause();
  const scrolled = await state();
  assert.ok(scrolled.row * 1000 + scrolled.px > start.row * 1000 + start.px, "a plain wheel scrolls");
  assert.deepEqual(scrolled.shut, []);
  // With Ctrl it changes a level, and the page is not zoomed.
  await page.keyboard.down("Control");
  await page.mouse.wheel(0, 120); await pause();
  const one = await state();
  assert.equal(one.shut.length, 1, "one notch is one level");
  assert.deepEqual([one.scale, one.ratio], [start.scale, start.ratio], "Ctrl and the wheel leave the page's own zoom alone");
  assert.ok(await page.evaluate((w) => T.wheel(__qubero.view, w.x, w.y, 1, true), where), "the browser is told not to zoom");
  await page.mouse.wheel(0, -120); await pause();
  assert.deepEqual((await state()).shut, []);
  // Ten movements of 10px are one level.
  for (let i = 0; i < 9; i++) await page.evaluate((w) => T.wheel(__qubero.view, w.x, w.y, 10, true), where);
  assert.equal((await state()).shut.length, 0);
  await page.evaluate((w) => T.wheel(__qubero.view, w.x, w.y, 10, true), where);
  assert.equal((await state()).shut.length, 1, "small movements add up to a level");
  await page.keyboard.up("Control");
  await page.evaluate(() => { const v = __qubero.view; v.changeLevels(null, null, () => v.levels.inAll(v.zones.parts, v.zones.inner) || v.levels.inAll([], v.zones.inner) || true); v.scrollToY(0); });
  await pause();

  // Over a lane a plain wheel does the same for what the lane is of and what
  // is inside it: the structures inside first, then the part itself.
  const beside = await page.evaluate((w) => { const v = __qubero.view; return v.zones.partAt(Number(document.elementFromPoint(w.x, w.y).closest(".hv-line, .hv-row").querySelector("[data-off]").dataset.off)).head.name; }, where);
  const insideOf = (name) => page.evaluate((n) => { const v = __qubero.view; return v.zones.insideOf(v.zones.parts.find((z) => z.head.name === n)).map((z) => z.head.name); }, name);
  const within = await insideOf(beside);
  assert.ok(within.length > 0, "the part under the pointer has structures inside it");
  await page.mouse.move(where.lane, where.y);
  await page.mouse.wheel(0, 120); await pause();
  assert.deepEqual((await state()).shut, within, "one notch on the lane of a part is the structures inside it");
  await page.mouse.wheel(0, 120); await pause();
  assert.deepEqual((await state()).shut, [beside], "the next is the part");
  await page.mouse.wheel(0, 120); await pause();
  assert.deepEqual((await state()).shut, [beside], "and there is no further out");
  await page.mouse.wheel(0, -120); await pause();
  assert.deepEqual((await state()).shut, within, "in is the same steps back");
  await page.mouse.wheel(0, -120); await pause();
  assert.deepEqual((await state()).shut, []);
  const listedNow = () => page.evaluate(() => { const v = __qubero.view; return [...v.zones.parts, ...v.zones.inner].filter((z) => v.levels.isListed(z)).map((z) => z.head.name); });
  await page.mouse.wheel(0, -120); await pause();
  assert.deepEqual(await listedNow(), within, "and one more in shows the structures inside as their fields");
  await page.mouse.wheel(0, 120); await pause();
  assert.deepEqual([(await state()).shut, await listedNow()], [[], []], "out of Fields is Bytes");
  const everyInner = await page.evaluate(() => __qubero.view.zones.inner.map((z) => z.head.name));
  await page.mouse.move(where.file, where.y);
  await page.mouse.wheel(0, 120); await pause();
  assert.deepEqual((await state()).shut, everyInner, "one notch on the first lane is every structure inside a part");
  await page.mouse.wheel(0, 120); await pause();
  assert.deepEqual((await state()).shut, zones.map((z) => z.name), "the next is every part");

  // A cursor sent into a closed structure opens it, and it closes behind it.
  const third = zones[2];
  await page.evaluate((b) => __qubero.view.setCursor(b), third.from + 40);
  let s = await state();
  assert.ok(!s.shut.includes(third.name) && s.shut.length === zones.length - 1, "the structure the cursor is in shows its bytes");
  assert.ok(s.inView, "and the cursor is on screen");
  // Down out of it with the arrow keys, into the next.
  await page.evaluate((b) => __qubero.view.setCursor(b), third.to - 1);
  await page.evaluate(() => __qubero.view.el.focus());
  await page.keyboard.press("ArrowRight");
  s = await state();
  assert.ok(s.inView && s.shut.includes(third.name) && !s.shut.includes(zones[3].name), "an arrow key into the next opens that one and leaves this one closed");
  await page.keyboard.press("Control+Home");
  s = await state();
  assert.ok(s.inView && s.cursor === 0 && !s.shut.includes(zones[0].name), "Ctrl+Home opens the first");

  // The keys, for the structure at the cursor.
  await page.keyboard.press("-"); await page.keyboard.press("-");
  s = await state();
  assert.ok(s.shut.includes(zones[0].name), "- closes the structure with the cursor in it");
  assert.equal(await page.evaluate(() => T.heads(__qubero.view)[0].classList.contains("hv-heading-cur")), true, "whose heading shows where the cursor is");
  await page.keyboard.press("+");
  assert.ok(!(await state()).shut.includes(zones[0].name), "+ opens it");
  // Through all of that no row was taken out of the document. Asked before the
  // file is edited, which gives the view less room and so fewer rows.
  assert.ok(await page.evaluate((p) => [...p].every((r) => r.isConnected) && __qubero.view.grid.rows.every((r) => p.has(r)), pool), "no row element was replaced");
  // Not while a byte is half typed, nor in the text column or a text box.
  await page.evaluate(() => { const v = __qubero.view; v.changeLevels(null, null, () => v.levels.inAll(v.zones.parts, []) || true); v.changeLevels(null, null, () => v.levels.inAll([], v.zones.inner) || true); });
  assert.deepEqual((await state()).shut, []);
  await page.keyboard.press("a");
  await page.keyboard.press("-"); await page.keyboard.press("+");
  s = await state();
  assert.deepEqual(s.shut, [], "- does nothing half-way through a byte");
  assert.equal(await page.evaluate(() => __qubero.view.nibble), 1, "and the byte is still being typed");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Tab");
  await page.keyboard.press("-");
  s = await state();
  assert.deepEqual(s.shut, []);
  assert.equal(s.cursor, 1, "in the text column - is typed");
  await page.keyboard.press("Tab");
  const box = page.getByPlaceholder("Go to offset");
  await box.click(); await page.keyboard.type("-+-");
  assert.deepEqual((await state()).shut, [], "and in a text box");
  assert.equal(await box.inputValue(), "-+-");
  await box.fill("");

  // A drag over a closed structure takes in all of it and leaves it closed.
  const second = zones[1];
  const from = await page.evaluate((z) => {
    const v = __qubero.view;
    v.setCursor(z.from - 32);
    v.changeLevels(null, null, () => v.levels.outAll([v.zones.partAt(z.from)]));
    v.scrollToY(v.ledger.heightBefore(Math.floor(z.from / v.bytesPerRow)) - 200);
    const mid = (e) => { const r = e.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; };
    return { byte: z.from - 16, at: mid(T.cell(v, z.from - 16)), line: mid(T.heading(v, z.name)), past: mid(T.cell(v, z.to + 20)) };
  }, second);
  await page.mouse.move(from.at.x, from.at.y); await page.mouse.down();
  await page.mouse.move(from.at.x, from.line.y, { steps: 4 });
  s = await state();
  assert.deepEqual(s.sel, { startBit: from.byte * 8, endBit: second.to * 8 }, "the heading line stands for every byte of it");
  await page.mouse.up();
  s = await state();
  assert.deepEqual([s.shut, s.sel.endBit], [[second.name], second.to * 8], "and letting go there leaves it closed");
  await page.mouse.move(from.at.x, from.at.y); await page.mouse.down();
  await page.mouse.move(from.past.x, from.past.y, { steps: 6 }); await page.mouse.up();
  s = await state();
  assert.deepEqual([s.shut, s.sel], [[second.name], { startBit: from.byte * 8, endBit: (second.to + 21) * 8 }], "a drag past it does too");
  // Upwards from under it.
  await page.mouse.move(from.past.x, from.past.y); await page.mouse.down();
  await page.mouse.move(from.at.x, from.line.y, { steps: 4 }); await page.mouse.up();
  s = await state();
  assert.deepEqual([s.shut, s.sel], [[second.name], { startBit: second.from * 8, endBit: (second.to + 21) * 8 }], "a drag upwards over it takes it in too");

  // A click on a byte outside the structure that is open for the cursor closes
  // it, when the button comes up, and the byte stays under the pointer.
  const next = await page.evaluate(async (z) => {
    const v = __qubero.view;
    v.setCursor(z.to - 20);
    v.scrollToY(v.ledger.heightBefore(Math.floor(z.to / v.bytesPerRow)) - 300);
    await T.wait(60);
    const r = T.cell(v, z.to + 5).getBoundingClientRect();
    return { byte: z.to + 5, x: r.left + 8, y: r.top + 8, top: r.top };
  }, second);
  const topOf = (byte) => page.evaluate((b) => T.cell(__qubero.view, b)?.getBoundingClientRect().top, byte);
  assert.deepEqual((await state()).shut, []);
  await page.mouse.move(next.x, next.y); await page.mouse.down();
  assert.deepEqual([(await state()).shut, await topOf(next.byte)], [[], next.top], "nothing closes under a button held down");
  await page.mouse.up();
  assert.deepEqual([(await state()).shut, await topOf(next.byte)], [[second.name], next.top], "it closes when the button comes up, and the byte clicked stays where it is");

  // Clicking the lane of a part does what clicking its heading does.
  const lane = await page.evaluate((n) => { const v = __qubero.view; const r = T.heading(v, n).getBoundingClientRect(); return { x: T.box(v).left + 15, y: r.top + r.height / 2 }; }, second.name);
  await page.mouse.click(lane.x, lane.y);
  s = await state();
  assert.deepEqual([s.cursor, s.shut], [second.from, []], "a click on a lane goes to the first byte of its structure");

  // Closed at the end of the file, the rest is shorter than the screen. The
  // next scroll goes on from there and does not jump.
  const last = await page.evaluate(async () => {
    const v = __qubero.view;
    v.setCursor(0); v.scrollToY(Infinity); await T.wait(50);
    const b = T.box(v), x = Math.round(b.left + 200), y = Math.round(b.top + 60);
    T.wheel(v, x, y, 100, true); await T.wait(40); T.wheel(v, x, y, 100, true); await T.wait(40);
    const past = v.scrollY - v.maxScrollY, was = v.scrollY;
    T.wheel(v, x + 30, y, 40, false); await T.wait(40);
    const down = v.scrollY - was;
    T.wheel(v, x + 30, y, -40, false); await T.wait(40);
    return { past, down, up: v.scrollY - was };
  });
  assert.ok(last.past > 0);
  assert.deepEqual([last.down, last.up], [0, -40], "a scroll from past the end moves by its own length");

  assert.deepEqual(errors, []);
  console.log("input", "ok");
} finally { await browser.close(); }
