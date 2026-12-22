/**
 * The shape of the Diagram view's arrows, once ELK has routed them: squaring
 * their corners, moving apart the ones drawn on top of each other, and the arc
 * where one crosses another. Only points and lines, with no DOM, so that it can
 * be tested without a browser.
 */

/** A point in stage units. */
export type Pt = { x: number; y: number };

/** One arrow's corners, in order, from the row it leaves to the row it lands on. */
export type Path = { pts: Pt[] };

/** One straight piece of one arrow, for finding where two of them cross. */
export type Seg = { owner: number; x1: number; y1: number; x2: number; y2: number };

/** The radius of the little arc a line makes where it steps over another, and
 *  how far apart two crossings have to be before both get one. */
const HOP = 4;

/**
 * A routed path with every corner square.
 *
 * ELK routes orthogonally, so its corners are already square to within what
 * floating point does to them; this drops the rounding and the points that
 * carry no turn. A path of exactly horizontal and vertical pieces is what the
 * hop-over below needs, and what lets the browser test say a crossing is at a
 * right angle rather than nearly one.
 */
export function square(pts: Pt[]): Pt[] {
  const out: Pt[] = [];
  for (const raw of pts) {
    const p = { x: Math.round(raw.x * 2) / 2, y: Math.round(raw.y * 2) / 2 };
    const last = out[out.length - 1];
    if (last === undefined) {
      out.push(p);
      continue;
    }
    // A step that is neither one thing nor the other is squared off through the
    // corner nearest the way it was already going.
    if (Math.abs(p.x - last.x) > 0.5 && Math.abs(p.y - last.y) > 0.5) out.push({ x: p.x, y: last.y });
    if (Math.abs(p.x - last.x) > 0.5 || Math.abs(p.y - last.y) > 0.5) out.push(p);
  }
  // Three points in a line are two points.
  const trimmed: Pt[] = [];
  for (const p of out) {
    const a = trimmed[trimmed.length - 2];
    const b = trimmed[trimmed.length - 1];
    if (a !== undefined && b !== undefined) {
      const straight =
        (Math.abs(a.x - b.x) < 0.5 && Math.abs(b.x - p.x) < 0.5) || (Math.abs(a.y - b.y) < 0.5 && Math.abs(b.y - p.y) < 0.5);
      if (straight) trimmed.pop();
    }
    trimmed.push(p);
  }
  return trimmed;
}

/**
 * One arrow as an SVG path, with a small arc wherever it steps over another.
 *
 * The hop goes on the horizontal piece, always, so that two arrows crossing
 * never both hop and the reader learns one rule. Its own verticals are not
 * stepped over, and neither is a crossing so near a corner that the arc would
 * swallow the turn.
 */
export function hopped(pts: Pt[], verticals: Seg[], self: number): string {
  let d = "";
  for (let k = 0; k < pts.length; k++) {
    const p = pts[k];
    if (p === undefined) continue;
    if (k === 0) {
      d = `M ${p.x} ${p.y}`;
      continue;
    }
    const q = pts[k - 1];
    if (q === undefined) continue;
    if (Math.abs(p.y - q.y) > 0.5) {
      d += ` L ${p.x} ${p.y}`;
      continue;
    }
    // Rightwards or leftwards, the crossings are taken in the order they are
    // met, and only the ones with room for an arc on both sides.
    const lo = Math.min(q.x, p.x) + 1;
    const hi = Math.max(q.x, p.x) - 1;
    const over = verticals
      .filter((v) => v.owner !== self && v.x1 > lo && v.x1 < hi && v.y1 < p.y - 0.5 && v.y2 > p.y + 0.5)
      .map((v) => v.x1)
      .sort((a, b) => a - b);
    const going = p.x > q.x ? 1 : -1;
    const order = going === 1 ? over : over.reverse();
    let last = q.x;
    for (const x of order) {
      // Two crossings closer together than one arc is wide are one arc: two
      // overlapping semicircles are a scribble, and what the mark is for is
      // saying "these do not join", which one of them says for both.
      if (Math.abs(x - last) < HOP * 2 && last !== q.x) continue;
      d += ` L ${x - HOP * going} ${p.y}`;
      // Bulging upwards whichever way the line is travelling, which in a
      // y-down space is a clockwise sweep going right and anticlockwise going
      // left.
      d += ` A ${HOP} ${HOP} 0 0 ${going === 1 ? 1 : 0} ${x + HOP * going} ${p.y}`;
      last = x;
    }
    d += ` L ${p.x} ${p.y}`;
  }
  return d;
}

