// What the field column asks the core for, and what it keeps while it waits.
//
// Two questions, one for each half of the column: which fields are on screen
// (`spansForView`) and what the elements of a folded run read as
// (`runsForView`). Both are answered over the wire from the core, both can
// come back later than the frame that asked, and both have the same rule:
// **the last answer stands until the next one is ready**. Scrolling one step
// through a program is what that is for. The reply for the new window takes
// several goes, and blanking the column for every one of them makes the whole
// column flicker off for as long as the reading takes.
//
// Nothing here draws. The view asks, gets values back, and places them: where
// the spans land on the rows is `chipplan.ts`, and what shape the values take
// is `valuelayout.ts`. Keeping the waiting here is what lets the view's draw
// path be a function of what it was handed.

import type { Cell, Doc, Span } from "./doc.ts";
import { fieldStart } from "./hexcell.ts";
import { SPAN_LIMIT } from "./hexchips.ts";
import type { RunCells } from "./valuetable.ts";
import { cellLabel } from "./valuelayout.ts";
import { drawnPieces } from "./linepieces.ts";
import { unreadTitle } from "./unreadable.ts";

/** The most cells one byte on screen can be worth. A `q2_k` block packs four
 *  weights into every byte, which is the densest type the core takes apart;
 *  `q4` and `q5` are two. A screenful of anything else is far below this. */
const CELLS_PER_BYTE = 4;
/** The scales are on top of the weights: `q2_k` keeps sixteen of them plus two
 *  more per 84-byte block, so a byte is worth a fifth of a scale. Rounded up
 *  to a quarter, since being short by a few would cut the tail off a screen. */
const SCALES_PER_BYTE = 0.25;
/** How far past the window `runCells` reads, in windows: one either side, so a
 *  scroll of a row costs nothing. Mirrors the margin in `runCells`. */
const WINDOWS_READ = 3;
/** A ceiling on one ask however dense the run is. A run past this is read a
 *  window at a time instead, which costs a call per scroll rather than one per
 *  screenful, and is what the cache's `reached` is for. Thirty thousand is a
 *  wide window of `q2_k`, and the ask is not free: measured over a `q4_0`
 *  tensor a call fetching three thousand cells took about eight milliseconds,
 *  so a full one is several frames' worth. It is paid once per three
 *  screenfuls rather than once per scroll, which is what makes that bearable
 *  and what the ceiling is here to keep true. */
const VALUE_CEILING = 30000;
/**
 * How long an ask for spans may take before the draw stops waiting for it.
 *
 * Under this, the answer is worth having in the draw that wants it: booking
 * a frame to ask instead means every step of a scroll is drawn twice, once
 * with the chips of the window before it. Over it, which is what a window
 * inside a compressed stream costs while it decodes enough bits to say what
 * is there, the bytes go up without waiting and the chips follow.
 */
const SPAN_BUDGET_MS = 4;

/** How many elements of one run to read for a window this wide. Worked out
 *  rather than fixed, because how many cells a byte is worth is the run's
 *  business: one for a run of samples, four for a `q2_k` tensor. */
function valueLimit(windowBytes: number): number {
  const dense = windowBytes * WINDOWS_READ * (CELLS_PER_BYTE + SCALES_PER_BYTE);
  return Math.min(VALUE_CEILING, Math.max(2000, Math.ceil(dense)));
}

/** What one element of a run is, from what the run is: `i16 le[]` holds an
 *  `i16 le`. The core writes the brackets; nothing else is taken off. */
const elementType = (type: string): string => type.replace(/\[\]$/, "");

/** What one ask for spans came back with. `error` is the template failing to
 *  read what is here, which an empty column would not say. */
export type SpanAnswer = { spans: Span[]; more: boolean; error: string | null };

/** An answer kept: the window it was asked for, and the stretch of file its
 *  spans cover, which is usually more. */
type SpanCache = SpanAnswer & { readonly key: string; readonly from: number; readonly to: number };

/** How many answers are kept for a screen of several runs of rows: more than
 *  one screen can hold, so a scroll of a row does not ask for them all again. */
const RUN_ANSWERS = 96;

/** What the core said about a window, with the stretch the spans cover. */
function answered(key: string, start: number, count: number, spans: Span[], max: number): SpanCache {
  const first = spans[0];
  const last = spans.at(-1);
  return {
    key,
    from: Math.min(start, Math.ceil((first?.offset_bits ?? start * 8) / 8)),
    to: Math.max(start + count, last === undefined ? 0 : Math.floor((last.offset_bits + last.size_bits) / 8)),
    spans,
    more: spans.length >= max,
    error: null,
  };
}

