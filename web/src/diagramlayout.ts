/**
 * Where the boxes and arrows of the Diagram view go: the graph handed to ELK,
 * its answer turned back into places and paths, and the worker ELK runs in.
 *
 * Sizes and points only, with no DOM, so that a layout can be run and checked
 * without a browser. `diagramview.ts` measures the boxes and draws the result.
 */
import type { ELK, ElkNode } from "elkjs/lib/elk-api.js";

import { separate, square, type Pt } from "./arrowpaths.ts";
import type { DiagramEdge } from "./doc.ts";

/** Room round the whole drawing. */
export const MARGIN = 44;

/**
 * What ELK is told to leave between things, in stage units.
 *
 * The numbers that matter are the two `edgeEdge` ones: two arrows running the
 * same way have to be far enough apart to be told apart at life size, and eight
 * pixels is where that starts. The rest is room for them to do it in, which is
 * why the gap between layers is wide: a layer feeding ten arrows into the next
 * needs ten lanes to put them in, and ELK will happily overlap them if it has
 * nowhere else to go.
 */
const SPACING = {
  edgeEdge: "10",
  edgeEdgeBetweenLayers: "10",
  edgeNode: "16",
  edgeNodeBetweenLayers: "20",
  nodeNode: "28",
  nodeNodeBetweenLayers: "120",
} as const;

/** The most boxes ELK is asked to keep in the format's order, top to bottom in
 *  each column. On CERN ROOT, with 189, keeping the order took 26 seconds and
 *  leaving ELK to choose took 4. The next largest template has 131 and takes
 *  under half a second. The rows inside a box are in order either way. */
const MOST_IN_ORDER = 150;

/** How far above and below the middle of a row an arrow in and an arrow out are
 *  put, when both are on the left of it. Six apart is enough to see two lines,
 *  and still well inside a row, which is about 17 high. */
const IN_OUT = 3;

/** A box as measured on the page. The heights are the middle of each row and of
 *  the title bar, from the top of the box. */
export type BoxSize = {
  readonly w: number;
  readonly h: number;
  readonly rowTop: readonly number[];
  readonly headTop: number;
};

/** One arrow as ELK routed it: the corners it turns, in order, and which edge
 *  of the diagram it stands for. */
export type Route = { e: DiagramEdge; pts: Pt[] };

/** An arrow that is drawn, and the ports it goes between. */
type Wire = { readonly e: DiagramEdge; readonly id: string; readonly from: string; readonly to: string };

/** A point on the edge of a box where an arrow leaves or arrives. */
type Port = { readonly id: string; readonly side: "left" | "right"; y: number; readonly way: "in" | "out" };

export type LayoutRequest = { readonly graph: ElkNode; readonly wires: readonly Wire[] };

export type Layout = {
  /** Where each box goes, in step with the boxes asked about. Null for one that
   *  is not drawn. */
  readonly at: readonly (Pt | null)[];
  readonly routes: readonly Route[];
  /** The size of the whole drawing. */
  readonly w: number;
  readonly h: number;
};

/**
 * What to ask ELK for. A box that is not drawn is null, so that the others keep
 * the numbers the edges call them by.
 *
 * Every field row that an arrow leaves or lands on gets a port of its own, at
 * the y it was measured at, fixed there. That is what makes an arrow leave
 * exactly at its row rather than somewhere near it, and it is why ports are
 * made only for the rows that need one: a format of three hundred types has
 * thousands of rows and ELK would be asked to place a port for every one.
 *
 * `mergeEdges` is off, so two arrows are one line only where they genuinely
 * end at the same port.
 *
 * An arrow from one field to another in the same box is drawn down the left
 * of the box, leaving and arriving on that side. ELK would otherwise take it
 * from the right edge to the left, all the way round the box: the 21 in an
 * MPEG audio frame header filled more space than the box did. The left has
 * fewer other arrows than the right, where the ones for other boxes leave.
 *
 * Each of those arrows also gets ports of its own, even when another arrow
 * leaves or lands on the same row. ELK joins self-loops that share a port
 * into one "hyper loop" and draws it as a single line.
 *
 * So the left of a row can have both an arrow in and an arrow out. They are
 * put a little above and a little below the middle of the row, because on one
 * line they would look like a single arrow passing through.
 */
