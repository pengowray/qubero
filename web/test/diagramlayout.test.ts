// What the Diagram view asks ELK for and what it makes of the answer, run with
// the same ELK the browser uses but without the browser.

import { test } from "node:test";
import assert from "node:assert/strict";

import ELK from "elkjs/lib/elk.bundled.js";
import type { ELK as Elk } from "elkjs/lib/elk-api.js";
import type { DiagramEdge } from "../src/doc.ts";
import { endsOf, landings, layoutRequest, LayoutRunner, readLayout, type BoxSize, type Layout } from "../src/diagramlayout.ts";
import { roleWords } from "../src/strings.ts";

const HEAD = 12;
const ROW = 17;

/** A box with this many rows, as tall as they make it. */
const box = (rows: number, w = 200): BoxSize => ({
  w,
  h: 24 + rows * ROW,
  headTop: HEAD,
  rowTop: Array.from({ length: rows }, (_, i) => 24 + (i + 0.5) * ROW),
});

const edge = (from: [number, number], to: number, to_row?: number): DiagramEdge => ({
  from,
  to,
  ...(to_row === undefined ? {} : { to_row }),
  role: "type",
  label: "",
});

const ports = (boxes: (BoxSize | null)[], edges: DiagramEdge[]) =>
  (layoutRequest(boxes, edges).graph.children ?? []).flatMap((c) =>
    (c.ports ?? []).map((p) => ({ box: c.id, x: p.x, y: p.y, side: p.layoutOptions?.["elk.port.side"] })),
  );

async function lay(boxes: (BoxSize | null)[], edges: DiagramEdge[]): Promise<Layout> {
  const request = layoutRequest(boxes, edges);
  return readLayout(await new ELK().layout(request.graph), boxes, request);
}

test("an arrow to another box leaves on the right of its row and lands on the left", () => {
  assert.deepEqual(ports([box(3), box(2)], [edge([0, 1], 1, 0)]), [
    { box: "n0", x: 200, y: 24 + 1.5 * ROW, side: "EAST" },
    { box: "n1", x: 0, y: 24 + 0.5 * ROW, side: "WEST" },
  ]);
});

test("an arrow about a whole type, or to a row that is folded away, lands on the title bar", () => {
  const [, whole] = ports([box(1), box(2)], [edge([0, 0], 1)]);
  const [, folded] = ports([box(1), box(2)], [edge([0, 0], 1, 30)]);
  assert.equal(whole?.y, HEAD);
  assert.equal(folded?.y, HEAD);
});

test("an arrow inside one box leaves and lands on the left", () => {
  assert.deepEqual(ports([box(3)], [edge([0, 0], 0, 2)]), [
    { box: "n0", x: 0, y: 24 + 0.5 * ROW, side: "WEST" },
    { box: "n0", x: 0, y: 24 + 2.5 * ROW, side: "WEST" },
  ]);
});

test("on a row with one arrow in and one out on the left, they are 6 units apart", () => {
  const mid = 24 + 1.5 * ROW;
  const on = ports([box(3)], [edge([0, 0], 0, 1), edge([0, 1], 0, 2)]).filter((p) => Math.abs((p.y ?? 0) - mid) < ROW / 2);
  assert.deepEqual(on.map((p) => p.y).sort(), [mid - 3, mid + 3].sort());
});

test("a box that is not drawn is left out, and so are its arrows", async () => {
  const boxes = [box(2), null, box(2)];
  const edges = [edge([0, 0], 1), edge([1, 0], 2), edge([0, 1], 2)];
  const request = layoutRequest(boxes, edges);
  assert.deepEqual(request.graph.children?.map((c) => c.id), ["n0", "n2"]);
  assert.deepEqual(request.graph.edges?.map((e) => e.id), ["e2"]);
  const out = await lay(boxes, edges);
  assert.equal(out.at[1], null);
  assert.deepEqual(out.routes.map((r) => r.e), [edges[2]]);
});

test("the order of the boxes is only asked for up to 150 of them", () => {
  const order = (n: number): string | undefined =>
    layoutRequest(Array.from({ length: n }, () => box(1)), []).graph.layoutOptions?.["elk.layered.considerModelOrder.strategy"];
  assert.equal(order(150), "NODES_AND_EDGES");
  assert.equal(order(151), "NONE");
});