export class ValueFetch {
  /** Ask the core again for whatever is on screen by then, and draw with it. */
  constructor(
    private readonly doc: Doc,
    private readonly redraw: () => void,
  ) {}

  /** The last answered spans, and the stretch of file they were asked for.
   *  Kept past the view moving: while the next answer is still being worked
   *  out, the rows these still cover keep their chips. */
  private spanCache: SpanCache | null = null;
  /** The same for a screen whose rows are in several runs, the latest first. A
   *  structure of gigabytes can be closed between two of them, so there is no
   *  one window to ask about. See `spansForRuns`. */
  private runCaches: SpanCache[] = [];
  /** Whether this draw is the one that asks the core for spans, rather than
   *  the one that gets the bytes on screen first. See `spansForView`. */
  private spansNow = false;
  /** How long the last answered ask took. A cheap one is worth waiting for
   *  inside the draw that wants it; a dear one is what the frame booked
   *  below is for. Starts high so the first window of a file is drawn before
   *  anything is known about what reading it costs. */
  private spanCost = Infinity;
  /** The frame already booked to ask for spans, so that a burst of draws books
   *  one. Cleared when it runs. */
  private spansSoon: number | null = null;
  /** The window already asked about once this way. A second draw on the same
   *  window asks outright rather than booking another frame, so a reply that
   *  needs several goes still gets them. */
  private spansAsked: string | null = null;
  /** The elements of the runs on screen, kept between draws and read again
   *  only when the view has left what was fetched. A scroll of one row must
   *  not cost a screenful of elements. Keyed by the run's path; emptied
   *  whenever the document or the template changes. */
  private readonly cellCache = new Map<string, { from: number; to: number; cells: Cell[]; path: readonly number[] }>();
  /** The widest text each run has shown, kept past the cells themselves. Which
   *  layout a run gets is decided from the widest value on screen, and a value
   *  a digit longer scrolling into view would otherwise take every row of that
   *  run from the aligned layout to the uniform one and back again. Kept as
   *  the text rather than a width, so it survives a change of font. */
  private readonly runWidest = new Map<string, string>();
  /** The runs that have drawn a record as segments, kept for the same reason
   *  as `runWidest`: the layout that follows from it must not change back and
   *  forth as the reader scrolls. */
  private readonly runPieced = new Set<string>();

  /** Forget the elements, keep what the runs have been. Turning the column on
   *  and off must not let a run take the aligned layout back after a wider
   *  value has already been seen in it. */
  forgetCells(): void {
    this.cellCache.clear();
  }

  /** Forget everything: the bytes themselves have changed, so a run is not the
   *  run it was and nothing read off the old ones stands. */
  forgetAll(): void {
    this.spanCache = null;
    this.runCaches = [];
    this.spansAsked = null;
    this.spanCost = Infinity;
    this.cellCache.clear();
    this.runWidest.clear();
    this.runPieced.clear();
  }

  /** Forget the spans alone, for a change of shape that leaves the bytes as
   *  they were. */
  forgetSpans(): void {
    this.spanCache = null;
    this.runCaches = [];
    this.spansAsked = null;
    // What the last template cost says nothing about what this one will: a
    // template that reads a compressed stream is the one the booked frame is
    // there for, and its first window has to be found out about, not assumed.
    this.spanCost = Infinity;
  }

  /** Have the next draw wait for the core's answer however long the last one
   *  took, for a draw that has to know how tall the rows come out. */
  askNow(): void {
    this.spansNow = true;
  }

  /**
   * Spans for a screen whose rows come in several runs, one answer per run.
   *
   * The same rules as `spansForView`: what is known is drawn, and what is not
   * is asked for here while that is quick and on the next frame once it is
   * not. The bytes between two runs are never asked about.
   */
  spansForRuns(runs: readonly { readonly start: number; readonly count: number }[]): SpanAnswer[] {
    const wait = this.spansNow;
    this.spansNow = false;
    const began = performance.now();
    return runs.map(({ start, count }) => {
      const key = `${start}:${count}:${this.doc.template ?? ""}`;
      const known = this.spanCache === null ? this.runCaches : [...this.runCaches, this.spanCache];
      const hit = known.find((c) => c.key === key || (!c.more && c.from <= start && c.to >= start + count));
      if (hit !== undefined) return hit;
      const near = known.find((c) => c.from < start + count && start < c.to);
      const kept: SpanAnswer = near === undefined ? { spans: [], more: false, error: null } : { spans: near.spans, more: near.more, error: null };
      if (!wait && performance.now() - began > SPAN_BUDGET_MS) {
        this.askForSpansSoon();
        return kept;
      }
      const max = Math.min(SPAN_LIMIT, count * 8);
      const r = this.doc.spans(start * 8, (start + count) * 8, max);
      if (r.status === "pending" || r.status === "working") return kept;
      if (r.status === "error") return { spans: [], more: false, error: r.message };
      const answer = answered(key, start, count, r.node, max);
      this.runCaches = [answer, ...this.runCaches].slice(0, RUN_ANSWERS);
      return answer;
    });
  }

