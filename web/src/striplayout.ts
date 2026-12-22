/**
 * Where the strips of the Diagram view go, and the dashed joins between them.
 *
 * `strips.ts` works out which strips there are and what each box opens onto.
 * This takes the sizes the page gave them and says where each goes. Sizes and
 * points only, with no DOM, so that it can be tested without a browser;
 * `diagramview.ts` builds the strips, measures them and puts them in place.
 */
import type { Box, Pt } from "./arrowpaths.ts";
import { MARGIN } from "./diagramlayout.ts";
import type { Item, Strip } from "./strips.ts";

/** Room in a strip drawing: between two strips on one row, and between one row
 *  of strips and the next. The second is wide because the funnels live in it.
 *  (What separates two boxes of one strip is the stylesheet's, since that is
 *  the gap the boxes' own border-collapsing look depends on.) */
const STRIP_APART = 56;
const STRIP_DROP = 64;

/** How many strips one box may open onto before the funnels give way to a rail
 *  over the lot of them. Two funnels side by side read as two; three already
 *  cross each other, and a dozen read as hatching. */
const BUS = 3;

/** How far along the title of a strip a line to it lands, on a strip wide
 *  enough. */
const MENTION_IN = 40;

/** How far under a box its rail is at the least. */
const RAIL_UNDER = 6;

export type StripLayout = {
  /** The top left corner of each strip, in step with the strips. */
  readonly at: readonly Pt[];
  /** The size of the whole drawing. */
  readonly w: number;
  readonly h: number;
};

/**
 * Where each strip goes.
 *
 * A strip hangs under the box that opens it, so the plan is already a tree and
 * the layout is the old tidy one: work out how wide each subtree is, then give
 * each child its share of that width and centre the parent over them. Laying
 * each row out left to right instead would be simpler and would draw every
 * funnel across the whole page.
 */
export function placeStrips(
  strips: readonly Pick<Strip, "depth" | "from">[],
  sizes: readonly { readonly w: number; readonly h: number }[],
): StripLayout {
  /** The strip this one hangs under, or null where a tree starts. Every strip
   *  the plan made hangs under another except the root, but a plan cut off at
   *  the cap can leave one behind; those start a tree of their own rather than
   *  going undrawn. */
  const above = strips.map((s, i) => {
    const up = s.from?.strip;
    return up === undefined || up === i || strips[up] === undefined ? null : up;
  });
  const kids: number[][] = strips.map(() => []);
  for (const [i, up] of above.entries()) if (up !== null) kids[up]?.push(i);
  const span: number[] = strips.map(() => 0);
  for (let i = strips.length - 1; i >= 0; i--) {
    let below = 0;
    for (const c of kids[i] ?? []) below += (span[c] ?? 0) + STRIP_APART;
    span[i] = Math.max(sizes[i]?.w ?? 0, Math.max(0, below - STRIP_APART));
  }
  // One height per row, so the strips of a row line up and the funnels below
  // them all start from the same place.
  const tall: number[] = [];
  for (const [i, s] of strips.entries()) tall[s.depth] = Math.max(tall[s.depth] ?? 0, sizes[i]?.h ?? 0);
  const top: number[] = [];
  let y = MARGIN;
  for (let depth = 0; depth < tall.length; depth++) {
    top.push(y);
    y += (tall[depth] ?? 0) + STRIP_DROP;
  }

  const at: Pt[] = strips.map(() => ({ x: MARGIN, y: MARGIN }));
  let right = 0;
  const place = (i: number, left: number): void => {
    const w = sizes[i]?.w ?? 0;
    const x = left + Math.max(0, ((span[i] ?? 0) - w) / 2);
    at[i] = { x: Math.round(x), y: Math.round(top[strips[i]?.depth ?? 0] ?? MARGIN) };
    right = Math.max(right, x + w);
    let next = left;
    for (const c of kids[i] ?? []) {
      place(c, next);
      next += (span[c] ?? 0) + STRIP_APART;
    }
  };
  let left = MARGIN;
  for (const [i, up] of above.entries()) {
    if (up !== null) continue;
    place(i, left);
    left += (span[i] ?? 0) + STRIP_APART;
  }
  return { at, w: right + MARGIN, h: y + MARGIN };
}

/** One join, as the lines it is drawn with. */
export type Join = {
  /** True for a line to a strip that is drawn under some other box. */
  readonly reference: boolean;
  /** SVG path data, one straight line each. */
  readonly lines: readonly string[];
};

/**
 * The joins out of one box: a funnel down to the strip it opens onto, and a
 * single line to a strip drawn somewhere else.
 *
 * Dashed throughout, and never with an arrowhead. An arrow would be a claim
 * about which way something is read; what these say is only "this is what is
 * in there", which is the same fact whichever end you start from.
 *
 * `box` is where the box is and `strip` says where a strip is, or null for one
 * that is not drawn.
 */
export function joinsFrom(box: Box, links: Item["links"], strip: (index: number) => Box | null): Join[] {
  const foot = { left: box.x, middle: box.x + box.w / 2, right: box.x + box.w, y: box.y + box.h };
  const line = (x1: number, y1: number, x2: number, y2: number): string => `M ${x1} ${y1} L ${x2} ${y2}`;
  const joins: Join[] = [];
  const own: Box[] = [];
  for (const link of links) {
    const to = strip(link.strip);
    if (to === null) continue;
    if (!link.reference) own.push(to);
    // A mention is one line to the title of the strip that holds it, since the
    // strip itself is drawn under whichever box got to it first.
    else joins.push({ reference: true, lines: [line(foot.middle, foot.y, to.x + Math.min(MENTION_IN, to.w / 2), to.y)] });
  }
  if (own.length === 0) return joins;
  if (own.length < BUS) {
    // One or two: the funnel itself, corner to corner.
    joins.push({
      reference: false,
      lines: own.flatMap((b) => [line(foot.left, foot.y, b.x, b.y), line(foot.right, foot.y, b.x + b.w, b.y)]),
    });
    return joins;
  }
  // A choice with a dozen cases would draw a dozen funnels across each other
  // and read as a scribble. One funnel down to a rail over the lot of them, and
  // a tick from the rail into each, says the same thing: any one of these, and
  // nothing else.
  const left = Math.min(...own.map((b) => b.x));
  const right = Math.max(...own.map((b) => b.x + b.w));
  const rail = Math.max(foot.y + RAIL_UNDER, Math.min(...own.map((b) => b.y)) - STRIP_DROP / 3);
  joins.push({
    reference: false,
    lines: [
      line(foot.left, foot.y, left, rail),
      line(foot.right, foot.y, right, rail),
      line(left, rail, right, rail),
      ...own.map((b) => line(b.x + b.w / 2, rail, b.x + b.w / 2, b.y)),
    ],
  });
  return joins;
}
