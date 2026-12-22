// Checks what the Diagram view picks out when the mouse is on a row or on an
// arrow, or a row was clicked: those arrows, no others, and nothing afterwards.
import assert from "node:assert/strict";

/** What is picked out now. */
const picked = (page) =>
  page.evaluate(() => ({
    lines: [...document.querySelectorAll(".dv-lit path:not([marker-end])")].map((p) => p.getAttribute("d")).sort(),
    joined: document.querySelectorAll(".dv-stage .is-joined").length,
    faded: document.querySelector(".dv-lines").classList.contains("is-tracing"),
    title: document.querySelector(".dv-board").title,
  }));

/** The arrow lines that start or end beside the middle of what the mouse is on,
 *  read off the drawing alone. Null when that is not a row or a title bar. */
const beside = (page, at) =>
  page.evaluate(([x, y]) => {
    const on = document.elementFromPoint(x, y)?.closest(".dv-row, .dv-box-name");
    if (on == null) return null;
    const stage = document.querySelector(".dv-stage");
    const k = new DOMMatrixReadOnly(getComputedStyle(stage).transform).a;
    const s = stage.getBoundingClientRect();
    const r = on.getBoundingClientRect();
    const b = on.closest(".dv-box").getBoundingClientRect();
    const mid = (r.top + r.height / 2 - s.top) / k;
    const sides = [(b.left - s.left) / k, (b.right - s.left) / k];
    const here = (p) => Math.abs(p.y - mid) <= 5 && sides.some((x) => Math.abs(p.x - x) <= 3);
    return [...document.querySelectorAll(".dv-edge path")]
      .filter((p) => here(p.getPointAtLength(0)) || here(p.getPointAtLength(p.getTotalLength())))
      .map((p) => p.getAttribute("d"))
      .sort();
  }, at);

/** Two frames: one for a redraw that was asked for, one for it to be drawn. */
const settle = (page) => page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));

export async function assertTracing(page) {
  // Every row and title bar in the window, and a point on each arrow that is
  // clear of the boxes and the labels.
  const { rows, arrows } = await page.evaluate(() => {
    const g = document.querySelector(".dv-board").getBoundingClientRect();
    const inside = (x, y) => x > g.left + 5 && x < g.right - 5 && y > g.top + 5 && y < g.bottom - 5;
    const rows = [...document.querySelectorAll(".dv-row, .dv-box-name")]
      .map((e) => e.getBoundingClientRect())
      .map((r) => [r.left + r.width / 2, r.top + r.height / 2])
      .filter(([x, y]) => inside(x, y));
    const arrows = [...document.querySelectorAll(".dv-edge path")].flatMap((p) => {
      const q = p.getPointAtLength(p.getTotalLength() / 2).matrixTransform(p.getScreenCTM());
      const clear = inside(q.x, q.y) && document.elementFromPoint(q.x, q.y)?.matches(".dv-stage, .dv-board");
      return clear ? [{ at: [q.x, q.y], d: p.getAttribute("d") }] : [];
    });
    return { rows, arrows };
  });

  let one = null;
  for (const at of rows.slice(0, 40)) {
    await page.mouse.move(...at);
    const want = await beside(page, at);
    if (want === null) continue;
    const got = await picked(page);
    assert.deepEqual(got.lines, want, `the wrong arrows are picked out at ${at}`);
    assert.equal(got.faded, want.length > 0, "the other arrows are faded only when some are picked out");
    if (want.length > 0) one ??= at;
  }
  assert(one !== null, "no row in the window has an arrow");
  assert(arrows.length > 0, "no arrow in the window is clear of the boxes");
  for (const { at, d } of arrows.slice(0, 10)) {
    await page.mouse.move(...at);
    const got = await picked(page);
    assert(got.lines.includes(d) && got.title !== "" && got.joined > 1, `pointing at an arrow at ${at} does not pick it out`);
  }

  // Zooming draws the arrows again, and dragging moves them.
  await page.mouse.move(...one);
  const before = (await picked(page)).lines;
  for (const by of [-60, 60]) {
    await page.mouse.wheel(0, by);
    await settle(page);
    assert.deepEqual((await picked(page)).lines, before, "zooming changed which arrows are picked out");
  }
  await page.mouse.down();
  await page.mouse.move(one[0] + 40, one[1] + 25, { steps: 3 });
  assert.deepEqual((await picked(page)).lines, before, "dragging changed which arrows are picked out");
  await page.mouse.move(...one, { steps: 3 });
  await page.mouse.up();

  // A clicked row keeps its arrows picked out until it is let go of.
  await page.mouse.click(...one);
  await page.mouse.move(1, 1);
  assert.deepEqual((await picked(page)).lines, before, "a clicked row does not keep its arrows picked out");
  await page.keyboard.press("Escape");
  assert.deepEqual(await picked(page), { lines: [], joined: 0, faded: false, title: "" }, "something is still picked out after the mouse left and Escape was pressed");
}