  /** Spans for the rows on screen.
   *
   *  An answer that is not ready yet leaves the last one on screen for the
   *  rows it still covers, and only the rows past it empty. */
  spansForView(start: number, count: number): SpanAnswer {
    const key = `${start}:${count}:${this.doc.template ?? ""}`;
    if (this.spanCache?.key === key) return this.spanCache;
    // Spans describe whole fields, not just the requested bytes. A large PNG
    // IDAT can cover thousands of screens: reuse that answer until a field
    // boundary enters the window. Incomplete answers cannot promise coverage.
    const cached = this.spanCache;
    if (cached !== null && !cached.more && cached.from <= start && cached.to >= start + count) return cached;
    // The core's answer for a window nobody has asked about yet can take
    // longer than a frame: inside a compressed stream it has bits to decode
    // before it can say what is there. The bytes do not wait for it. A draw
    // that lands on an unanswered window puts the hex up with the chips the
    // last answer left, and books the next frame to ask. That frame asks about
    // wherever the view is by then, so a second wheel step before the first
    // answer lands replaces the question rather than queueing behind it.
    if (!this.spansNow && this.spanCost > SPAN_BUDGET_MS && this.spanCache !== null && this.spansAsked !== key) {
      this.askForSpansSoon();
      const kept = this.spanCache;
      const overlaps = kept.from < start + count && start < kept.to;
      return overlaps ? { spans: kept.spans, more: kept.more, error: null } : { spans: [], more: false, error: null };
    }
    this.spansNow = false;
    this.spansAsked = key;
    const max = Math.min(SPAN_LIMIT, count * 8);
    const began = performance.now();
    const r = this.doc.spans(start * 8, (start + count) * 8, max);
    // Pending: the bytes are on their way. Working: the structure is still
    // being worked out. Both come back on their own, and until they do the
    // last answer stands wherever it reaches. `placeChips` draws only the
    // spans that fall on screen, so the rows past it are left empty.
    if (r.status === "pending" || r.status === "working") {
      const kept = this.spanCache;
      if (kept === null || kept.to <= start || start + count <= kept.from) {
        return { spans: [], more: false, error: null };
      }
      return { spans: kept.spans, more: kept.more, error: null };
    }
    // The template cannot read what is here, usually after an edit that
    // changed a length, and an empty column would not say that.
    if (r.status === "error") return { spans: [], more: false, error: r.message };
    // What that cost, remembered so the next draw knows whether to wait for
    // it. Eased down rather than replaced, so one slow window keeps the
    // frame booked for a few draws instead of exactly one.
    this.spanCost = Math.max(performance.now() - began, this.spanCost === Infinity ? 0 : this.spanCost * 0.6);
    this.spanCache = answered(key, start, count, r.node, max);
    return this.spanCache;
  }

  /** Book the next frame to ask the core for the spans of whatever is on
   *  screen then, and draw again with them. One booking at a time. */
  private askForSpansSoon(): void {
    if (this.spansSoon !== null) return;
    this.spansSoon = requestAnimationFrame(() => {
      this.spansSoon = null;
      this.spansNow = true;
      try {
        this.redraw();
      } finally {
        this.spansNow = false;
      }
    });
  }

