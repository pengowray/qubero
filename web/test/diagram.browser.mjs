// The Diagram view over a real file, drawn, measured and photographed.
//
// Run against a Vite dev server. PLAYWRIGHT_MODULE can point to a bundled
// Playwright installation; TEST_URL must say localhost, not 127.0.0.1, since
// vite binds IPv6 and refuses the IPv4 address.
//
//   cd web
//   PLAYWRIGHT_MODULE="file:///C:/Users/pengo/AppData/Roaming/npm/node_modules/playwright/index.mjs" \
//   TEST_URL="http://localhost:17279" node test/diagram.browser.mjs
//
// OUT_DIR is where the screenshots go. The sample collection is found beside
// the checkout, or wherever QUBERO_SAMPLES names.
import assert from "node:assert/strict";
import { mkdir, readFile } from "node:fs/promises";
import { basename, join } from "node:path";

import { assertArrows, measureArrows, readDrawing } from "./arrows.mjs";
import { samplesDir } from "./samples.mjs";
import { assertTracing } from "./tracing.mjs";

const { chromium } = await import(process.env.PLAYWRIGHT_MODULE || "playwright");
const samples = samplesDir();
if (samples === null) {
  console.log("skipped: no sample collection. Put `qubero-samples` beside this checkout, or point QUBERO_SAMPLES at it.");
  process.exit(0);
}
const outDir = process.env.OUT_DIR || new URL("out", import.meta.url).pathname.replace(/^\//, "");
await mkdir(outDir, { recursive: true });

// One drawing per format, because each exercises a different shape: PNG is a
// chunk switch with a case per type, ELF a header pointing at two tables, WAV
// the format whose ID3 frames used to be drawn ninety-six times over, ISO 9660
// a box with several type edges leaving it at once, and JPEG the figure the
// strip mode is modelled on, whose segment body is a choice of two dozen types
// and so the one drawing where a box opens onto a rail rather than a funnel.
//
// `template` picks the format from the toolbar rather than relying on a sample
// that happens to sniff as it. The diagram is a picture of the template, so
// which file is open only has to be a file.
const cases = [
  { file: join(samples, "pico8/p8png-test.p8.png"), shot: "diagram.png", fitShot: "diagram-fit.png", darkShot: "diagram-dark.png", pick: true },
  { file: join(samples, "elf/busybox-x86_64"), shot: "diagram-elf.png", fitShot: "diagram-elf-fit.png" },
  { file: join(samples, "wav/pcm-s16le-stereo-44100.wav"), template: "wav", shot: "diagram-wav.png", fitShot: "diagram-wav-fit.png" },
  { file: join(samples, "cdrom/hello-mode1.bin"), template: "iso9660", shot: "diagram-iso.png", fitShot: "diagram-iso-fit.png" },
  { file: join(samples, "jpeg/libjpeg-turbo-testorig-baseline.jpg"), shot: "diagram-jpeg.png", fitShot: "diagram-jpeg-fit.png", rail: true },
];

/** Whether any of the first box or strip, which is the root type, is in the
 *  window. */
const firstInView = (page, what) =>
  page.evaluate((what) => {
    const r = document.querySelector(what)?.getBoundingClientRect();
    const b = document.querySelector(".dv-board").getBoundingClientRect();
    return r !== undefined && r.right > b.left && r.left < b.right && r.bottom > b.top && r.top < b.bottom;
  }, what);

const browser = await chromium.launch({ headless: true });
try {
  for (const c of cases) {
    const page = await browser.newPage({ viewport: { width: 1400, height: 900 } });
    const errors = [];
    page.on("pageerror", (e) => errors.push(e.message));
    await page.goto(process.env.TEST_URL || "http://localhost:17279");
    // The app takes a file through a picker or a drop; the picker is the one a
    // browser tool can drive.
    const chooser = page.waitForEvent("filechooser");
    await page.getByRole("button", { name: "Open a file", exact: true }).click();
    await (await chooser).setFiles({ name: basename(c.file), buffer: await readFile(c.file) });
    await page.waitForSelector(".rp-row, .hv-hex", { timeout: 20000 });
    if (c.template !== undefined) {
      // The template chip opens the settings dialog, whose list has a row per template.
      await page.click(".tb-tmpl");
      await page.click(`.settings-dlg [data-template="${c.template}"]`);
      await page.keyboard.press("Escape");
      await page.waitForTimeout(600);
    }
    await page.getByRole("button", { name: "Diagram", exact: true }).click();
    // Strips are the default; the arrows are measured first.
    await page.waitForSelector(".dv-mode", { timeout: 20000 });
    await page.selectOption(".dv-mode", "arrows");
    await page.waitForSelector(".dv-box", { timeout: 20000 });
    // The layout runs once the boxes are measured, so wait for it to have put
    // them somewhere rather than photographing a pile at the origin.
    await page.waitForFunction(() => {
      const boxes = [...document.querySelectorAll(".dv-box")];
      return boxes.length > 1 && new Set(boxes.map((b) => b.style.left)).size > 1;
    }, { timeout: 20000 });
    // The fonts settle in a rebuild of their own; measuring before that would
    // measure the fallback font's rows. The layout runs in a worker, so the
    // boxes are on screen before the arrows are: wait for the arrows too, and
    // for the picture to stop changing, before measuring any of it.
    await page.evaluate(() => document.fonts.ready);
    // Settled, not merely started: the census arriving and the fonts loading
    // each set the whole picture off again, and the layout runs in a worker, so
    // a count taken the moment the first arrows appear is a count of a drawing
    // about to be thrown away.
    let was = -1;
    for (let tries = 0; tries < 60; tries++) {
      await page.waitForTimeout(500);
      const now = await page.evaluate(() => document.querySelectorAll(".dv-edge path").length);
      if (now > 0 && now === was) break;
      was = now;
    }
    const found = await page.evaluate(() => {
      const boxes = [...document.querySelectorAll(".dv-box")];
      const rows = [...document.querySelectorAll(".dv-row")];
      const edges = [...document.querySelectorAll(".dv-edge path")];
      const stage = document.querySelector(".dv-stage");
      return {
        boxes: boxes.length,
        rows: rows.length,
        edges: edges.length,
        pickable: document.querySelectorAll(".dv-box:first-of-type .dv-row.is-goable").length,
        note: document.querySelector(".dv-note")?.textContent ?? "",
        stage: stage === null ? null : [stage.style.width, stage.style.height],
        overlaps: overlapping(boxes),
        // What the census put on the drawing: how many boxes the file has none
        // of, how many carry a count, and the biggest count shown.
        unusedBoxes: document.querySelectorAll(".dv-box.is-unused").length,
        badges: document.querySelectorAll(".dv-count").length,
        goable: document.querySelectorAll(".is-goable").length,
        status: document.querySelector(".dv-status")?.textContent ?? "",
      };

      // Two boxes sharing any of the same pixels. The layout places them in
      // layers, so any overlap at all is the layout having failed rather than a
      // matter of taste.
      function overlapping(boxes) {
        const r = boxes.map((b) => ({
          l: parseFloat(b.style.left),
          t: parseFloat(b.style.top),
          w: b.offsetWidth,
          h: b.offsetHeight,
        }));
        let n = 0;
        for (let i = 0; i < r.length; i++) {
          for (let j = i + 1; j < r.length; j++) {
            const a = r[i];
            const b = r[j];
            if (a.l < b.l + b.w && b.l < a.l + a.w && a.t < b.t + b.h && b.t < a.t + a.h) n++;
          }
        }
        return n;
      }
    });
    Object.assign(found, measureArrows(await readDrawing(page)));
    await page.screenshot({ path: join(outDir, c.shot) });
    // When the count finishes, the boxes for cases this file does not have are
    // taken away and the rest close up. The root type starts in view and has to
    // stay there: on ELF it once moved out of the window with everything else.
    await page.waitForFunction(() => !/^Counting/.test(document.querySelector(".dv-status")?.textContent ?? ""), null, { timeout: 30000 });
    await page.waitForTimeout(500);
    assert(await firstInView(page, ".dv-box"), "the root type is out of view once the file is counted");
    // The toggle: the drawing is of the format, and this narrows it to the part
    // this file is an example of. Photographed both ways, because which of the
    // two a reader is looking at is the thing that must never be in doubt.
    const onlyShot = c.shot.replace(".png", "-only.png");
    const before = found.boxes;
    await page.locator(".dv-only input").check();
    await page.waitForTimeout(400);
    const after = await page.evaluate(() => ({
      boxes: document.querySelectorAll(".dv-box").length,
      edges: document.querySelectorAll(".dv-edge path").length,
    }));
    await page.screenshot({ path: join(outDir, onlyShot) });
    await page.locator(".dv-only input").uncheck();
    await page.waitForTimeout(400);
    console.log(`  only-what-this-file-has: ${before} boxes -> ${after.boxes}, ${after.edges} edges`);
    assert(after.boxes <= before, "the toggle drew more boxes rather than fewer");
    assert(after.boxes >= 1, "the toggle hid everything");

    // A close-up of the busiest channel: the place where several arrows leave
    // one box at once, which is where a bundle would show and where the lanes
    // have to be readable one at a time.
    //
    // Fit first so everything is on screen and the busy place can be found,
    // then zoom into it the way a reader would, with the wheel over it, so what
    // is photographed is what the view actually does rather than a transform
    // the test wrote itself.
    await page.getByRole("button", { name: "Fit", exact: true }).click();
    await page.waitForTimeout(200);
    const aim = await page.evaluate(() => {
      // The box the most arrows leave, and where its right edge is on screen.
      // Aimed at a box rather than at a channel: a channel's middle can be
      // empty space under the drawing, and what is worth looking at is the
      // place the lines come from.
      const stage = document.querySelector(".dv-stage");
      if (stage === null) return null;
      const k = new DOMMatrixReadOnly(getComputedStyle(stage).transform).a || 1;
      const sr = stage.getBoundingClientRect();
      const starts = [];
      for (const path of document.querySelectorAll(".dv-edge path")) {
        const m = /^M ([-\d.]+) ([-\d.]+)/.exec((path.getAttribute("d") || "").replace(/\s+/g, " "));
        if (m !== null) starts.push({ x: +m[1], y: +m[2] });
      }
      let best = null;
      for (const b of document.querySelectorAll(".dv-box")) {
        const left = parseFloat(b.style.left);
        const right = left + b.offsetWidth;
        const mine = starts.filter((s) => Math.abs(s.x - right) < 2 || Math.abs(s.x - left) < 2);
        if (mine.length > 1 && (best === null || mine.length > best.mine.length)) best = { b, mine };
      }
      if (best === null) return null;
      const q = best.b.getBoundingClientRect();
      const mid = best.mine.reduce((a, s) => a + s.y, 0) / best.mine.length;
      return { x: q.right, y: sr.top + mid * k, count: best.mine.length };
    });
    if (aim !== null) {
      await page.mouse.move(aim.x, aim.y);
      for (let i = 0; i < 10; i++) await page.mouse.wheel(0, -120);
      await page.waitForTimeout(300);
      const board = await page.locator(".dv-board").boundingBox();
      const clip = {
        x: Math.max(board.x, aim.x - 420),
        y: Math.max(board.y, aim.y - 300),
        width: Math.min(840, board.x + board.width - Math.max(board.x, aim.x - 420)),
        height: Math.min(600, board.y + board.height - Math.max(board.y, aim.y - 300)),
      };
      await page.screenshot({ path: join(outDir, c.shot.replace(".png", "-close.png")), clip });
    }
    // And the whole thing at once, which is the other half of what the view
    // offers and the half a screenshot of one corner cannot show.
    await page.getByRole("button", { name: "Fit", exact: true }).click();
    await page.screenshot({ path: join(outDir, c.fitShot) });
    // The same drawing in the dark theme. The boxes are DOM and the arrows are
    // SVG, so both follow `--field-color` and friends; this is the check that
    // nothing in either was written as a fixed colour.
    if (c.darkShot !== undefined) {
      await page.emulateMedia({ colorScheme: "dark" });
      await page.screenshot({ path: join(outDir, c.darkShot) });
      await page.emulateMedia({ colorScheme: "light" });
    }
    // The label says what each arrow that ends there stands for, on hover.
    const hover = await page.evaluate(() => {
      const b = document.querySelector(".dv-board").getBoundingClientRect();
      for (const t of document.querySelectorAll(".dv-edge-label")) {
        const r = t.getBoundingClientRect();
        const [x, y] = [r.x + r.width / 2, r.y + r.height / 2];
        if (x > b.left && x < b.right && y > b.top && y < b.bottom) return { reached: document.elementFromPoint(x, y) === t, title: t.querySelector("title")?.textContent ?? "" };
      }
      return null;
    });
    assert(hover?.reached && hover.title !== "", "a label shows nothing on hover");
    await assertTracing(page);
    // A click on a field of the root type takes the reader to it in the hex
    // view. Only rows a click can reach say so, so this also checks that the
    // ones that cannot are not offering.
    if (c.pick === true) {
      assert(found.pickable > 0, "no row offered to take the reader to the file");
      // A single click marks the row and leaves the reader where they are; the
      // double click is what goes.
      const first = page.locator(".dv-row.is-goable").first();
      await first.click();
      await page.waitForTimeout(300);
      assert(await page.locator('.tb-view.is-on:text-is("Diagram")').count() === 1, "a single click left the diagram");
      assert(await first.evaluate((el) => el.classList.contains("is-selected")), "a single click did not mark the row");
      await first.dblclick();
      await page.waitForSelector('.tb-view.is-on:text-is("Hex")', { timeout: 5000 });
      // And a double click on a row of a type deeper in the file, which is the
      // half the single click cannot reach: it goes to the first one the census
      // found rather than to a field of the root.
      await page.getByRole("button", { name: "Diagram", exact: true }).click();
      await page.waitForSelector(".dv-box", { timeout: 20000 });
      assert(found.goable > 0, "no row offered to go to the first one in the file");
      const deep = page.locator(".dv-row.is-goable").last();
      const before = await page.locator(".hv-offset, .status-offset, footer").first().textContent().catch(() => "");
      await deep.dblclick();
      await page.waitForSelector('.tb-view.is-on:text-is("Hex")', { timeout: 5000 });
      const after = await page.locator(".hv-offset, .status-offset, footer").first().textContent().catch(() => "");
      console.log(`  double-click went from ${JSON.stringify((before ?? "").trim().slice(0, 40))} to ${JSON.stringify((after ?? "").trim().slice(0, 40))}`);
    }
    // The other mode. Same file, same census, same double click: what changes
    // is that the format is drawn as the file is written rather than as the
    // fields decide each other. Checked here rather than in a test of its own
    // because what is worth knowing is that one file gets both pictures.
    // Back to the drawing first: the double click above left the reader in the
    // hex view, which is what it is for.
    await page.getByRole("button", { name: "Diagram", exact: true }).click();
    await page.waitForSelector(".dv-box", { timeout: 20000 });
    await page.selectOption(".dv-mode", "strips");
    await page.waitForSelector(".dv-strip", { timeout: 20000 });
    await page.waitForTimeout(600);
    const strips = await page.evaluate(() => ({
      strips: document.querySelectorAll(".dv-strip").length,
      boxes: document.querySelectorAll(".dv-sbox").length,
      bands: document.querySelectorAll(".dv-band").length,
      funnels: document.querySelectorAll(".dv-funnel").length,
      badges: document.querySelectorAll(".dv-count").length,
      goable: document.querySelectorAll(".is-goable").length,
      // Two strips of one row sharing pixels is the layout having failed: the
      // rows are laid out by hand and nothing else can put one over another.
      overlaps: (() => {
        const at = [...document.querySelectorAll(".dv-strip")].map((e) => ({
          l: parseFloat(e.style.left),
          t: parseFloat(e.style.top),
          w: e.offsetWidth,
          h: e.offsetHeight,
        }));
        let n = 0;
        for (let i = 0; i < at.length; i++) {
          for (let j = i + 1; j < at.length; j++) {
            const a = at[i];
            const b = at[j];
            if (a.l < b.l + b.w && b.l < a.l + a.w && a.t < b.t + b.h && b.t < a.t + a.h) n++;
          }
        }
        return n;
      })(),
      // A funnel drawn from a measurement that was not there is the fault a
      // screenshot cannot show: the line simply is not drawn.
      badPaths: [...document.querySelectorAll(".dv-funnel path")].filter((q) =>
        /NaN|undefined/.test(q.getAttribute("d") || ""),
      ).length,
      widestJoin: Math.max(
        0,
        ...[...document.querySelectorAll(".dv-funnel")].map((g) => g.querySelectorAll("path").length),
      ),
    }));
    await page.screenshot({ path: join(outDir, c.shot.replace(".png", "-strips.png")) });
    // Hiding the types this file does not have closes up the rest, and the root
    // strip has to stay in view here too.
    await page.locator(".dv-only input").check();
    await page.waitForTimeout(400);
    assert(await firstInView(page, ".dv-strip"), "the root strip is out of view once types are hidden");
    await page.locator(".dv-only input").uncheck();
    await page.waitForTimeout(400);
    assert(await firstInView(page, ".dv-strip"), "the root strip is out of view once the hidden types are back");
    if (c.darkShot !== undefined) {
      await page.emulateMedia({ colorScheme: "dark" });
      await page.screenshot({ path: join(outDir, c.darkShot.replace(".png", "-strips.png")) });
      await page.emulateMedia({ colorScheme: "light" });
    }
    console.log(`  strips: ${JSON.stringify(strips)}`);
    assert(strips.strips >= 1, "no strips drawn");
    assert(strips.boxes >= 1, "no field boxes drawn in a strip");
    assert.equal(strips.overlaps, 0, "strips overlap each other");
    assert.equal(strips.badPaths, 0, "a funnel was drawn with a broken path");
    // The rail: one box opening onto two dozen types is drawn as a line over
    // the lot of them with a tick into each, and the check that it is there is
    // that one join holds more lines than a funnel's two.
    if (c.rail === true) assert(strips.widestJoin > 4, `the widest join has ${strips.widestJoin} lines, so no rail was drawn`);
    // The census belongs to the drawing, not to one way of drawing it.
    if (found.badges > 0) assert(strips.badges > 0, "the counts went away with the mode");
    if (found.goable > 0) assert(strips.goable > 0, "nothing offered to go to the file any more");
    // And back, because a reader who tries the other mode and returns should
    // find what they left.
    await page.selectOption(".dv-mode", "arrows");
    await page.waitForSelector(".dv-box", { timeout: 20000 });
    const back = await page.evaluate(() => ({
      boxes: document.querySelectorAll(".dv-box").length,
      strips: document.querySelectorAll(".dv-strip").length,
    }));
    assert(back.boxes >= 1, "the boxes did not come back");
    assert.equal(back.strips, 0, "the strips were left behind on the drawing");

    console.log(basename(c.file), JSON.stringify(found));
    assert.deepEqual(errors, [], `page errors for ${c.file}`);
    assert(found.boxes >= 1, "no boxes drawn");
    assert(found.rows >= 1, "no field rows drawn");
    assert(found.edges >= 1, "no edges drawn");
    assert.equal(found.overlaps, 0, "boxes overlap each other");
    assertArrows(found);
    await page.close();
  }
  console.log("screenshots in", outDir);
} finally {
  await browser.close();
}
