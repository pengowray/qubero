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
      toolbar: document.querySelector(".toolbar")?.offsetHeight ?? 0,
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
  assert.ok(s.toolbar < 60, `the toolbar is one row, not ${s.toolbar} px`);

  assert.equal(await open(json, { name: "dump.json" }), "ok");
  assert.equal((await state()).template, "proxmark-mfu", "sniffed as usual with no template given");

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