  /**
   * The elements of one folded run over a stretch of it, from the cache where
   * the cache reaches and from the core where it does not.
   *
   * A screenful either side is read at a time, so scrolling a row at a time
   * does not ask again for what is already here; an answer that is not ready
   * yet leaves the last table on screen, the way the spans do. What is kept
   * reaches past the window on purpose, and the rows it falls outside drop it.
   */
  private runCells(s: Span, fromBit: number, toBit: number, limit: number): { readonly cells: Cell[]; readonly path: readonly number[] } | null {
    const key = s.path.join(",");
    const had = this.cellCache.get(key);
    if (had !== undefined && had.from <= fromBit && had.to >= toBit) return had;
    const margin = toBit - fromBit;
    const end = s.offset_bits + s.size_bits;
    const from = Math.max(s.offset_bits, fromBit - margin);
    const to = Math.min(end, toBit + margin);
    const r = this.doc.runCells(s.path, from, to, limit);
    // Still on its way: what was read last time stands until it arrives, so
    // the table does not blink off for every step of a scroll.
    if (r.status !== "ok") return had ?? null;
    // A cell whose bytes cannot be read is drawn as the bytes are, as `??`.
    const cells = r.node.map((c) => (c.unread === undefined || c.text !== "" ? c : { ...c, label: "??", text: unreadTitle(c) ?? "" }));
    // The limit may have stopped the answer short of what was asked for, and
    // what is cached has to say what it really covers or the next draw would
    // take the missing tail for an empty stretch of file.
    const last = cells[cells.length - 1];
    const reached = cells.length < limit || last === undefined ? to : last.offset_bits + last.size_bits;
    // One file can hold many runs, and every one scrolled past would otherwise
    // be kept for the life of the view.
    if (this.cellCache.size > 16) this.cellCache.clear();
    const path = this.listOf(s, cells[0]);
    const kept = { from, to: reached, cells, path: path ?? s.path };
    if (path !== null) this.cellCache.set(key, kept);
    return kept;
  }

  /**
   * The path of the list the cells of a run are elements of, so that a cell is
   * the field at that path and its index.
   *
   * Nearly always the run's own. A compressed block is one entry in the chip
   * column under the block's path, and its codes are the elements of a list
   * inside it, after the fields of its header: the same index under the block
   * is a field of the header, or nothing. The first code is looked up by its
   * place in the file and the others are beside it. Null when that is not
   * known yet.
   */
  private listOf(s: Span, first: Cell | undefined): readonly number[] | null {
    if (first === undefined || s.unit !== "code") return s.path;
    const at = this.doc.locate(fieldStart(first.offset_bits, s.lsb_first));
    if (at.status === "pending" || at.status === "working") return null;
    if (at.status !== "ok" || at.node.at(-1) !== first.index || !s.path.every((step, i) => at.node[i] === step)) return s.path;
    return at.node.slice(0, -1);
  }

  /**
   * The runs whose values are drawn on this screenful: the ones the core
   * folded, `body 72,000 values`, read through `runCells`.
   *
   * Not the runs the view folds, where a handful of a list's elements sit
   * together on a row and become one chip. Those are already on screen as
   * spans and would cost nothing to draw — but whether they fold at all
   * depends on what the top row carries in from above, so the same row would
   * be one height at the top of the screen and another below it, which is the
   * one thing a row's height may never depend on.
   */
  runsForView(spans: readonly Span[], start: number, windowBytes: number): RunCells[] {
    const fromBit = start * 8;
    const toBit = (start + windowBytes) * 8;
    const out: RunCells[] = [];
    const limit = valueLimit(windowBytes);
    for (const s of spans) {
      if (s.count <= 0 || s.gap) continue;
      const end = s.offset_bits + s.size_bits;
      if (end <= fromBit || s.offset_bits >= toBit) continue;
      const read = this.runCells(s, Math.max(fromBit, s.offset_bits), Math.min(toBit, end), limit);
      if (read === null || read.cells.length === 0) continue;
      const { cells, path } = read;
      // `unit` is the format's own word for what a run holds: a deflate block
      // holds codes, and a code's cell reads as one. The type a cell says is
      // the element's, not the run's: a cell of `body` holds an `i16 le`, and
      // the run is the `i16 le[]`.
      out.push({
        path,
        name: s.name,
        type: elementType(s.type),
        symbol: s.unit === "code",
        unit: s.unit,
        widest: this.widestOf(s.path.join(","), cells),
        pieced: this.piecedOf(s.path.join(","), cells),
        cells,
      });
    }
    return out;
  }

  /** The widest text a run has shown, this screenful's cells included.
   *
   *  Scales do not count. A block's `0.004108` is the widest thing in a
   *  quantised tensor by a factor of four, and letting it set the floor would
   *  give every one of the thirty-two nibbles beside it that much room. The
   *  scale takes its own width in the table instead. */
  private widestOf(key: string, cells: readonly Cell[]): string {
    let widest = this.runWidest.get(key) ?? "";
    for (const c of cells) {
      const label = cellLabel(c);
      if (c.kind !== "scale" && label.length > widest.length) widest = label;
    }
    this.runWidest.set(key, widest);
    return widest;
  }

  /** Whether any cell of this run has been drawn as segments. */
  private piecedOf(key: string, cells: readonly Cell[]): boolean {
    if (!this.runPieced.has(key) && cells.some((c) => drawnPieces(c).length > 0)) this.runPieced.add(key);
    return this.runPieced.has(key);
  }
}