/** A box on the drawing, which an arrow must not be moved across. */
export type Box = { x: number; y: number; w: number; h: number };

/** How far apart two arrows are put when one is moved off the other, and how
 *  much room a moved arrow leaves beside a box. */
const STEP = 4;

/** Two arrows closer than this are read as one line. */
const SAME_LINE = 2;

/** The most steps an arrow is moved, either way: 120 units, which is the gap
 *  between two columns of boxes. */
const MOST_STEPS = 30;

/** The shortest an arrow's first or last piece may be made. The arrowhead is
 *  drawn on the last piece and is about 7 units long. */
const SHORTEST_END = 8;

/** How many times both directions are gone over. Moving an upright piece makes
 *  the level pieces either side of it longer or shorter, which can put one of
 *  them on top of another arrow. */
const ROUNDS = 3;

/** One level or upright piece of an arrow: `pts[k - 1]` to `pts[k]`. `at` is
 *  the y of a level piece or the x of an upright one, and it runs from `lo` to
 *  `hi` the other way. */
type Piece = { route: number; k: number; at: number; lo: number; hi: number };

/**
 * Move apart the arrows that ELK drew on top of each other.
 *
 * Two rows in two different boxes can sit at the same y, and an arrow leaving
 * each of them runs level at that y. Where their x ranges overlap, the two look
 * like one arrow. ELK does not fix that, because it never compares arrows that
 * are in different columns of the layout.
 *
 * ELK still decides the routes. This only moves a middle piece of an arrow
 * sideways, to the nearest place that:
 *
 * - is not on or right beside another arrow,
 * - does not cross a box, and
 * - leaves the arrow's first and last pieces pointing the way they did, long
 *   enough to see.
 *
 * The first and last pieces are never moved, because they have to stay level
 * with their rows. An arrow with nowhere to go is left where ELK put it.
 */
export function separate(routes: readonly Path[], boxes: readonly Box[]): void {
  for (let round = 0; round < ROUNDS; round++) {
    const level = separateAlong(routes, boxes, true);
    const upright = separateAlong(routes, boxes, false);
    if (!level && !upright) return;
  }
}

/** One pass of `separate` over the level pieces, or over the upright ones. True
 *  if anything moved. */
function separateAlong(routes: readonly Path[], boxes: readonly Box[], level: boolean): boolean {
  const all: Piece[] = [];
  const movable: Piece[] = [];
  for (const [route, { pts }] of routes.entries()) {
    for (let k = 1; k < pts.length; k++) {
      const a = pts[k - 1];
      const b = pts[k];
      if (a === undefined || b === undefined || Math.abs(a.y - b.y) < 0.5 !== level) continue;
      const piece = level
        ? { route, k, at: a.y, lo: Math.min(a.x, b.x), hi: Math.max(a.x, b.x) }
        : { route, k, at: a.x, lo: Math.min(a.y, b.y), hi: Math.max(a.y, b.y) };
      all.push(piece);
      if (k > 1 && k < pts.length - 1) movable.push(piece);
    }
  }
  movable.sort((p, q) => p.at - q.at || p.lo - q.lo);

  let moved = false;
  // The pieces whose place is decided. Of several on one line, the first stays
  // and the others move off it.
  const settled = new Set(all);
  for (const p of movable) settled.delete(p);
  for (const p of movable) {
    const beside = all.filter((q) => q.route !== p.route && q.lo < p.hi - 1 && p.lo < q.hi - 1);
    settled.add(p);
    if (!beside.some((q) => settled.has(q) && Math.abs(q.at - p.at) < SAME_LINE)) continue;
    const pts = routes[p.route]?.pts ?? [];
    const a = pts[p.k - 1];
    const b = pts[p.k];
    if (a === undefined || b === undefined) continue;
    const free: number[] = [];
    for (let n = 1; n <= MOST_STEPS * 2; n++) {
      // One step one way, one step the other, then two steps each way.
      const to = p.at + STEP * Math.ceil(n / 2) * (n % 2 === 1 ? 1 : -1);
      if (beside.some((q) => Math.abs(q.at - to) < STEP)) continue;
      if (canMove(pts, p.k, to, level, boxes)) free.push(to);
    }
    // The nearest free place, unless stretching the arrow to reach it draws it
    // along another arrow and a place further off does not.
    const covers = coversAnother(routes, p, level);
    const to = free.find((x) => !covers(x)) ?? free[0];
    if (to === undefined) continue;
    if (level) a.y = b.y = to;
    else a.x = b.x = to;
    p.at = to;
    moved = true;
  }
  return moved;
}

