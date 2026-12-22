// The decoded pane over each kind of content it shows: that it is of the file
// as it is now after an undo or another template, that a pick in it never
// changes what it shows or loses the keyboard, and that the two sides name the
// same bytes for stored runs, wide characters, packed pixels and the codecs
// that keep a coarser record than deflate does.
//
// Run like decodedpane.browser.mjs, with TEST_URL and PLAYWRIGHT_MODULE. ONLY
// names the sections to run.
import assert from "node:assert/strict";
import { deflateSync } from "node:zlib";
import { browser, bytesOf, clickByte, clickChar, done, entries, links, makeZip, open, sample, section, serve, settle, state } from "./decodedpane.setup.mjs";

const text = (page) => page.evaluate(() => [...__qubero.decoded.el.querySelectorAll(".tv-row")].map((r) => [...r.querySelectorAll(".tv-text:not(.tv-eol)")].map((e) => e.textContent).join("")));
/** Press a byte of the pane's hex rows, brought to the top first. */
const clickInner = async (page, at) => {
  const c = await page.evaluate(async (at) => {
    const cell = () => [...__qubero.decoded.el.querySelectorAll(`.hv-hex [data-off="${at}"]`)].find(T.drawn)?.getBoundingClientRect();
    return ((r) => (r ? { x: r.x + r.width / 3, y: r.y + r.height / 2 } : null))(cell());
  }, at);
  assert.ok(c, `byte ${at} of the stream is drawn`);
  await page.mouse.click(c.x, c.y); await settle(page, 100);
};
/** Press character `k`, counted in code points, of a row of the pane's text. */
const clickCodePoint = async (page, row, k) => {
  const c = await page.evaluate(([row, k]) => {
    const e = [...__qubero.decoded.el.querySelectorAll(".tv-rows .tv-row")][row];
    for (const span of e.querySelectorAll(".tv-text:not(.tv-eol)")) {
      const all = [...span.textContent];
      if (k >= all.length) { k -= all.length; continue; }
      const from = all.slice(0, k).join("").length, r = document.createRange();
      r.setStart(span.firstChild, from); r.setEnd(span.firstChild, from + all[k].length);
      const b = r.getClientRects()[0];
      return { char: all[k], x: b.x + b.width / 4, y: b.y + b.height / 2 };
    }
    return null;
  }, [row, k]);
  assert.ok(c, `character ${k} of row ${row} is on screen`);
  await page.mouse.click(c.x, c.y); await settle(page, 100);
  return c.char;
};
const until = (page, what, fn, arg = null, timeout = 30000) => page.waitForFunction(fn, arg, { timeout, polling: 50 }).catch(async (e) => { throw new Error(`${what}: ${JSON.stringify(await state(page)).slice(0, 600)}`, { cause: e }); });

/** A PNG with filter 0 on every row. `at(x, y)` gives a pixel's samples. */
const makePng = ({ w, h, depth, colour, interlaced, at, palette }) => {
  const chunk = (type, data) => { const n = Buffer.alloc(4), t = Buffer.concat([Buffer.from(type, "latin1"), data]); n.writeUInt32BE(data.length); return Buffer.concat([n, t, Buffer.alloc(4)]); };
  const rows = [], pixels = [];
  // Where each pixel is in the rows, worked out here from the PNG format and
  // not by the code under test: its number in the picture and its bytes.
  let row = 0;
  for (const [x0, y0, dx, dy] of interlaced ? [[0, 0, 8, 8], [4, 0, 8, 8], [0, 4, 4, 8], [2, 0, 4, 4], [0, 2, 2, 4], [1, 0, 2, 2], [0, 1, 1, 2]] : [[0, 0, 1, 1]]) {
    for (let y = y0; y < h && x0 < w; y += dy) {
      let bits = "";
      for (let x = x0; x < w; x += dx) { const v = at(x, y).map((s) => s.toString(2).padStart(depth, "0")).join(""); pixels.push({ i: y * w + x, from: row + 1 + Math.floor(bits.length / 8), to: row + 1 + Math.ceil((bits.length + v.length) / 8) }); bits += v; }
      const line = Buffer.from([0, ...(bits.match(/.{1,8}/g) ?? []).map((b) => parseInt(b.padEnd(8, "0"), 2))]);
      rows.push(line); row += line.length;
    }
  }
  const head = Buffer.alloc(13); head.writeUInt32BE(w, 0); head.writeUInt32BE(h, 4); head[8] = depth; head[9] = colour; head[12] = interlaced ? 1 : 0;
  const file = Buffer.concat([Buffer.from("\x89PNG\r\n\x1a\n", "latin1"), chunk("IHDR", head), ...(palette ? [chunk("PLTE", palette)] : []), chunk("IDAT", deflateSync(Buffer.concat(rows))), chunk("IEND", Buffer.alloc(0))]);
  // The checksums, which the browser checks before it draws anything.
  for (let p = 8; p < file.length; ) { const n = file.readUInt32BE(p); file.writeUInt32BE(crc(file.subarray(p + 4, p + 8 + n)), p + 8 + n); p += 12 + n; }
  return { file, pixels };
};
const crc = (bytes) => { let c = ~0; for (const b of bytes) { c ^= b; for (let i = 0; i < 8; i++) c = (c >>> 1) ^ (c & 1 ? 0xedb88320 : 0); } return ~c >>> 0; };