export function layoutRequest(boxes: readonly (BoxSize | null)[], edges: readonly DiagramEdge[]): LayoutRequest {
  // Only the ports an arrow actually uses, by id. The id is the box, side and
  // row, with `h` for the title bar an arrow about the whole type lands on,
  // and the edge's own id after that for an arrow that stays inside one box.
  const wanted = new Map<number, Map<string, Port>>();
  const need = (box: number, row: number | undefined, way: "in" | "out", own?: string): string | null => {
    const p = boxes[box];
    if (p === undefined || p === null) return null;
    // A row behind a fold has no place of its own, so the arrow lands on the
    // box. Better a true arrow to the type than a false one to a row that is
    // not being shown.
    const top = row === undefined ? undefined : p.rowTop[row];
    const side = way === "in" || own !== undefined ? "left" : "right";
    const id = [`p${box}`, side, top === undefined ? "h" : row, ...(own === undefined ? [] : [own, way])].join(":");
    const ports = wanted.get(box) ?? new Map<string, Port>();
    wanted.set(box, ports.set(id, { id, side, y: top ?? p.headTop, way }));
    return id;
  };
  const wires: Wire[] = [];
  for (const [i, e] of edges.entries()) {
    // Both ends are looked at before a port is made for either.
    if ((boxes[e.from[0]] ?? null) === null || (boxes[e.to] ?? null) === null) continue;
    const own = e.from[0] === e.to ? `e${i}` : undefined;
    const from = need(e.from[0], e.from[1], "out", own);
    const to = need(e.to, e.to_row, "in", own);
    if (from === null || to === null) continue;
    wires.push({ e, id: `e${i}`, from, to });
  }
  for (const ports of wanted.values()) {
    const left = [...ports.values()].filter((q) => q.side === "left");
    const leaving = new Set(left.filter((q) => q.way === "out").map((q) => q.y));
    const both = new Set(left.filter((q) => q.way === "in" && leaving.has(q.y)).map((q) => q.y));
    for (const q of left) if (both.has(q.y)) q.y += q.way === "in" ? -IN_OUT : IN_OUT;
  }
  const children: ElkNode[] = [];
  for (const [i, p] of boxes.entries()) {
    if (p === null) continue;
    children.push({
      id: `n${i}`,
      width: p.w,
      height: p.h,
      layoutOptions: { "elk.portConstraints": "FIXED_POS" },
      ports: [...(wanted.get(i)?.values() ?? [])].map(({ id, side, y }) => ({
        id,
        x: side === "right" ? p.w : 0,
        y,
        width: 1,
        height: 1,
        layoutOptions: { "elk.port.side": side === "right" ? "EAST" : "WEST" },
      })),
    });
  }
  const graph: ElkNode = {
    id: "root",
    layoutOptions: {
      "elk.algorithm": "layered",
      "elk.direction": "RIGHT",
      "elk.edgeRouting": "ORTHOGONAL",
      // The rows of a type are in the order the format writes them, and the
      // cases of a switch in the order it lists them. A layout free to
      // reorder them would be answering a question nobody asked.
      "elk.layered.considerModelOrder.strategy": children.length > MOST_IN_ORDER ? "NONE" : "NODES_AND_EDGES",
      "elk.layered.crossingMinimization.forceNodeModelOrder": "false",
      "elk.layered.mergeEdges": "false",
      "elk.layered.nodePlacement.strategy": "BRANDES_KOEPF",
      "elk.spacing.edgeEdge": SPACING.edgeEdge,
      "elk.spacing.edgeNode": SPACING.edgeNode,
      "elk.spacing.nodeNode": SPACING.nodeNode,
      "elk.layered.spacing.edgeEdgeBetweenLayers": SPACING.edgeEdgeBetweenLayers,
      "elk.layered.spacing.edgeNodeBetweenLayers": SPACING.edgeNodeBetweenLayers,
      "elk.layered.spacing.nodeNodeBetweenLayers": SPACING.nodeNodeBetweenLayers,
      "elk.padding": `[top=${MARGIN},left=${MARGIN},bottom=${MARGIN},right=${MARGIN}]`,
    },
    children,
    edges: wires.map((w) => ({ id: w.id, sources: [w.from], targets: [w.to] })),
  };
  return { graph, wires };
}