/**
 * A test for one piece of an arrow: would moving it to `to` stretch the pieces
 * either side of it along another arrow?
 *
 * It happens when one arrow leaves its row at the same y as another arrives at
 * a row in the next column. The first has to turn before the second does, or
 * the two run along the same line. Arrows that leave or arrive at the same row
 * are not counted, because they share that line anyway.
 */
function coversAnother(routes: readonly Path[], p: Piece, level: boolean): (to: number) => boolean {
  const pts = routes[p.route]?.pts ?? [];
  const near = (u: Pt | undefined, v: Pt | undefined): boolean =>
    u !== undefined && v !== undefined && Math.abs(u.x - v.x) < SAME_LINE && Math.abs(u.y - v.y) < SAME_LINE;
  const others = routes.filter((r, i) => i !== p.route && !near(r.pts[0], pts[0]) && !near(r.pts[r.pts.length - 1], pts[pts.length - 1]));
  // Along and across the pieces either side, which run at right angles to `p`.
  const along = (q: Pt): number => (level ? q.y : q.x);
  const across = (q: Pt): number => (level ? q.x : q.y);
  const sides = [
    { end: pts[p.k - 2], corner: pts[p.k - 1] },
    { end: pts[p.k + 1], corner: pts[p.k] },
  ].flatMap(({ end, corner }) => {
    if (end === undefined || corner === undefined) return [];
    const runs: { lo: number; hi: number }[] = [];
    for (const { pts: q } of others) {
      for (let k = 1; k < q.length; k++) {
        const u = q[k - 1];
        const v = q[k];
        if (u === undefined || v === undefined) continue;
        if (Math.abs(across(u) - across(end)) >= SAME_LINE || Math.abs(across(v) - across(end)) >= SAME_LINE) continue;
        runs.push({ lo: Math.min(along(u), along(v)), hi: Math.max(along(u), along(v)) });
      }
    }
    return [{ end: along(end), corner: along(corner), runs }];
  });
  return (to) =>
    sides.some(({ end, corner, runs }) =>
      runs.some((r) => {
        const shared = (x: number): number => Math.min(Math.max(end, x), r.hi) - Math.max(Math.min(end, x), r.lo);
        return shared(to) > Math.max(1, shared(corner));
      }),
    );
}

/** Whether the piece from `pts[k - 1]` to `pts[k]` can be moved to `to` without
 *  crossing a box, or turning round or squashing the arrow's first or last
 *  piece. The pieces either side of it stretch to follow. */