const notes = sample("notes.zip");
const [readme] = entries(notes);

try {
  // ---- what is shown is of the file as it is now ----

  await section("undo", async () => {
    // Finding the structure at the cursor takes the page several goes in a
    // file with this many entries, and the first of them has no answer.
    const file = makeZip(Array.from({ length: 30000 }, (_, i) => [`f${i}.txt`, Buffer.from(`file number ${i} alpha beta gamma `.repeat(2) + `x${(i * 7919) % 100003}\n`)]));
    const e = entries(file)[25000], link = links(file.subarray(e.data, e.data + e.size), e.data), plain = link.bytes.toString("latin1").trimEnd();
    const page = await open(serve("many.zip", file));
    const waits = () => page.evaluate(() => { const p = __qubero.decoded, w = p.waiting; window.WAITS = 0; p.waiting = function () { window.WAITS++; return w.call(this); }; });
    await waits();
    await page.evaluate((b) => { __qubero.view.setCursor(b); __qubero.view.el.focus(); }, e.data + 20);
    await until(page, "the entry is shown", () => __qubero.decoded.link?.decoded.length > 0);
    assert.equal((await text(page)).join(""), plain);
    await page.keyboard.type("4");
    await until(page, "the edit is shown", (was) => { const t = [...__qubero.decoded.el.querySelectorAll(".tv-row")].map((r) => r.textContent).join(""); return __qubero.decoded.link !== null && !t.includes(was); }, plain);
    const edited = (await text(page)).join("");
    await clickChar(page, 10);
    assert.equal((await state(page)).link.origin, "decoded");
    const before = await page.evaluate(() => window.WAITS);
    await page.locator('button[title^="Undo"]').first().click();
    await until(page, "the undo is shown", (was) => [...__qubero.decoded.el.querySelectorAll(".tv-row")].map((r) => [...r.querySelectorAll(".tv-text:not(.tv-eol)")].map((e) => e.textContent).join("")).join("") === was, plain);
    console.log("   waited", (await page.evaluate(() => window.WAITS)) - before, "times after the undo;", JSON.stringify(edited.slice(0, 40)), "is", JSON.stringify(plain.slice(0, 40)), "again");
    await until(page, "it is linked again", () => __qubero.decoded.link !== null);
    await clickChar(page, 20);
    const s = await state(page);
    assert.deepEqual([s.link.origin, s.link.decoded, s.link.stored], ["decoded", [[20, 21]], link.drawn(20, 21)]);
    await done(page);
  });

  await section("template", async () => {
    // Another template from the settings, after a pick in the pane.
    {
      // Wide enough that the change of headings does not change the pane's
      // width, which had the cursor followed again by itself.
      const page = await open("/samples/notes.zip", { width: 1700 });
      await clickByte(page, 0x54); await clickChar(page, 20);
      const s = await state(page);
      assert.equal(s.showing, "stream:0.0.1.14");
      await page.locator(".tb-tmpl").click(); await page.waitForTimeout(300);
      await page.keyboard.type("gzip"); await page.waitForTimeout(400);
      await page.locator("dialog[open] .set-row", { hasText: "gzip stream" }).first().click(); await page.waitForTimeout(300);
      await page.keyboard.press("Escape"); await page.waitForTimeout(600);
      const now = await state(page);
      assert.equal(await page.evaluate(() => __qubero.doc.template), "gzip");
      assert.notEqual(now.made, s.made, "what the ZIP's reading showed is gone");
      assert.ok(!(await text(page)).join("").startsWith("Qubero"), "the entry's text is gone");
      assert.equal(now.link?.decoded.length ?? 0, 0);
      // And back.
      await page.evaluate(() => __qubero.doc.setTemplate("zip")); await settle(page, 500);
      await clickByte(page, 0x54);
      const back = await state(page);
      assert.deepEqual([back.showing, back.link.decoded], ["stream:0.0.1.14", links(notes.subarray(readme.data, readme.data + readme.size), readme.data).bit(0x54 * 8)]);
      await done(page);
    }
    // A changed .ksy of the same name, by which field 1 is another stream.
    const one = deflateSync(Buffer.from("first stream first stream first\n")), two = deflateSync(Buffer.from("SECOND one here, SECOND one\n"));
    const file = Buffer.concat([Buffer.from("HEAD"), one, two, Buffer.from("tail")]);
    const ksy = (skip, size) => `meta:\n  id: t\nseq:\n  - id: skip\n    size: ${skip}\n  - id: body\n    size: ${size}\n    process: zlib\n  - id: rest\n    size-eos: true\n`;
    const page = await open(serve("two.dat", file), { parts: false });
    for (const pick of [false, true]) {
      await page.evaluate((t) => __qubero.doc.setKsyTemplate(t), ksy(4, one.length)); await settle(page, 400);
      await page.evaluate(() => { __qubero.view.setCursor(10); __qubero.view.el.focus(); });
      await until(page, "the first stream is shown", () => __qubero.decoded.el.querySelector(".tv-row")?.textContent.startsWith("first") && __qubero.decoded.link !== null);
      if (pick) await clickChar(page, 3);
      await page.evaluate((t) => __qubero.doc.setKsyTemplate(t), ksy(4 + one.length, two.length));
      await page.evaluate((b) => { __qubero.view.setCursor(b); }, 4 + one.length + 6);
      await until(page, "the second stream is shown", () => __qubero.decoded.el.querySelector(".tv-row")?.textContent.startsWith("SECOND"), null, 5000);
      await clickChar(page, 2);
      const at = 4 + one.length + 2;
      assert.deepEqual((await state(page)).link.stored, links(two.subarray(2), at).drawn(2, 3), "a pick marks the second stream's bits");
    }
    // The same change with the cursor left where it is.
    await page.evaluate((t) => __qubero.doc.setKsyTemplate(t), ksy(4, one.length)); await settle(page, 400);
    await page.evaluate(() => __qubero.view.setCursor(10)); await settle(page, 400);
    await page.evaluate((t) => __qubero.doc.setKsyTemplate(t), ksy(4 + one.length, two.length)); await settle(page, 500);
    assert.deepEqual([(await text(page)).join(""), (await state(page)).link.decoded], ["SECOND one here, SECOND one", []], "the second stream is shown, and the cursor in front of it marks nothing");
    await done(page);
  });

  // ---- a pick in the pane changes neither its content nor the keyboard ----

  await section("picks", async () => {
    const stays = async (page, name, press) => {
      const was = await state(page);
      assert.equal(was.says, null, `${name}: ${was.says}`);
      await press(); await settle(page, 400);
      const s = await state(page);
      assert.deepEqual([s.showing, s.made, s.focus], [was.showing, was.made, "pane"], name);
      // Nor does an edit taken back from the toolbar, which moves no cursor.
      await page.evaluate(() => { const d = __qubero.doc; d.replaceAt(d.lengthBytes - 1, 1, d.read(d.lengthBytes - 1, 1).bytes); }); await settle(page, 400);
      await page.locator('button[title^="Undo"]').first().click(); await settle(page, 400);
      assert.equal((await state(page)).showing, was.showing, `${name}, after an undo`);
      return s;
    };
    const middle = (page, sel) => async () => { const c = await page.evaluate((sel) => { const r = __qubero.decoded.el.querySelector(sel).getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; }, sel); await page.mouse.click(...c); };
    // A JPEG, made by the browser.
    const maker = await browser.newPage();
    const jpeg = Buffer.from(await maker.evaluate(async () => { const c = document.createElement("canvas"); c.width = 64; c.height = 48; const g = c.getContext("2d"), f = g.createLinearGradient(0, 0, 64, 48); f.addColorStop(0, "red"); f.addColorStop(1, "blue"); g.fillStyle = f; g.fillRect(0, 0, 64, 48); g.fillStyle = "#fff"; g.fillText("Qubero", 8, 30); return (await new Promise((r) => c.toBlob(r, "image/jpeg", 0.8))).arrayBuffer().then((b) => [...new Uint8Array(b)]); }));
    await maker.close();
    for (const from of ["header", "scan"]) {
      const page = await open(serve("t.jpg", jpeg));
      await page.waitForTimeout(600);
      const scan = await page.evaluate(() => { const v = __qubero.decoded; return v.doc.lengthBytes - 200; });
      await clickByte(page, from === "header" ? 3 : scan); await settle(page, 400);
      assert.equal((await state(page)).showing, "picture", `the cursor in the JPEG's ${from}`);
      const s = await stays(page, `a JPEG, from its ${from}`, middle(page, "canvas"));
      assert.equal(s.link.origin, "decoded");
      assert.ok(s.link.stored.length > 0 && s.marked.length > 0, "the bits of the block are marked");
      // The mark is round the part of the picture that was pressed.
      const [box, c] = await page.evaluate(() => { const b = __qubero.decoded.markBox(), r = __qubero.decoded.el.querySelector("canvas").getBoundingClientRect(); return [b && [b.left, b.top, b.right, b.bottom], [r.x + r.width / 2, r.y + r.height / 2]]; });
      assert.ok(box !== null && box[0] <= c[0] && box[2] >= c[0] && box[1] <= c[1] && box[3] >= c[1], `lit ${box}, pressed ${c}`);
      await done(page);
    }
    {
      const page = await open("/samples/tiny.png");
      await clickByte(page, 0x10);
      await stays(page, "a PNG", middle(page, "canvas"));
      await done(page);
    }
    {
      const page = await open(serve("png.zip", makeZip([["p.png", sample("tiny.png")], ["t.txt", Buffer.from("hello hello\n")]])));
      await clickByte(page, 50); await page.waitForTimeout(500);
      await stays(page, "a PNG in a ZIP", middle(page, "canvas"));
      await done(page);
    }
    {
      const page = await open("/samples/notes.zip");
      await clickByte(page, 0x54);
      await stays(page, "text", () => clickChar(page, 25));
      await done(page);
    }
    {
      const page = await open(serve("raw.zip", makeZip([["raw.bin", Buffer.from(Array.from({ length: 300 }, (_, i) => (i * i * 7) & 255))]])));
      await clickByte(page, 60);
      await stays(page, "hex rows", () => clickInner(page, 17));
      await done(page);
    }
    {
      const page = await open("/samples/notes.sqlite");
      await clickByte(page, 0xfb0);
      await stays(page, "a table", middle(page, ".tbl-row .tbl-cell:not(button)"));
      await done(page);
    }
  });

  // ---- both sides name the same bytes ----

  await section("pixels", async () => {
    const palette = Buffer.from(Array.from({ length: 48 }, (_, i) => (i * 53) & 255));
    for (const [name, shape] of [
      ["2 bits a pixel", { w: 13, h: 11, depth: 2, colour: 3, interlaced: false, palette: palette.subarray(0, 12), at: (x, y) => [(x * 3 + y * 5 + ((x * y) >> 2)) & 3] }],
      ["4 bits a pixel", { w: 13, h: 11, depth: 4, colour: 3, interlaced: false, palette, at: (x, y) => [(x * 7 + y * 5 + x * y) & 15] }],
      ["interlaced", { w: 19, h: 13, depth: 8, colour: 2, interlaced: true, at: (x, y) => [(x * 13) & 255, (y * 19) & 255, (x * y * 7) & 255] }],
      ["interlaced, 2 bits a pixel", { w: 19, h: 13, depth: 2, colour: 3, interlaced: true, palette: palette.subarray(0, 12), at: (x, y) => [(x * 3 + y * 5 + ((x * y) >> 2)) & 3] }],
    ]) {
      const { file, pixels } = makePng(shape);
      const idat = file.indexOf("IDAT", 0, "latin1") + 4, size = file.readUInt32BE(idat - 8);
      const link = links(file.subarray(idat + 2, idat + size), idat + 2);
      const page = await open(serve("p.png", file));
      await clickByte(page, idat + 4); await page.waitForTimeout(400);
      assert.equal((await state(page)).showing, "picture", name);
      const lit = () => page.evaluate(() => __qubero.decoded.selectionOverride()?.path.at(-1) ?? null);
      let checked = 0;
      for (let b = idat + 2; b < idat + size - 4; b += size > 200 ? 7 : 1) {
        await page.evaluate((b) => __qubero.view.setCursor(b), b); await settle(page, 30);
        const got = link.bit(b * 8).flatMap(([p, q]) => Array.from({ length: q - p }, (_, i) => p + i));
        const want = pixels.filter((p) => got.some((i) => i >= p.from && i < p.to)).map((p) => p.i);
        const is = await lit();
        assert.ok(want.length === 0 ? is === null : want.includes(is), `${name}, byte ${b}: pixel ${is} is lit, and its bits made ${want}`);
        if (want.length > 0) checked++;
      }
      // Press pixels, then put the file's cursor on the bits each was made
      // from: a pixel of the same byte is lit both ways.
      const c = await page.evaluate(() => { const r = __qubero.decoded.el.querySelector("canvas").getBoundingClientRect(); return [r.x, r.y, r.width, r.height]; });
      for (let k = 0; k < 12; k++) {
        await page.mouse.click(c[0] + c[2] * (0.25 + 0.055 * k), c[1] + c[3] * (0.1 + ((k * 5) % 12) * 0.065)); await settle(page, 60);
        const p = await lit(), s = await state(page);
        assert.equal(s.link.origin, "decoded");
        const mine = pixels.find((q) => q.i === p);
        assert.deepEqual(s.link.stored, link.drawn(mine.from, mine.to), `${name}: pixel ${p}`);
        await page.evaluate((b) => { __qubero.view.setBitCursor(0); __qubero.view.setBitCursor(b); }, s.bit); await settle(page, 60);
        const back = await lit();
        const made = link.bit(s.bit).flatMap(([a, z]) => Array.from({ length: z - a }, (_, i) => a + i));
        assert.ok(made.some((i) => { const q = pixels.find((q) => q.i === back); return q !== undefined && i >= q.from && i < q.to; }), `${name}: pixel ${p} and back to ${back}`);
      }
      console.log("  ", name, checked, "bytes of the file, 12 pixels");
      await done(page);
    }
  });

  await section("characters", async () => {
    const line = "naïve €uro 日本 🙂 end", plain = Buffer.from(line + "\r\nnext\n"), wide = Buffer.concat([Buffer.from([0xff, 0xfe]), Buffer.from(line + "\r\nnext\n", "utf16le")]), big = Buffer.from(wide).swap16();
    const file = makeZip([["utf8.txt", plain], ["le.txt", wide], ["be.txt", big]]);
    for (const [i, e] of entries(file).entries()) {
      const link = links(file.subarray(e.data, e.data + e.size), e.data), front = i === 0 ? 0 : 2;
      const page = await open(serve("wide.zip", file));
      await clickByte(page, e.data + 3); await page.waitForTimeout(300);
      assert.deepEqual((await text(page)).slice(0, 2).map((t) => t.replace("\ufeff", "")), [line, "next"], `${e.name} reads as text`);
      const enc = i === 0 ? (c) => Buffer.from(c) : (c) => Buffer.from(c, "utf16le");
      // The mark at the front of a UTF-16 text is a character of the row where
      // the view draws it.
      const lead = [...(await text(page))[0]].length - [...line].length;
      for (const k of [0, 2, 6, 11, 14, 16]) {
        const at = front + enc([...line].slice(0, k).join("")).length, width = enc([...line][k]).length;
        assert.equal(await clickCodePoint(page, 0, k + lead), [...line][k]);
        const s = await state(page);
        assert.deepEqual([s.link.decoded, s.link.stored], [[[at, at + width]], link.drawn(at, at + width)], `${e.name}: ${[...line][k]}`);
      }
      await done(page);
    }
  });

  await section("stored", async () => {
    // Stored entries: one byte of the content is one byte of the file.
    const plain = Buffer.from("A stored entry is the file's own bytes. ".repeat(7) + "naïve\n"), raw = Buffer.from(Array.from({ length: 300 }, (_, i) => (i * i * 7 + (i >> 3)) & 255));
    const file = makeZip([["a.txt", plain, true], ["raw.bin", raw, true]]);
    const [a, b] = entries(file);
    const page = await open(serve("stored.zip", file));
    await clickByte(page, a.data + 40);
    let s = await state(page);
    assert.deepEqual([s.link.decoded, s.text], [[[40, 41]], "A"]);
    await clickChar(page, 25); s = await state(page);
    assert.deepEqual([s.link.decoded, s.link.stored, s.marked], [[[25, 26]], [[(a.data + 25) * 8, (a.data + 26) * 8]], [a.data + 25]]);
    await clickByte(page, b.data + 9); await page.waitForTimeout(200);
    await clickInner(page, 33); s = await state(page);
    assert.deepEqual([s.link.decoded, s.link.stored], [[[33, 34]], [[(b.data + 33) * 8, (b.data + 34) * 8]]]);
    await done(page);
  });

  // ---- the pane's own width, and Escape ----

  await section("width", async () => {
    const page = await open("/samples/notes.zip", { width: 1700 });
    await clickByte(page, 0x54); await clickChar(page, 10);
    const [from, to] = await page.evaluate(() => [T.char(10), T.char(30)]);
    await page.mouse.move(from.x, from.y); await page.mouse.down(); await page.mouse.move(to.x, to.y, { steps: 4 }); await settle(page, 60); await page.mouse.up(); await settle(page, 100);
    const was = await state(page);
    assert.ok(was.link.decoded[0][1] - was.link.decoded[0][0] >= 19, JSON.stringify(was.link));
    const same = async (what) => { await settle(page, 300); const s = await state(page); assert.deepEqual([s.link, s.text.length > 0, s.made], [was.link, true, was.made], what); };
    const h = await page.evaluate(() => { const r = document.querySelector(".dp-gutter-handle").getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; });
    await page.mouse.move(...h); await page.mouse.down(); await page.mouse.move(h[0] - 60, h[1], { steps: 5 }); await page.mouse.up(); await same("the handle dragged");
    await page.setViewportSize({ width: 1600, height: 900 }); await same("a narrower window");
    await page.setViewportSize({ width: 1100, height: 900 }); await settle(page, 300);
    assert.equal((await state(page)).shown, false);
    await page.setViewportSize({ width: 1700, height: 900 }); await same("folded for want of room and opened again");
    // Moved while it was folded: it follows once it is back.
    await page.setViewportSize({ width: 1100, height: 900 }); await settle(page, 300);
    await page.evaluate(() => __qubero.view.setCursor(0x60)); await page.setViewportSize({ width: 1700, height: 900 }); await settle(page, 300);
    const s = await state(page);
    assert.deepEqual([s.link.origin, s.link.stored], ["stored", [[0x60 * 8, 0x60 * 8 + 1]]]);
    await done(page);
  });

  await section("escape", async () => {
    const file = makeZip([["raw.bin", Buffer.from(Array.from({ length: 300 }, (_, i) => (i * i * 7) & 255))], ["t.txt", Buffer.from("alpha beta gamma delta\n".repeat(3))]]);
    const [raw, txt] = entries(file);
    const page = await open(serve("esc.zip", file));
    for (const [e, press, clears] of [[raw, clickInner, true], [txt, clickChar, false]]) {
      const link = links(file.subarray(e.data, e.data + e.size), e.data);
      await clickByte(page, e.data + 4); await page.waitForTimeout(200);
      await press(page, 5);
      for (let i = 0; i < 4; i++) await page.keyboard.press("Shift+ArrowRight");
      await settle(page, 100);
      let s = await state(page);
      const [from, to] = s.link.decoded[0];
      assert.ok(to - from >= 4, JSON.stringify(s.link));
      await page.keyboard.press("Escape"); await settle(page, 100);
      s = await state(page);
      assert.equal(s.focus, "pane");
      const [[a, b]] = s.link.decoded;
      // The text view keeps its selection, and then the link stays as well.
      const selected = clears ? 1 : s.text.length;
      assert.ok(b - a === selected && a >= from && b <= to + 1, `what is linked after Escape is what is selected, ${selected}: ${JSON.stringify(s.link)}`);
      assert.deepEqual([s.link.stored, s.marked], [link.drawn(a, b), bytesOf(link.drawn(a, b)).filter((x, i, l) => l.indexOf(x) === i)]);
    }
    await done(page);
  });
} finally {
  await browser.close();
}