/** Where everything goes, out of ELK's answer to `request`. */
export function readLayout(answer: ElkNode, boxes: readonly (BoxSize | null)[], request: LayoutRequest): Layout {
  const spots = new Map((answer.children ?? []).map((c) => [c.id, { x: c.x ?? 0, y: c.y ?? 0 }]));
  let right = 0;
  let bottom = 0;
  const placed: { x: number; y: number; w: number; h: number }[] = [];
  const at = boxes.map((p, i) => {
    if (p === null) return null;
    const spot = spots.get(`n${i}`) ?? { x: MARGIN, y: MARGIN };
    const q = { x: Math.round(spot.x), y: Math.round(spot.y) };
    placed.push({ ...q, w: p.w, h: p.h });
    right = Math.max(right, q.x + p.w);
    bottom = Math.max(bottom, q.y + p.h);
    return q;
  });

  // The corners ELK turned, in order. An edge it routed with no section is
  // drawn between its two rows, which is what it would have been anyway.
  const byId = new Map((answer.edges ?? []).map((e) => [e.id, e.sections ?? []]));
  const routes: Route[] = [];
  for (const { e, id } of request.wires) {
    const pts: Pt[] = [];
    for (const sec of byId.get(id) ?? []) {
      if (pts.length === 0) pts.push({ x: sec.startPoint.x, y: sec.startPoint.y });
      for (const b of sec.bendPoints ?? []) pts.push({ x: b.x, y: b.y });
      pts.push({ x: sec.endPoint.x, y: sec.endPoint.y });
    }
    if (pts.length < 2) {
      const end = (box: number, row: number | undefined, side: "left" | "right"): Pt | null => {
        const p = boxes[box] ?? null;
        const q = at[box] ?? null;
        if (p === null || q === null) return null;
        return { x: side === "right" ? q.x + p.w : q.x, y: q.y + ((row === undefined ? undefined : p.rowTop[row]) ?? p.headTop) };
      };
      const from = end(e.from[0], e.from[1], e.from[0] === e.to ? "left" : "right");
      const to = end(e.to, e.to_row, "left");
      if (from === null || to === null) continue;
      const mid = (from.x + to.x) / 2;
      pts.splice(0, pts.length, from, { x: mid, y: from.y }, { x: mid, y: to.y }, to);
    }
    routes.push({ e, pts: square(pts) });
  }
  separate(routes, placed);
  for (const r of routes) {
    for (const q of r.pts) {
      right = Math.max(right, q.x);
      bottom = Math.max(bottom, q.y);
    }
  }
  return { at, routes, w: right + MARGIN, h: bottom + MARGIN };
}

/** How long the layout of a newly picked template waits for the last template's
 *  before ending it, in milliseconds. Ending it means starting ELK again, which
 *  takes about as long, and nearly every template is laid out sooner. */
const PATIENCE = 250;

/** The arrows that end at one place, which share one label. `from` and `to` are
 *  the last run of the shortest of them: the stretch they all have in common. */
export type Landing = { readonly routes: readonly Route[]; readonly from: Pt; readonly to: Pt };

/**
 * The arrows, gathered by the row they end on.
 *
 * Each arrow used to have a word of its own. Where several end on one row the
 * words were in each other's way: over all templates 1,700 were left out and
 * 1,945 more were moved up, away from their arrow and often beside the row
 * above. A row in an MPEG audio frame said "condition" and "length" twice each.
 */
export function landings(routes: readonly Route[]): Landing[] {
  const by = new Map<string, { routes: Route[]; from: Pt; to: Pt }>();
  for (const r of routes) {
    const to = r.pts[r.pts.length - 1];
    const from = r.pts[r.pts.length - 2];
    if (to === undefined || from === undefined) continue;
    const key = `${r.e.to}:${to.y}`;
    const has = by.get(key);
    if (has === undefined) {
      by.set(key, { routes: [r], from, to });
      continue;
    }
    has.routes.push(r);
    if (Math.abs(to.x - from.x) < Math.abs(has.to.x - has.from.x)) Object.assign(has, { from, to });
  }
  return [...by.values()];
}

