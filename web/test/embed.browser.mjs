// The page as a viewer in another app's iframe (`/?embed`, see src/embed.ts),
// driven the way a host page drives it: wait for the ready message, then call
// `qubero.openBytes` from the parent with the parent's own array.
//
//   cd web
//   PORT=17281 npm run dev
//   PLAYWRIGHT_MODULE="file:///.../playwright/index.mjs" \
//   TEST_URL="http://localhost:17281" node test/embed.browser.mjs
import assert from "node:assert/strict";

const { chromium } = await import(process.env.PLAYWRIGHT_MODULE || "playwright");
const base = process.env.TEST_URL || "http://localhost:17272";

// A 540-byte NTAG215 page dump, and a Proxmark3 JSON dump of an NTAG213. Both
// made up: a UID, a few NDEF bytes, and a pattern after them.
const bin = new Uint8Array(540);
bin.set([0x04, 0xd3, 0xa1, 0x88 ^ 0x04 ^ 0xd3 ^ 0xa1, 0x5b, 0x2c, 0x6e, 0x80], 0);
bin.set([0x00, 0x48, 0x00, 0x00, 0xe1, 0x10, 0x3e, 0x00, 0x03, 0x0c, 0xd1, 0x01, 0x08, 0x55, 0x04], 8);
for (let i = 40; i < 520; i++) bin[i] = (i * 7) & 0xff;
const blocks = {};
for (let p = 0; p < 45; p++) blocks[p] = Buffer.from(bin.subarray(p * 4, p * 4 + 4)).toString("hex").toUpperCase();
const json = new TextEncoder().encode(
  JSON.stringify({ Created: "proxmark3", FileType: "mfu", Card: { UID: "04D3A15B2C6E80", Version: "0004040201000F03" }, blocks }, null, 2),
);
const ksy = "meta:\n  id: tag_dump\nseq:\n  - id: uid\n    size: 7\n  - id: rest\n    size-eos: true\n";
const hexpat = "struct Dump { u8 uid[7]; u8 rest[533]; };\nDump dump @ 0x00;\n";

const host = (src) => `<!doctype html><body style="margin:0">
<iframe id="q" src="${src}" style="width:400px;height:700px;border:0;display:block"></iframe>
<script>
const frame = document.getElementById("q");
window.ready = new Promise((r) => addEventListener("message", (e) => {
  if (e.source === frame.contentWindow && e.data?.type === "qubero-ready") r();
}));
window.openIn = (data, opts) =>
  frame.contentWindow.qubero.openBytes(new Uint8Array(data), opts).then(() => "ok", (e) => "rejected: " + e.message);
</script></body>`;

