// The hex view when it is shown again: from another view, from the tab of an
// unpacked stream, after a file or a template change, and at another size. A
// key pressed in it edits the byte at the cursor, so that byte has to be on
// screen before a key can arrive. A cursor that has not moved leaves the view
// where the reader had it.
//
// Run like decodedpane.browser.mjs, with TEST_URL and PLAYWRIGHT_MODULE. ONLY
// names the sections to run.
import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import { browser, done, entries, makeZip, open, section, serve, settle } from "./decodedpane.setup.mjs";

const words = (n, what) => Buffer.from(Array.from({ length: n }, (_, i) => `${what} ${i} alpha beta ${(i * 7919) % 100003}\n`).join(""));
// Stored and packed entries, so that rows of the hex view have headings and
// chips, and the text, the strings and the listing have something to pick far
// down the file.
const archive = (name, n) => makeZip(Array.from({ length: n }, (_, i) => [`${name}${i}.txt`, i % 3 === 0 ? words(20, `stored ${i}`) : i % 3 === 1 ? words(12, `packed ${i}`) : randomBytes(180), i % 3 === 0]));
const file = archive("entry", 24), other = archive("next", 20);

/** Where the view is, and what the frame a key would arrive in shows. */
const look = (page) => page.evaluate(() => { const v = __qubero.view; return { cursor: v.cursor, at: [v.topRow, v.topPx], inView: !v.el.hidden && v.cursorInView() }; });
/** Scroll so that the top edge cuts through a tall row, one with headings or
 *  chips, and put the cursor on the lowest row that is wholly on screen: the
 *  least change of height above it pushes it off. `tall` is false for a
 *  reading of the file that has no such rows. */
const toFoot = async (page, from = 2600, tall = true) => {
  await page.evaluate((from) => { const v = __qubero.view; v.setCursor(from); v.el.focus(); }, from);
  await settle(page, 300);
  const s = await page.evaluate(async (tall) => {
    const v = __qubero.view;
    for (let row = v.topRow; row < v.topRow + 40; row++) {
      if (tall && v.ledger.heightOf(row) < 60) continue;
      v.scrollToY(v.ledger.heightBefore(row) + (tall ? 40 : 0)); await T.wait(200);
      if (tall && v.topPx < 25) continue;
      const box = v.rowsEl.getBoundingClientRect();
      const on = [...v.el.querySelectorAll(".hv-hex [data-off]")].filter((e) => T.drawn(e) && e.closest(".hv-row").getBoundingClientRect().bottom < box.bottom - 1).map((e) => Number(e.dataset.off));
      v.setCursor(Math.max(...on)); await T.wait(200);
      if ((!tall || v.topPx >= 25) && v.cursorInView()) break;
    }
    return { cursor: v.cursor, at: [v.topRow, v.topPx], inView: v.cursorInView() };
  }, tall);
  assert.ok(s.inView && (!tall || s.at[1] >= 25), `the cursor starts at the foot of a view that cuts through a tall row: ${JSON.stringify(s)}`);
  return s;
};
/** Scroll with the wheel until the cursor is off screen. */
const scrollAway = async (page) => {
  const b = await page.evaluate(() => { const r = __qubero.view.rowsEl.getBoundingClientRect(); return [r.x + 80, r.y + r.height / 2]; });
  await page.mouse.move(...b);
  await page.mouse.wheel(0, -1210); await settle(page, 300);
  const s = await look(page);
  assert.equal(s.inView, false, "the cursor is scrolled off the screen");
  return s;
};
const button = (page, name) => page.locator(`.tb-views button:text-is("${name}"), .toolbar button:text-is("${name}")`).first();
/** Show the hex view with `go`, and see that the cursor is on screen as soon
 *  as the press has been answered, once the page has settled, and when a key is
 *  pressed, which edits the byte that was seen. */
const back = async (page, what, go, was = null) => {
  await page.evaluate(() => {
    window.FIRST = null;
    const seen = () => { const v = window.__qubero.view; if (FIRST === null && !v.el.hidden && v.el.getClientRects().length > 0) FIRST = v.cursorInView(); };
    for (const type of ["click", "keydown"]) addEventListener(type, seen, { once: false });
  });
  await go(page); await settle(page, 500);
  const s = await look(page);
  if (was !== null) assert.deepEqual([s.cursor, s.at], [was.cursor, was.at], `${what}: the cursor has not moved, and neither has the view`);
  if (was === null || was.inView) {
    assert.equal(s.inView, true, `${what}: the cursor is on screen: ${JSON.stringify(s)}`);
    assert.notEqual(await page.evaluate(() => FIRST), false, `${what}: and was as soon as the view was shown`);
  }
  return s;
};
/** A digit typed now goes to the byte at the cursor, or takes the place of the
 *  selection that starts there: a string picked in Strings is selected. */
