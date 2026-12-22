// Measures the arrows the Diagram view has drawn, for the browser tests. The
// page is only asked for what is on it, and the measuring is done here.
import assert from "node:assert/strict";

/** How much of a line two arrows to different places may share, in stage
 *  units. Past this they are read as one arrow. */
const MOST_SHARED = 14;

/** How far an arrow's end may be from the middle of its row. A row with an
 *  arrow in and an arrow out on its left has each put 3 units off the middle,
 *  and rounding adds one more. Half a row is about 8. */
const MOST_OFF_ROW = 5;

/** Every arrow's path and word, and every box's edges and row middles, in stage
 *  units. */
export function readDrawing(page) {
  return page.evaluate(() => {
    const stage = document.querySelector(".dv-stage");
    const k = new DOMMatrixReadOnly(getComputedStyle(stage).transform).a || 1;
    const sr = stage.getBoundingClientRect();
    return {
      paths: [...document.querySelectorAll(".dv-edge path")].map((p) => p.getAttribute("d") || ""),
      words: [...document.querySelectorAll(".dv-edge-label")].map((t) => {
        const b = t.getBBox();
        return { left: b.x, right: b.x + b.width, top: b.y, bottom: b.y + b.height };
      }),
      boxes: [...document.querySelectorAll(".dv-box")].map((b) => {
        const br = b.getBoundingClientRect();
        return {
          left: (br.left - sr.left) / k,
          right: (br.right - sr.left) / k,
          top: (br.top - sr.top) / k,
          bottom: (br.bottom - sr.top) / k,
          mids: [...b.querySelectorAll(".dv-row, .dv-box-name")].map((r) => {
            const rr = r.getBoundingClientRect();
            return (rr.top + rr.height / 2 - sr.top) / k;
          }),
        };
      }),
    };
  });
}

/** An arrow as its corners, its straight pieces, and the arcs where it steps
 *  over another. Its path has only `M`, `L` and `A` in it. */
function shape(d, owner) {
  const pts = [];
  const hops = [];
  let at = null;
  for (const m of d.trim().matchAll(/([MLA])\s+([-\d.\s]+)/g)) {
    const n = m[2].trim().split(/\s+/).map(Number);
    // `A r r 0 0 sweep x y`: the line carries on from where the arc lands.
    const to = m[1] === "A" ? { x: n[5], y: n[6] } : { x: n[0], y: n[1] };
    if (m[1] === "A" && at !== null) hops.push({ x: (at.x + to.x) / 2, y: at.y });
    at = to;
    pts.push(to);
  }
  const segs = [];
  for (let i = 1; i < pts.length; i++) {
    const a = pts[i - 1];
    const b = pts[i];
    const level = Math.abs(a.y - b.y) <= 0.6;
    const upright = Math.abs(a.x - b.x) <= 0.6;
    if (level === upright) continue;
    segs.push(
      level
        ? { owner, level, at: a.y, lo: Math.min(a.x, b.x), hi: Math.max(a.x, b.x) }
        : { owner, level, at: a.x, lo: Math.min(a.y, b.y), hi: Math.max(a.y, b.y) },
    );
  }
  return { pts, segs, hops, start: pts[0], end: pts[pts.length - 1] };
}

const near = (u, v) => Math.abs(u.x - v.x) < 1.5 && Math.abs(u.y - v.y) < 1.5;