const browser = await chromium.launch({ headless: true });
try {
  const load = async (src) => {
    const page = await browser.newPage({ viewport: { width: 400, height: 700 } });
    page.on("pageerror", (e) => console.log("pageerror:", e.message));
    // The host page is served from the same origin as the editor, as it has to be.
    await page.route(`${base}/__embed-host.html`, (r) => r.fulfill({ body: host(src), contentType: "text/html" }));
    await page.goto(`${base}/__embed-host.html`);
    return { page, frame: await (await page.$("#q")).contentFrame() };
  };
  const { page, frame } = await load("/?embed");
  await page.evaluate(() => window.ready);
  const open = (data, opts) => page.evaluate(({ data, opts }) => window.openIn(data, opts), { data: Array.from(data), opts });
  // What is on screen once the template sniffed in the background has had its
  // say, which is what a given template must survive.
  const state = async () => {
    await page.waitForTimeout(1500);
    return frame.evaluate(() => ({
      embed: document.documentElement.classList.contains("embed"),
      welcome: document.querySelector(".welcome") !== null,
      pages: document.querySelectorAll(".tabpage").length,
      template: document.querySelector(".tb-tmpl")?.dataset.template ?? null,
      file: document.querySelector(".tb-file")?.textContent ?? null,
      collapsed: document.querySelector(".panel-right")?.classList.contains("is-collapsed") ?? null,
      shown: [".tb-open", ".tb-save"].filter((s) => (document.querySelector(s)?.offsetWidth ?? 0) > 0),
    }));
  };

  let s = await state();
  assert.equal(s.embed, true);
  assert.equal(s.welcome, false, "the start screen is not shown");
  assert.equal(s.pages, 0);

  assert.equal(await open(bin, { name: "hf-mfu-04D3A15B2C6E80-dump.bin" }), "ok");
  s = await state();
  assert.equal(s.pages, 1);
  assert.ok(s.file.startsWith("hf-mfu-04D3A15B2C6E80-dump.bin"), s.file);
  assert.equal(s.template, "");
  assert.equal(s.collapsed, true, "the sidebar starts folded");
  assert.deepEqual(s.shown, [], "Open and Save as are hidden");

  assert.equal(await open(json, { name: "dump.json" }), "ok");
  assert.equal((await state()).template, "proxmark-mfu", "sniffed as usual with no template given");

  // At phone widths the template chip is on screen in full, nothing in the
  // toolbar scrolls sideways, and More shows the rest.
  const toolbarAt = async (width) => {
    await page.evaluate((w) => (document.getElementById("q").style.width = `${w}px`), width);
    await page.waitForTimeout(300);
    return frame.evaluate(() => {
      const bar = document.querySelector(".toolbar");
      const chip = document.querySelector(".tb-tmpl").getBoundingClientRect();
      const box = (sel) => document.querySelector(sel)?.getBoundingClientRect().width ?? 0;
      return {
        height: bar.offsetHeight,
        sideways: bar.scrollWidth - bar.clientWidth,
        chipInside: chip.left >= 0 && chip.right <= innerWidth && chip.width > 0,
        chipCut: document.querySelector(".tb-tmpl").scrollHeight > document.querySelector(".tb-tmpl").clientHeight + 1,
        gotoShown: box(".tb-gotobox") > 0,
        fold: document.querySelector(".panel-right .panel-toggle").offsetHeight,
        history: [...document.querySelectorAll(".tb-main-row .icon-btn")].filter((b) => b.offsetWidth > 0).length,
      };
    });
  };
  for (const width of [360, 375, 400]) {
    const t = await toolbarAt(width);
    assert.equal(t.sideways, 0, `nothing scrolls sideways at ${width} px`);
    assert.ok(t.chipInside, `the template chip is in view at ${width} px`);
    assert.equal(t.chipCut, false, `the template name is not cut off at ${width} px`);
    assert.ok(t.height <= 110, `the toolbar is ${t.height} px high at ${width} px`);
    assert.equal(t.gotoShown, false, `Go to offset waits behind More at ${width} px`);
    assert.ok(t.fold >= 44, `the folded At cursor bar is ${t.fold} px high, under 44, at ${width} px`);
    await frame.click(".tb-more-toggle");
    assert.equal((await toolbarAt(width)).gotoShown, true, `More shows Go to offset at ${width} px`);
    // The file type dialog fits the frame rather than opening scrolled sideways.
    await frame.click(".tb-info");
    await page.waitForTimeout(200);
    const dlg = await frame.evaluate(() => {
      const d = document.querySelector(".dlg-filetype");
      const right = d.getBoundingClientRect().right;
      const tables = [...d.querySelectorAll(".dlg-sigs")];
      return {
        open: d.open,
        sideways: d.scrollWidth - d.clientWidth,
        scrolled: d.scrollLeft,
        tableSideways: Math.max(0, ...tables.map((t) => t.scrollWidth - t.clientWidth)),
        linksInside: [...d.querySelectorAll(".dlg-sigs a")].every((a) => a.getBoundingClientRect().right <= right),
      };
    });
    assert.deepEqual(
      dlg,
      { open: true, sideways: 0, scrolled: 0, tableSideways: 0, linksInside: true },
      `the file type dialog and its matches fit at ${width} px`,
    );
    await frame.press(".dlg-filetype", "Escape");
    await frame.click(".tb-more-toggle");
  }

  // A host's short name for the template keeps the chip on one line. The chip
  // grows rather than scrolls, so lines are counted from the text's own boxes.
  const chip = () =>
    frame.evaluate(() => {
      const c = document.querySelector(".tb-tmpl");
      const r = document.createRange();
      r.selectNodeContents(c);
      return {
        value: c.dataset.template,
        text: c.textContent,
        lines: new Set([...r.getClientRects()].map((b) => Math.round(b.top))).size,
        title: c.title,
        aria: c.getAttribute("aria-label"),
        current: document.querySelector(".set-current")?.textContent ?? null,
      };
    });
  // The first row matching the search that is not the template in use.
  const pickInDialog = async (query) => {
    await frame.click(".tb-tmpl");
    await frame.fill(".set-search", query);
    await frame.locator(".set-results .set-row:not(:has(.set-tag))", { hasText: new RegExp(query, "i") }).first().click();
    await page.waitForTimeout(500);
    if (await frame.evaluate(() => document.querySelector(".settings-dlg").open)) await frame.press(".settings-dlg", "Escape");
  };
  assert.equal(await open(json, { name: "dump.json", templateLabel: "NTAG215 dump" }), "ok");
  await state();
  const full = "Proxmark3 Ultralight or NTAG dump";
  for (const width of [360, 375, 400]) {
    await toolbarAt(width);
    const c = await chip();
    assert.equal(c.value, "proxmark-mfu");
    assert.equal(c.text, "Template: NTAG215 dump", `the chip shows the host's label at ${width} px`);
    assert.equal(c.lines, 1, `the labelled chip is one line at ${width} px`);
  }
  let c = await chip();
  assert.ok(c.title.startsWith(`Template: ${full}.`), c.title);
  assert.equal(c.aria, `Template: NTAG215 dump (${full})`);
  assert.equal(c.current, `Current template: ${full}`, "the dialog names the template in full");
  // Another template shows its own name; the first one back shows the label.
  await pickInDialog("json");
  c = await chip();
  assert.notEqual(c.value, "proxmark-mfu", "another template was picked");
  assert.equal(c.text, c.current.replace("Current template: ", "Template: "), "the chip names the picked template");
  assert.equal(c.aria, null);
  await pickInDialog("ultralight");
  c = await chip();
  assert.equal(c.value, "proxmark-mfu");
  assert.equal(c.text, "Template: NTAG215 dump", "the template opened with shows the label again");
  // Still one line once an edit brings Undo and Redo into the row.
  const firstCell = () =>
    frame.evaluate(() => {
      const c = [...document.querySelectorAll(".workspace *")].find(
        (e) => e.childElementCount === 0 && /^[0-9a-f]{2}$/.test(e.textContent ?? "") && e.getBoundingClientRect().width > 0,
      );
      const r = c.getBoundingClientRect();
      return { x: r.x + r.width / 2, y: r.y + r.height / 2 };
    });
  let at = await firstCell();
  await page.mouse.click(at.x, at.y);
  await page.keyboard.type("7b");
  for (const width of [360, 375, 400]) {
    const t = await toolbarAt(width);
    assert.equal(t.history, 2, "Undo and Redo show after an edit");
    assert.equal((await chip()).lines, 1, `the labelled chip is one line beside Undo and Redo at ${width} px`);
  }
  // The next file opened without a label shows the template's own name.
  assert.equal(await open(json, { name: "dump.json" }), "ok");
  await state();
  assert.equal((await chip()).text, `Template: ${full}`);
  await page.evaluate(() => (document.getElementById("q").style.width = "400px"));

  // A long template name, beside Undo and Redo after an edit, at the narrowest
  // width: still shown whole.
  const long = "Microsoft Windows Portable Executable with resources and debug data";
  assert.equal(await open(bin, { name: "a.bin", template: { hexpat, name: long } }), "ok");
  await state();
  at = await firstCell();
  await page.mouse.click(at.x, at.y);
  await page.keyboard.type("ff");
  const edited = await toolbarAt(360);
  assert.equal(edited.history, 2, "Undo and Redo show after an edit");
  assert.equal(edited.sideways, 0, "nothing scrolls sideways with a long name and Undo shown");
  assert.ok(edited.chipInside && !edited.chipCut, "a long template name is shown whole beside Undo and Redo");
  await page.evaluate(() => (document.getElementById("q").style.width = "400px"));

  assert.equal(await open(json, { name: "dump.json", template: "json" }), "ok");
  assert.equal((await state()).template, "json", "a given template is kept over the sniffed one");

  assert.equal(await open(bin, { name: "a.bin", template: { ksy } }), "ok");
  assert.equal((await state()).template, "tag_dump");

  assert.equal(await open(bin, { name: "a.bin", template: { hexpat, name: "Tag dump" } }), "ok");
  const before = await state();
  assert.equal(before.template, "Tag dump");
  assert.equal(before.pages, 1);

  assert.match(await open(bin, { name: "b.bin", template: "no-such-template" }), /^rejected: /);
  assert.match(await open(bin, { name: "b.bin", template: { ksy: "meta: [" } }), /^rejected: /);
  assert.deepEqual(await state(), before, "a refused template changes nothing on screen");

  await frame.evaluate(() => {
    const dt = new DataTransfer();
    dt.items.add(new File([new Uint8Array(10)], "dropped.bin"));
    for (const type of ["dragenter", "dragover", "drop"]) {
      document.body.dispatchEvent(new DragEvent(type, { dataTransfer: dt, bubbles: true, cancelable: true }));
    }
  });
  assert.deepEqual(await state(), before, "a dropped file is ignored");

  const plain = await load("/");
  await plain.page.waitForTimeout(1500);
  assert.deepEqual(
    await plain.frame.evaluate(() => ({
      embed: document.documentElement.classList.contains("embed"),
      welcome: document.querySelector(".welcome") !== null,
      api: typeof window.qubero,
    })),
    { embed: false, welcome: true, api: "undefined" },
    "the plain page is untouched",
  );
  console.log("embed: ok");
} finally {
  await browser.close();
}