function canMove(pts: readonly Pt[], k: number, to: number, level: boolean, boxes: readonly Box[]): boolean {
  const before = pts[k - 2];
  const a = pts[k - 1];
  const b = pts[k];
  const after = pts[k + 1];
  if (before === undefined || a === undefined || b === undefined || after === undefined) return false;
  const along = (p: Pt): number => (level ? p.y : p.x);
  const keeps = (end: Pt, corner: Pt): boolean => {
    const was = along(corner) - along(end);
    return (to - along(end)) * Math.sign(was) >= Math.min(SHORTEST_END, Math.abs(was));
  };
  if (k === 2 && !keeps(before, a)) return false;
  if (k === pts.length - 2 && !keeps(after, b)) return false;
  const a2 = level ? { x: a.x, y: to } : { x: to, y: a.y };
  const b2 = level ? { x: b.x, y: to } : { x: to, y: b.y };
  return !boxes.some((box) => crosses(a2, b2, box, STEP) || crosses(before, a2, box, 0) || crosses(b2, after, box, 0));
}

/** Whether a level or upright line goes through a box, or passes within `room`
 *  of it. Touching the edge is not going through it. */
function crosses(a: Pt, b: Pt, box: Box, room: number): boolean {
  return (
    Math.max(a.x, b.x) > box.x - room &&
    Math.min(a.x, b.x) < box.x + box.w + room &&
    Math.max(a.y, b.y) > box.y - room &&
    Math.min(a.y, b.y) < box.y + box.h + room
  );
}

/** The label where arrows end, as measured: the straight run it goes beside, its
 *  size, and how far below its baseline its letters go. */
export type Word = { from: Pt; to: Pt; w: number; h: number; drop: number };

/** How far above its arrow a word sits. */
const WORD_RISE = 3;

/** How far up a word is moved at a time to get clear, and how many times. */
const WORD_STEP = 10;
const WORD_STEPS = 6;

/**
 * Where the middle of each word's baseline goes, or null for one there is no
 * room for.
 *
 * Over the middle of the arrow's last run, beside where it lands: that is the
 * row the reader is looking at when they follow it back. A run between two
 * fields of the same box is often shorter than its word, and the boxes are
 * drawn over the words, so there the word is moved back until it ends before
 * the box. If that place is taken it is moved up a line at a time. A word with
 * no clear place is left out, since half a word or two on top of each other are
 * less readable than none, and the arrow still says what it is on hover.
 */
export function placeWords(words: readonly Word[], boxes: readonly Box[]): (Pt | null)[] {
  const taken: Box[] = [];
  return words.map(({ from, to, w, h, drop }) => {
    const middle = (from.x + to.x) / 2;
    const back = to.x - Math.sign(to.x - from.x) * (w / 2 + WORD_RISE);
    const level = Math.abs(from.y - to.y) < 0.5 ? to.y : (from.y + to.y) / 2;
    const x = Math.abs(to.x - from.x) < w + 2 * WORD_RISE ? back : middle;
    for (let step = 0; step < WORD_STEPS; step++) {
      const y = level - WORD_RISE - step * WORD_STEP;
      const r = { x: x - w / 2 - 1, y: y + drop - h - 1, w: w + 2, h: h + 2 };
      if (taken.some((t) => overlap(t, r)) || boxes.some((b) => overlap(b, r))) continue;
      taken.push(r);
      return { x, y };
    }
    return null;
  });
}

/**
 * The arrows nearest to a point, by index, or none when the nearest is further
 * than `reach`. Arrows that end on one row share their last stretch, so a point
 * there is on all of them.
 */
export function arrowsNear(routes: readonly Path[], at: Pt, reach: number): number[] {
  const far = routes.map(({ pts }) => {
    let least = Infinity;
    for (let k = 1; k < pts.length; k++) {
      const a = pts[k - 1];
      const b = pts[k];
      if (a === undefined || b === undefined) continue;
      const dx = Math.max(Math.min(a.x, b.x) - at.x, 0, at.x - Math.max(a.x, b.x));
      const dy = Math.max(Math.min(a.y, b.y) - at.y, 0, at.y - Math.max(a.y, b.y));
      least = Math.min(least, Math.hypot(dx, dy));
    }
    return least;
  });
  const least = far.reduce((a, b) => Math.min(a, b), Infinity);
  return least > reach ? [] : far.flatMap((d, i) => (d - least < 0.5 ? [i] : []));
}

function overlap(a: Box, b: Box): boolean {
  return a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
}
