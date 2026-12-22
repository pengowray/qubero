// Draws the Diagram view's arrows for every template in the chooser and
// measures them. `diagram.browser.mjs` looks closely at five formats; this
// looks at all of them for the faults that only a few have. When it was
// written, those five had no fault and 21 other templates did.
//
// Run it the way the other browser tests are run, against a Vite dev server:
//
//   cd web
//   PLAYWRIGHT_MODULE="file://$(npm root -g)/playwright/index.mjs" \
//   TEST_URL="http://localhost:17279" node test/diagramtemplates.browser.mjs
//
// It takes under a minute with the 6 pages it opens at once; PAGES changes
// that. ONLY=png,elf draws only those templates.
import assert from "node:assert/strict";

import { arrowFaults, measureArrows, readDrawing } from "./arrows.mjs";

const { chromium } = await import(process.env.PLAYWRIGHT_MODULE || "playwright");
const url = process.env.TEST_URL || "http://localhost:17279";
const only = process.env.ONLY?.split(",");

/** Faults that are known and left alone, by template. One that is no longer
 *  found fails the test too, so that it is taken off this list. */
const KNOWN = {
  // Two arrows ELK routed hundreds of units apart, one leaving a row at the
  // height the other arrives at. Neither can be moved far enough.
  parquet: /^two arrows to different places share 3\d\d(\.\d)? units of one line$/,
};

const browser = await chromium.launch({ headless: true });
const began = Date.now();
const faults = [];
const times = [];
const noDiagram = [];
let ids = null;
let next = 0;
let drawn = 0;
let arrows = 0;
let words = 0;

/** Open the app on a few bytes and show its Diagram view. Which file is open
 *  does not matter: the diagram is of the template. */
async function open() {
  const page = await browser.newPage({ viewport: { width: 1400, height: 900 } });
  await page.addInitScript(() => localStorage.setItem("qubero.diagram.mode", "arrows"));
  await page.goto(url);
  const chooser = page.waitForEvent("filechooser");
  await page.getByRole("button", { name: "Open a file", exact: true }).click();
  await (await chooser).setFiles({ name: "x.bin", mimeType: "application/octet-stream", buffer: Buffer.from("Qubero diagram test") });
  await page.waitForSelector(".rp-row, .hv-hex", { timeout: 20000 });
  await page.getByRole("button", { name: "Diagram", exact: true }).click();
  await page.evaluate(() => document.fonts.ready);
  return page;
}

/** Choose a template and wait for its diagram. False when the view says that
 *  the format has no fixed layout to draw, which is true of JSON. */
async function draw(page, id) {
  await page.evaluate(() => {
    for (const b of document.querySelectorAll(".dv-box")) b.dataset.last = "";
  });
  await page.click(".tb-tmpl");
  await page.locator(`.settings-dlg [data-template="${id}"]`).first().dispatchEvent("click");
  await page.keyboard.press("Escape");
  await page.waitForFunction(
    () => {
      const boxes = [...document.querySelectorAll(".dv-box")];
      if (boxes.length === 0 && document.querySelector(".dv-empty")?.checkVisibility()) return true;
      return boxes.length > 0 && boxes.every((b) => b.dataset.last === undefined && b.style.left !== "") && document.querySelector(".is-drawing") === null;
    },
    null,
    { timeout: 40000 },
  );
  if ((await page.locator(".dv-box").count()) === 0) return false;
  // The count of the open file draws the same diagram once more, and takes the
  // arrows away while it does. A diagram may also have no arrows at all.
  await page.waitForFunction(() => document.querySelector(".dv-edge") !== null, null, { timeout: 700 }).catch(() => {});
  return true;
}

async function work() {
  const page = await open();
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  if (ids === null) {
    await page.click(".tb-tmpl");
    await page.waitForSelector(".settings-dlg [data-template]");
    const found = await page.evaluate(() => [...document.querySelectorAll(".settings-dlg [data-template]")].map((r) => r.dataset.template));
    await page.keyboard.press("Escape");
    ids ??= [...new Set(found)].filter((id) => id !== "" && (only === undefined || only.includes(id)));
  }
  while (next < ids.length) {
    const id = ids[next++];
    const from = Date.now();
    try {
      if (!(await draw(page, id))) {
        noDiagram.push(id);
        continue;
      }
      const m = measureArrows(await readDrawing(page));
      drawn++;
      arrows += m.arrows;
      words += m.words;
      const known = KNOWN[id];
      const wrong = [...arrowFaults(m), ...errors.splice(0)];
      for (const w of wrong) if (known === undefined || !known.test(w)) faults.push(`${id}: ${w}`);
      if (known !== undefined && !wrong.some((w) => known.test(w))) faults.push(`${id}: its known fault is gone, so take it off the list in this test`);
    } catch (e) {
      faults.push(`${id}: not drawn. ${String(e.message ?? e).split("\n")[0]}`);
    }
    times.push([Date.now() - from, id]);
  }
  await page.close();
}

/** A template is drawn the same whichever one was shown before it. TIFF and PEF
 *  share their structures, so a file that is neither gives both the same count,
 *  and PEF once kept the 29 boxes that its count should have taken away. */
async function sameAfterAnother() {
  const page = await open();
  const boxes = [];
  for (const before of ["pnm", "tiff"]) {
    await draw(page, before);
    await page.waitForTimeout(500);
    await draw(page, "pef");
    // The boxes are taken away when the count is in, which is a second drawing.
    await page.waitForTimeout(1000);
    boxes.push(await page.locator(".dv-box").count());
  }
  if (boxes[0] !== boxes[1]) faults.push(`pef: ${boxes[0]} boxes after pnm, ${boxes[1]} after tiff`);
}

try {
  await Promise.all(Array.from({ length: Number(process.env.PAGES || 6) }, work));
  await sameAfterAnother();
} finally {
  await browser.close();
}
times.sort((a, b) => b[0] - a[0]);
console.log(`${drawn} of ${ids.length} templates drawn, ${arrows} arrows, ${words} labels, in ${Math.round((Date.now() - began) / 1000)} s`);
console.log(`${noDiagram.length} have no diagram: ${noDiagram.join(", ")}`);
console.log(`slowest: ${times.slice(0, 5).map(([ms, id]) => `${id} ${(ms / 1000).toFixed(1)} s`).join(", ")}`);
assert(ids.length > 0, "no templates to draw");
assert.deepEqual(faults, [], `${faults.length} faults`);