test("laid out by ELK, every arrow runs from its row to its row, with square corners", async () => {
  const boxes = [box(6), box(4), box(3)];
  const edges = [edge([0, 1], 1), edge([0, 2], 2, 1), edge([1, 3], 2), edge([0, 0], 0, 4), edge([0, 0], 0, 5), edge([0, 3], 0, 5)];
  const out = await lay(boxes, edges);
  assert.equal(out.routes.length, edges.length);
  for (const { e, pts } of out.routes) {
    const own = e.from[0] === e.to;
    const end = (i: number, row: number | undefined, right: boolean) => {
      const at = out.at[i];
      const b = boxes[i];
      assert(at && b);
      return { x: at.x + (right ? b.w : 0), y: at.y + (row === undefined ? b.headTop : (b.rowTop[row] ?? NaN)) };
    };
    const first = pts[0];
    const last = pts[pts.length - 1];
    assert(first && last);
    const from = end(e.from[0], e.from[1], !own);
    const to = end(e.to, e.to_row, false);
    assert(Math.abs(first.x - from.x) <= 1.5 && Math.abs(first.y - from.y) <= 5, `starts at ${first.x},${first.y}, not ${from.x},${from.y}`);
    assert(Math.abs(last.x - to.x) <= 1.5 && Math.abs(last.y - to.y) <= 5, `ends at ${last.x},${last.y}, not ${to.x},${to.y}`);
    for (const [i, q] of pts.slice(1).entries()) {
      const p = pts[i];
      assert(p && (p.x === q.x || p.y === q.y), "a piece is neither across nor down");
    }
    if (own) assert(pts.every((q) => q.x <= from.x + 1), "an arrow inside a box goes past its left side");
  }
  assert(out.w > 0 && out.h > 0);
});

test("an arrow ELK gave no path is drawn between its two rows", async () => {
  const boxes = [box(2), box(2)];
  const edges = [edge([0, 1], 1)];
  const request = layoutRequest(boxes, edges);
  const answer = await new ELK().layout(request.graph);
  const out = readLayout({ ...answer, edges: [] }, boxes, request);
  const a = out.at[0];
  const b = out.at[1];
  assert(a && b);
  const pts = out.routes[0]?.pts ?? [];
  assert.deepEqual(pts[0], { x: a.x + 200, y: a.y + 24 + 1.5 * ROW });
  assert.deepEqual(pts[pts.length - 1], { x: b.x, y: b.y + HEAD });
});

test("arrows that end on one row are gathered, with the shortest last run", () => {
  const route = (to: number, role: DiagramEdge["role"], from: number, y: number) => ({
    e: { from: [0, 0] as const, to, role, label: "" },
    pts: [{ x: from, y: 0 }, { x: from, y }, { x: 200, y }],
  });
  const a = route(1, "length", 50, 80);
  const b = route(1, "condition", 180, 80);
  const other = route(1, "length", 50, 97);
  const found = landings([a, other, b]);
  assert.deepEqual(found.map((l) => l.routes), [[a, b], [other]]);
  assert.deepEqual(found[0]?.from, { x: 180, y: 80 });
});

test("a label has each word once, always in the same order", () => {
  assert.equal(roleWords(["condition", "length", "condition"]), "length, condition");
  assert.equal(roleWords(["length", "condition"]), "length, condition");
  assert.equal(roleWords(["width"]), "bit width");
});

test("an arrow's ends are the rows it joins, or the title bar where a row is not shown", () => {
  // Rows 1 and 2 of the second box are one line, as in a switch where two cases
  // pick the same type. Its row 3 is behind a fold.
  const boxes = [
    { head: "A", rows: ["a0", "a1"] },
    { head: "B", rows: ["b0", "b1+2", "b1+2"] },
  ];
  const edge = (from: [number, number], to: number, to_row?: number): DiagramEdge => ({ from, to, role: "length", label: "", ...(to_row === undefined ? {} : { to_row }) });
  assert.deepEqual(endsOf(edge([0, 1], 1, 2), boxes), ["a1", "b1+2"]);
  assert.deepEqual(endsOf(edge([0, 1], 1), boxes), ["a1", "B"]);
  assert.deepEqual(endsOf(edge([1, 3], 1, 0), boxes), ["B", "b0"]);
  assert.deepEqual(endsOf(edge([0, 0], 1, 3), boxes), ["a0", "B"]);
});