/**
 * What an arrow is drawn between: the row at each end, or the title bar where
 * the arrow is about the whole type or its row is behind a fold. One line of a
 * switch can stand for several rows, and is then the same thing for all of them.
 * The same choice as `layoutRequest` makes for where to put the ends.
 */
export function endsOf<T>(e: DiagramEdge, boxes: readonly { readonly rows: readonly T[]; readonly head: T }[]): readonly [T | undefined, T | undefined] {
  const from = boxes[e.from[0]];
  const to = boxes[e.to];
  return [from?.rows[e.from[1]] ?? from?.head, (e.to_row === undefined ? undefined : to?.rows[e.to_row]) ?? to?.head];
}

type Engine = Pick<ELK, "layout" | "terminateWorker">;

/**
 * ELK, running one layout at a time.
 *
 * In a worker of its own, because it is not fast: three hundred boxes and six
 * hundred arrows take most of a second, and a second of a frozen page is a
 * page that looks broken. Off the main thread the boxes are on screen while
 * the arrows are still being worked out, which is the order a reader wants
 * them in anyway. It also keeps the engine's own megabyte and a half out of
 * the view's chunk.
 *
 * A worker takes its messages in turn, and nothing can be said to it while it
 * is busy. CERN ROOT takes seconds, and a reader who picks another template
 * meanwhile would wait for both. So a layout of another template that is still
 * running after `PATIENCE` is ended by ending its worker.
 *
 * An earlier layout of the same template is left to finish. While a file is
 * being counted its diagram is laid out again every so often, and ending the
 * last one each time meant that no worker lived long enough to answer.
 */
export class LayoutRunner {
  private readonly start: () => Promise<Engine>;
  private readonly patience: number;
  /** ELK being fetched, or fetched. One promise, so that two layouts asked for
   *  before it arrives do not start it twice. */
  private elk: Promise<Engine> | null = null;
  /** The layout under way, what it is of, and how to end it. `until` is when it
   *  will be ended, once a layout of something else has been asked for. */
  private busy: { readonly of: unknown; readonly done: Promise<unknown>; readonly end: () => void; until: number | null } | null = null;
  private newest = 0;

  constructor(start: () => Promise<Engine> = startElk, patience = PATIENCE) {
    this.start = start;
    this.patience = patience;
  }

  /** ELK's answer. Null when it could not give one, and when a newer layout was
   *  asked for before this one was done. `of` says which drawing it is for: any
   *  value that is the same for two layouts of the same one. */
  async run(graph: ElkNode, of: unknown): Promise<ElkNode | null> {
    const turn = ++this.newest;
    const before = this.busy;
    if (before !== null) {
      if (before.of === of) await before.done;
      else {
        before.until ??= performance.now() + this.patience;
        const left = before.until - performance.now();
        await Promise.race([before.done, new Promise((r) => setTimeout(r, left))]);
      }
      if (turn !== this.newest) return null;
      if (this.busy === before) before.end();
    }
    let elk: Engine;
    try {
      elk = await (this.elk ??= this.start());
    } catch {
      this.elk = null;
      return null;
    }
    if (turn !== this.newest) return null;
    let end = (): void => {};
    const done = new Promise<ElkNode | null>((settle) => {
      end = () => {
        elk.terminateWorker();
        this.elk = null;
        this.busy = null;
        settle(null);
      };
      elk.layout(graph).then(settle, () => settle(null));
    });
    const mine = { of, done, end, until: null };
    this.busy = mine;
    void done.then(() => {
      if (this.busy === mine) this.busy = null;
    });
    const answer = await done;
    return turn === this.newest ? answer : null;
  }
}

async function startElk(): Promise<ELK> {
  const [{ default: Elk }, { default: Worker }] = await Promise.all([
    import("elkjs/lib/elk-api.js"),
    import("elkjs/lib/elk-worker.min.js?worker"),
  ]);
  return new Elk({ workerFactory: () => new Worker() });
}