export function measureArrows({ paths, words, boxes }) {
  // A path with NaN in it draws nothing, and a screenshot does not show that.
  const badPaths = paths.filter((d) => /NaN|undefined/.test(d) || !d.startsWith("M")).length;
  const all = paths.map(shape).filter((e) => e.pts.length > 1);

  // How far each arrow's ends are from the nearest row of the box they touch,
  // and whether each sets off away from that box and arrives going into it.
  let worstDrift = 0;
  let offRow = 0;
  let backwards = 0;
  for (const e of all) {
    // The next point along that is somewhere else: an arc can begin right at
    // the end of an arrow, and the line up to it then has no length.
    const elsewhere = (p) => (q) => !near(p, q);
    for (const [p, next] of [
      [e.start, e.pts.find(elsewhere(e.start))],
      [e.end, e.pts.findLast(elsewhere(e.end))],
    ]) {
      let best = Infinity;
      let side = 0;
      for (const b of boxes) {
        const onLeft = Math.abs(p.x - b.left) <= 2;
        if ((!onLeft && Math.abs(p.x - b.right) > 2) || p.y < b.top || p.y > b.bottom) continue;
        for (const y of b.mids) {
          if (Math.abs(y - p.y) >= best) continue;
          best = Math.abs(y - p.y);
          side = onLeft ? -1 : 1;
        }
      }
      if (best === Infinity) {
        offRow++;
        continue;
      }
      worstDrift = Math.max(worstDrift, best);
      if (best > MOST_OFF_ROW) offRow++;
      if (next === undefined || (next.x - p.x) * side <= 0) backwards++;
    }
  }

  // Along each line, the longest stretch two arrows share, counted apart for
  // arrows that share an end. Several arrows out of one field, or into one
  // field, have to share that end.
  let apart = 0;
  let together = 0;
  const level = all.flatMap((e) => e.segs.filter((s) => s.level)).sort((a, b) => a.at - b.at);
  const upright = all.flatMap((e) => e.segs.filter((s) => !s.level)).sort((a, b) => a.at - b.at);
  const arrows = paths.map(shape);
  for (const list of [level, upright]) {
    for (let i = 0; i < list.length; i++) {
      for (let j = i + 1; j < list.length && list[j].at - list[i].at <= 1; j++) {
        const [a, b] = [list[i], list[j]];
        const run = Math.min(a.hi, b.hi) - Math.max(a.lo, b.lo);
        if (a.owner === b.owner || run <= 0) continue;
        const [p, q] = [arrows[a.owner], arrows[b.owner]];
        if (near(p.end, q.end) || near(p.start, q.start)) together = Math.max(together, run);
        else apart = Math.max(apart, run);
      }
    }
  }

  // Every place a level piece crosses an upright one, and whether it steps over
  // it. Without the arc, a crossing looks like two arrows joining.
  let crossings = 0;
  let crossingsWithoutHop = 0;
  for (const h of level) {
    const { hops } = arrows[h.owner];
    for (const v of upright) {
      if (v.at >= h.hi - 1) break;
      if (v.at <= h.lo + 1 || v.owner === h.owner || h.at <= v.lo + 1 || h.at >= v.hi - 1) continue;
      crossings++;
      // Two crossings closer than one arc is wide share an arc.
      if (!hops.some((p) => Math.abs(p.x - v.at) <= 9 && Math.abs(p.y - h.at) < 3)) crossingsWithoutHop++;
    }
  }

  // The boxes are drawn over the words, so a word that overlaps one is cut off.
  const overlap = (a, b) => Math.min(a.right, b.right) - Math.max(a.left, b.left) > 1 && Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top) > 1;
  // Every row that an arrow ends on has one label, whatever number end there.
  const ends = new Set(all.map((e) => `${Math.round(e.end.x)}:${e.end.y}`));
  const hiddenWords = words.filter((w) => boxes.some((b) => overlap(w, b))).length;
  const wordsOnWords = words.filter((w, i) => words.some((v, j) => j > i && overlap(w, v))).length;

  const tenth = (n) => Math.round(n * 10) / 10;
  return {
    arrows: all.length,
    badPaths,
    worstDrift: tenth(worstDrift),
    offRow,
    backwards,
    crossings,
    crossingsWithoutHop,
    worstShared: tenth(apart),
    worstSharedFanIn: tenth(together),
    words: words.length,
    rowsWithoutWords: ends.size - words.length,
    hiddenWords,
    wordsOnWords,
  };
}

/** What is wrong with a drawing's arrows, in words. Empty when nothing is. */
export function arrowFaults(m) {
  return [
    m.badPaths > 0 && `${m.badPaths} arrows have a broken path`,
    m.offRow > 0 && `${m.offRow} arrow ends are more than ${MOST_OFF_ROW} units from the middle of a row (worst ${m.worstDrift})`,
    m.backwards > 0 && `${m.backwards} arrow ends point the wrong way`,
    m.worstShared > MOST_SHARED && `two arrows to different places share ${m.worstShared} units of one line`,
    m.rowsWithoutWords !== 0 && `${m.words} labels for ${m.words + m.rowsWithoutWords} rows that arrows end on`,
    m.hiddenWords > 0 && `${m.hiddenWords} of ${m.words} words are partly hidden behind a box`,
    m.wordsOnWords > 0 && `${m.wordsOnWords} words are drawn over another`,
    m.crossingsWithoutHop > 0 && `${m.crossingsWithoutHop} of ${m.crossings} crossings have no arc`,
  ].filter(Boolean);
}

export function assertArrows(m) {
  assert.deepEqual(arrowFaults(m), []);
}