const type = async (page, what) => {
  const before = await page.evaluate(() => { const v = __qubero.view; v.el.focus(); const b = __qubero.doc.read(v.cursor, 1).bytes[0]; return { cursor: v.cursor, inView: v.cursorInView(), b: v.selectionRange === null ? b : 0, key: b >> 4 === 4 ? "5" : "4" }; });
  await page.keyboard.press(before.key); await settle(page, 300);
  const after = await page.evaluate((at) => ({ b: __qubero.doc.read(at, 1).bytes[0], inView: __qubero.view.cursorInView(), cursor: __qubero.view.cursor }), before.cursor);
  assert.deepEqual([before.inView, after.b, after.cursor, after.inView], [true, (Number(before.key) << 4) | (before.b & 15), before.cursor, true], `${what}: the key edits a byte that is on screen, and the byte stays there`);
  await page.evaluate(() => __qubero.doc.undo()); await settle(page, 200);
};

/** The views, and what a click on moves the cursor in each. */
const VIEWS = [
  ["Text", ".tv-rows .tv-row .tv-text"],
  ["Listing", ".rp-item .rp-field"],
  ["Strings", ".sv-row"],
  ["Diagram", null],
  ["Report", null],
];

try {
  for (const [name, pick] of VIEWS) {
    await section(name.toLowerCase(), async () => {
      const page = await open(serve("back.zip", file));
      const there = async () => { await button(page, name).click(); await page.waitForTimeout(700); assert.equal((await page.evaluate(() => __qubero.view.el.hidden)), true); };
      const hex = () => button(page, "Hex").click();
      // Not moved, on screen.
      let was = await toFoot(page);
      await there();
      await back(page, `${name}, cursor at the foot`, hex, was);
      await type(page, name);
      // Not moved, scrolled away: that is where the reader left the view.
      await toFoot(page); was = await scrollAway(page);
      await there();
      await back(page, `${name}, cursor scrolled away`, hex, was);
      // Moved, by a click where the view has something to click and otherwise
      // by the page, up the file, down it, and to a byte that is on screen.
      if (pick !== null) {
        was = await toFoot(page);
        await there();
        const spots = page.locator(pick), n = await spots.count();
        await spots.nth(Math.floor(n * 0.7)).click(); await page.waitForTimeout(300);
        const moved = await page.evaluate(() => __qubero.view.cursor);
        assert.notEqual(moved, was.cursor, `a click in ${name} moves the cursor`);
        const s = await back(page, `${name}, cursor moved by a click`, hex);
        assert.equal(s.cursor, moved);
        await type(page, `${name}, after a click`);
      }
      for (const to of [150, 5200, 3300]) {
        await toFoot(page);
        await there();
        await page.evaluate((to) => __qubero.view.setCursor(to), to); await page.waitForTimeout(100);
        await back(page, `${name}, cursor moved to ${to}`, hex);
        await type(page, `${name}, at ${to}`);
      }
      // Moved to a byte the reader had on screen: no need to scroll.
      was = await toFoot(page);
      await there();
      await page.evaluate((to) => __qubero.view.setCursor(to), was.cursor - 32); await page.waitForTimeout(100);
      const s = await back(page, `${name}, cursor moved two rows up`, hex);
      assert.deepEqual(s.at, was.at, `${name}: the view stays, since the byte is on screen`);
      await done(page);
    });
  }

  await section("tab", async () => {
    // The tab of an unpacked stream in front, and then the file's again.
    const page = await open(serve("tab.zip", file));
    await page.evaluate((at) => { window.FILE = __qubero; __qubero.view.setCursor(at); }, entries(file)[1].data + 4); await settle(page, 400);
    await page.locator('.dp-bar button:has-text("Open in a tab")').first().click();
    await page.waitForFunction(() => document.querySelectorAll(".tab-pick").length === 2 && __qubero !== FILE); await page.waitForTimeout(400);
    await page.evaluate(() => { window.STREAM = __qubero; });
    const tab = (i) => async () => { await page.locator(".tab-pick").nth(i).click(); await page.evaluate((i) => { window.__qubero = i === 0 ? FILE : STREAM; }, i); };
    await tab(0)(); await settle(page, 400);
    let was = await toFoot(page);
    await tab(1)(); await page.waitForTimeout(400);
    // A key typed here is refused, and leaves the file's view alone.
    await page.keyboard.press("4");
    await back(page, "a stream's tab, cursor at the foot", tab(0), was);
    await type(page, "a stream's tab");
    await toFoot(page); was = await scrollAway(page);
    await tab(1)(); await page.waitForTimeout(400);
    await back(page, "a stream's tab, cursor scrolled away", tab(0), was);
    for (const to of [150, 5200]) {
      await toFoot(page);
      await tab(1)(); await page.waitForTimeout(400);
      await page.evaluate((to) => FILE.view.setCursor(to), to); await page.waitForTimeout(100);
      await back(page, `a stream's tab, cursor moved to ${to}`, tab(0));
      await type(page, `a stream's tab, at ${to}`);
    }
    // The file changed meanwhile, with every row below the change moved on.
    was = await toFoot(page);
    await tab(1)(); await page.waitForTimeout(400);
    await page.evaluate(() => { FILE.doc.insert(40, new Uint8Array(700)); }); await page.waitForTimeout(300);
    await back(page, "a stream's tab, bytes put into the file", tab(0));
    await type(page, "a stream's tab, bytes put into the file");
    await done(page);
  });

  await section("tool", async () => {
    // The panel a .ksy template is written in takes the place of the views.
    const page = await open(serve("tool.zip", file));
    const was = await toFoot(page);
    await page.evaluate(() => __qubero.openKsy()); await page.waitForFunction(() => __qubero.view.el.hidden); await page.waitForTimeout(400);
    await back(page, "the .ksy panel", () => page.keyboard.press("Escape"), was);
    await type(page, "the .ksy panel");
    await done(page);
  });

  await section("template", async () => {
    // Other headings and chips, so every row has another height.
    const page = await open(serve("template.zip", file));
    for (const [from, name] of [["Text", "gzip"], ["Text", "zip"], ["Hex", "gzip"], ["Hex", "zip"], ["Strings", null], ["Listing", "zip"]]) {
      const before = await toFoot(page, 2600, (await page.evaluate(() => __qubero.doc.template)) === "zip");
      if (from !== "Hex") { await button(page, from).click(); await page.waitForTimeout(500); }
      await page.evaluate((name) => { __qubero.doc.setTemplate(name); }, name); await page.waitForTimeout(600);
      const s = from === "Hex" ? await look(page) : await back(page, `template ${name} set in ${from}`, () => button(page, "Hex").click());
      assert.deepEqual([s.cursor, s.inView], [before.cursor, true], `template ${name} set in ${from}`);
      await type(page, `template ${name}`);
    }
    // With the cursor scrolled away, the view is still at the row it was at.
    // Every row has another height now, so how far into it is not compared.
    for (const [from, name] of [["Text", "gzip"], ["Listing", "zip"]]) {
      await toFoot(page, 2600, name !== "zip"); const was = await scrollAway(page);
      await button(page, from).click(); await page.waitForTimeout(500);
      await page.evaluate((name) => { __qubero.doc.setTemplate(name); }, name); await page.waitForTimeout(600);
      await button(page, "Hex").click(); await settle(page, 500);
      const s = await look(page);
      assert.deepEqual([s.cursor, s.at[0]], [was.cursor, was.at[0]], `template ${name} set in ${from}, cursor scrolled away: the view stays`);
    }
    await done(page);
  });

  await section("file", async () => {
    // A file opened in place of this one while the text is showing: it opens
    // as text too, and its hex view has never been drawn.
    const page = await open(serve("first.zip", file));
    page.on("dialog", (d) => d.accept());
    await toFoot(page);
    await button(page, "Text").click(); await page.waitForTimeout(400);
    await page.evaluate(() => { window.OLD = __qubero; });
    const chooser = page.waitForEvent("filechooser");
    await page.locator("button.tb-open").first().click();
    await (await chooser).setFiles({ name: "next.zip", mimeType: "application/zip", buffer: other });
    await page.waitForFunction(() => __qubero !== OLD && document.querySelectorAll(".tv-row .tv-text").length > 5); await page.waitForTimeout(400);
    assert.equal(await page.evaluate(() => __qubero.view.el.hidden), true, "the new file opens as text");
    await page.locator(".tv-rows .tv-row .tv-text").nth(18).click(); await page.waitForTimeout(300);
    await back(page, "another file, cursor moved in its text", () => button(page, "Hex").click());
    await type(page, "another file");
    const was = await toFoot(page);
    await button(page, "Text").click(); await page.waitForTimeout(400);
    await back(page, "another file, cursor at the foot", () => button(page, "Hex").click(), was);
    await done(page);
  });

  await section("size", async () => {
    // Another size: the window, while the view is away and while it shows, and
    // the second line of the toolbar that the first edit adds.
    const page = await open(serve("size.zip", file));
    await toFoot(page);
    await page.evaluate(() => { __qubero.view.el.focus(); }); await page.keyboard.press("4"); await settle(page, 500);
    assert.equal((await look(page)).inView, true, "after the first edit, which makes the view shorter");
    for (const [w, h] of [[1440, 640], [1180, 900], [1440, 900]]) {
      await toFoot(page);
      await button(page, "Text").click(); await page.waitForTimeout(300);
      await page.setViewportSize({ width: w, height: h }); await page.waitForTimeout(400);
      await back(page, `${w} by ${h} while away`, () => button(page, "Hex").click());
      await type(page, `${w} by ${h} while away`);
    }
    for (const [w, h] of [[1440, 640], [1440, 900], [1180, 900], [1440, 900]]) {
      await toFoot(page);
      await page.setViewportSize({ width: w, height: h }); await settle(page, 500);
      assert.equal((await look(page)).inView, true, `${w} by ${h} while the view shows`);
    }
    await done(page);
  });
} finally {
  await browser.close();
}