/** A stand-in for ELK that answers when it is told to. */
function fakeElk() {
  const started: { ended: boolean; answer: (() => void)[] }[] = [];
  const start = async () => {
    const me = { ended: false, answer: [] as (() => void)[] };
    started.push(me);
    return {
      layout: (graph: unknown) => new Promise((r) => me.answer.push(() => r(graph))),
      terminateWorker: () => {
        me.ended = true;
      },
    } as unknown as Elk;
  };
  return { started, start };
}
const tick = (ms = 1) => new Promise((r) => setTimeout(r, ms));

test("a slow layout is ended when another template is picked", async () => {
  const { started, start } = fakeElk();
  const runner = new LayoutRunner(start, 10);
  const slow = runner.run({ id: "slow" }, "ROOT");
  await tick();
  const next = runner.run({ id: "next" }, "PNG");
  assert.equal(await slow, null);
  await tick();
  assert.equal(started.length, 2);
  assert.equal(started[0]?.ended, true);
  started[1]?.answer[0]?.();
  assert.deepEqual(await next, { id: "next" });
  assert.equal(started[1]?.ended, false);
});

test("one that is over soon is left to finish, and ELK is not started again", async () => {
  const { started, start } = fakeElk();
  const runner = new LayoutRunner(start, 1000);
  const quick = runner.run({ id: "quick" }, "GIF");
  await tick();
  const next = runner.run({ id: "next" }, "PNG");
  started[0]?.answer[0]?.();
  assert.equal(await quick, null, "the older layout is no longer wanted");
  await tick();
  started[0]?.answer[1]?.();
  assert.deepEqual(await next, { id: "next" });
  assert.equal(started.length, 1);
});

test("redraws of one template never end each other, however slow they are", async () => {
  const { started, start } = fakeElk();
  const runner = new LayoutRunner(start, 1);
  const runs = [];
  for (const id of ["a", "b", "c", "d"]) {
    runs.push(runner.run({ id }, "PNG"));
    await tick(5);
  }
  started[0]?.answer[0]?.();
  await tick();
  started[0]?.answer[1]?.();
  assert.deepEqual(await Promise.all(runs), [null, null, null, { id: "d" }]);
  assert.equal(started.length, 1);
  assert.equal(started[0]?.ended, false);
});

test("redraws of a new template do not put off ending the old one", async () => {
  const { started, start } = fakeElk();
  const runner = new LayoutRunner(start, 40);
  void runner.run({ id: "slow" }, "ROOT");
  await tick();
  for (let i = 0; i < 6; i++) {
    void runner.run({ id: `png ${i}` }, "PNG");
    await tick(15);
  }
  assert.equal(started[0]?.ended, true);
  assert.equal(started.length, 2);
});

test("of three asked for at once, only the last is laid out", async () => {
  const { started, start } = fakeElk();
  const runner = new LayoutRunner(start, 10);
  const all = ["a", "b", "c"].map((id) => runner.run({ id }, id));
  await tick();
  assert.equal(started.length, 1, "ELK is started once");
  assert.equal(started[0]?.answer.length, 1);
  started[0]?.answer[0]?.();
  assert.deepEqual(await Promise.all(all), [null, null, { id: "c" }]);
});

test("ELK failing to start, or to lay out, gives nothing and can be tried again", async () => {
  let tries = 0;
  const runner = new LayoutRunner(async () => {
    tries++;
    if (tries === 1) throw new Error("not fetched");
    return { layout: async (g: { id: string }) => (g.id === "bad" ? Promise.reject(new Error("no")) : g), terminateWorker: () => {} } as unknown as Elk;
  });
  assert.equal(await runner.run({ id: "x" }, 1), null);
  assert.equal(await runner.run({ id: "bad" }, 1), null);
  assert.deepEqual(await runner.run({ id: "good" }, 1), { id: "good" });
});
