// How tall each row of a virtualised view is, so the view can be scrolled by
// pixels rather than by whole rows.
//
// Rows are mostly one height, and the exceptions come from two directions:
//
//  - Structural extras are known before anything is drawn. In the hex view a
//    section heading above a row, and the extra line of cells a row is cut
//    into so a heading can sit between its bytes, are both worked out from the
//    parts of the file. A file can have a hundred thousand of them, so they
//    are held as a sorted array with prefix sums built in one pass and queried
//    by bisection. The heights themselves come from the view, which reads them
//    off the stylesheet: every heading carries the space above it inside its
//    own height, except the one for the part that starts at offset 0, which is
//    the smaller height it always was. So this ledger is told a different
//    number for that row, rather than knowing anything about headings.
//  - Measured extras are only known once the browser has laid a row out: how
//    many lines a row's chips wrapped to. Only rows that have been on screen
//    have one, so they are a sparse map, capped, and their prefix sums are
//    rebuilt lazily when something has changed them.
//
// A third thing takes height away. The hex view can show a structure as its
// heading line alone, and the rows its bytes were on then have no height. They
// are held as runs of rows, since one structure can be a hundred million of
// them. A row that keeps a heading but no bytes is not in a run: it has a
// negative structural extra, down to minus the base height.
//
// So heights never fall as the row number rises, and `rowAtY` never answers
// with a row of no height.
//
// Nothing here touches the DOM. The hex view uses this for annotations and
// the text view for wrapped lines. Row addresses use doubles because a large
// text file can exceed the signed 32-bit line-number range.

/** What a row has over the base height, known before it is drawn. Negative for
 *  a row that is only headings, when they are shorter than a line of bytes. */
export type StructuralExtra = { readonly row: number; readonly extra: number };

/** A run of rows, `[from, to)`. */
export type RowRun = { readonly from: number; readonly to: number };

/** How many measured rows are kept. Past this the ones furthest from where the
 *  reader is looking are dropped: they are an improvement on the estimate, not
 *  a fact the view needs, and a map that grew with every row ever scrolled
 *  past would grow without end. */
const MEASURED_CAP = 4000;

export class RowHeights {
  private base = 20;
  private rows = 0;
  /** Rows with a structural extra, ascending. */
  private structRows: Float64Array = new Float64Array(0);
  private structExtra: Float64Array = new Float64Array(0);
  /** `structSum[i]` is the total structural extra of `structRows[0..i)`. */
  private structSum: Float64Array = new Float64Array(1);
  /** The runs of rows with no height, ascending and apart from each other. */
  private hidFrom: Float64Array = new Float64Array(0);
  private hidTo: Float64Array = new Float64Array(0);
  /** `hidSum[i]` is how many rows runs `[0, i)` hide between them. */
  private hidSum: Float64Array = new Float64Array(1);
  /** Row -> measured extra, over and above base plus structural. Never
   *  negative: a measurement that took a row below the height it was reckoned
   *  at could make `heightBefore` fall, and the bisection in `rowAtY` depends
   *  on it never falling. */
  private measured = new Map<number, number>();
  /** The measured rows in ascending order with their prefix sums, rebuilt when
   *  `measuredDirty`. */
  private mRows: Float64Array = new Float64Array(0);
  private mSum: Float64Array = new Float64Array(1);
  private measuredDirty = false;

  /** The height every row has before any extra. */
  setBase(px: number): void {
    if (px > 0 && px !== this.base) this.base = px;
  }

  get baseHeight(): number {
    return this.base;
  }

  /** How many rows there are. */
  setRows(n: number): void {
    this.rows = Math.max(0, Math.floor(n));
  }

  get rowCount(): number {
    return this.rows;
  }

  /** Replace the runs of rows that have no height. They need not be sorted, and
   *  runs that touch or overlap become one. What was measured on a hidden row
   *  is kept, and counts again when the row is shown. */
  setHidden(runs: readonly RowRun[]): void {
    const kept = runs.filter((r) => r.to > r.from).sort((a, b) => a.from - b.from);
    const from: number[] = [];
    const to: number[] = [];
    for (const r of kept) {
      const n = to.length;
      if (n > 0 && r.from <= (to[n - 1] as number)) to[n - 1] = Math.max(to[n - 1] as number, r.to);
      else {
        from.push(Math.max(0, r.from));
        to.push(r.to);
      }
    }
    this.hidFrom = Float64Array.from(from);
    this.hidTo = Float64Array.from(to);
    const sum = new Float64Array(from.length + 1);
    for (let i = 0; i < from.length; i++) sum[i + 1] = (sum[i] as number) + (to[i] as number) - (from[i] as number);
    this.hidSum = sum;
    if (this.measured.size > 0) this.measuredDirty = true;
  }

  /** Whether any row has no height. */
  get hidesRows(): boolean {
    return this.hidFrom.length > 0;
  }

  /** The run a row is in, or -1. */
  private hiddenRun(row: number): number {
    const i = lowerBound(this.hidFrom, row + 1) - 1;
    return i >= 0 && row < (this.hidTo[i] as number) ? i : -1;
  }

  /** Whether a row has no height. */
  isHidden(row: number): boolean {
    return this.hiddenRun(row) >= 0;
  }

  /** How many rows before this one have a height: the row's place in a count
   *  of the rows that can be drawn. */
  shownBefore(row: number): number {
    const i = lowerBound(this.hidFrom, row);
    if (i === 0) return row;
    // Every run before `i` starts above the row; only the last can reach it.
    return row - (this.hidSum[i] as number) + Math.max(0, (this.hidTo[i - 1] as number) - row);
  }

  /** The row at a place in that count: `shownBefore` the other way round. */
  rowAtShown(n: number): number {
    let lo = 0;
    let hi = this.hidFrom.length;
    while (lo < hi) {
      const mid = Math.floor((lo + hi) / 2);
      if ((this.hidFrom[mid] as number) - (this.hidSum[mid] as number) <= n) lo = mid + 1;
      else hi = mid;
    }
    return n + (this.hidSum[lo] as number);
  }

  /** The first row with a height at or after this one. Can be past the end. */
  nextShown(row: number): number {
    const i = this.hiddenRun(row);
    return i < 0 ? row : (this.hidTo[i] as number);
  }

  /** The last row with a height, or 0 when there is none. */
  lastShown(): number {
    const i = this.hiddenRun(this.rows - 1);
    return Math.max(0, i < 0 ? this.rows - 1 : (this.hidFrom[i] as number) - 1);
  }

  /** Replace the structural extras. `entries` need not be sorted and entries
   *  for the same row add up. */
  setStructural(entries: readonly StructuralExtra[]): void {
    const kept = entries.filter((e) => e.extra !== 0 && e.row >= 0).map((e) => ({ row: e.row, extra: Math.max(-this.base, e.extra) }));
    kept.sort((a, b) => a.row - b.row);
    const rows = new Float64Array(kept.length);
    const extra = new Float64Array(kept.length);
    let n = 0;
    for (const e of kept) {
      if (n > 0 && rows[n - 1] === e.row) {
        extra[n - 1] = (extra[n - 1] as number) + e.extra;
        continue;
      }
      rows[n] = e.row;
      extra[n] = e.extra;
      n++;
    }
    this.structRows = rows.subarray(0, n);
    this.structExtra = extra.subarray(0, n);
    const sum = new Float64Array(n + 1);
    for (let i = 0; i < n; i++) sum[i + 1] = (sum[i] as number) + (extra[i] as number);
    this.structSum = sum;
  }

  /** Forget every structural extra. */
  clearStructural(): void {
    this.setStructural([]);
  }

  /** Forget every measured extra: the rows will be measured again as they are
   *  drawn. */
  clearMeasured(): void {
    if (this.measured.size === 0) return;
    this.measured.clear();
    this.measuredDirty = true;
  }

  /** Forget one row's measured extra, for a row that is now drawn in different
   *  pieces than when it was measured. */
  unmeasure(row: number): void {
    if (this.measured.delete(row)) this.measuredDirty = true;
  }

  /** Forget everything but the base height and the row count. */
  clearAll(): void {
    this.setHidden([]);
    this.clearStructural();
    this.clearMeasured();
  }

  /** Record how tall a row actually came out. The base and its structural
   *  extra are taken off here, so the caller passes the height it measured. */
  measure(row: number, realPx: number): void {
    if (row < 0 || !Number.isFinite(realPx) || this.isHidden(row)) return;
    const extra = Math.max(0, realPx - this.base - this.structuralOf(row));
    const had = this.measured.get(row);
    if (had === extra) return;
    if (extra === 0 && had === undefined) return;
    this.measured.set(row, extra);
    this.measuredDirty = true;
  }

  /** Whether a row has been measured. */
  hasMeasured(row: number): boolean {
    return this.measured.has(row);
  }

  /**
   * Drop measured rows down to the cap, keeping the ones nearest `focus`.
   * Called by the view once a draw is over, since dropping them mid-draw would
   * move the ground under the row being drawn.
   *
   * The first and last rows are never dropped. The last one is what says how
   * far down the file goes, so forgetting it would let the end of the scrollbar
   * drift once the reader had been away from it; the first is what a jump back
   * to the top of the file lands on.
   */
  trim(focus: number): void {
    if (this.measured.size <= MEASURED_CAP) return;
    const last = this.rows - 1;
    const rows = [...this.measured.keys()].filter((r) => r !== 0 && r !== last);
    rows.sort((a, b) => Math.abs(a - focus) - Math.abs(b - focus));
    const keep = Math.max(0, MEASURED_CAP - (this.measured.size - rows.length));
    for (let i = keep; i < rows.length; i++) this.measured.delete(rows[i] as number);
    this.measuredDirty = true;
  }

  /** The structural extra of one row. */
  structuralOf(row: number): number {
    const i = lowerBound(this.structRows, row);
    return this.structRows[i] === row ? (this.structExtra[i] as number) : 0;
  }

  /** How tall a row is, as well as the ledger knows. */
  heightOf(row: number): number {
    if (row < 0 || row >= this.rows) return this.base;
    if (this.isHidden(row)) return 0;
    return this.base + this.structuralOf(row) + (this.measured.get(row) ?? 0);
  }

  /** Where a row's top edge sits, in pixels from the top of the file. Rows past
   *  the end are counted at the base height, so the answer keeps rising. */
  heightBefore(row: number): number {
    const r = Math.max(0, Math.floor(row));
    const capped = Math.min(r, this.rows);
    let y = (r - capped + this.shownBefore(capped)) * this.base;
    y += this.structSum[lowerBound(this.structRows, capped)] as number;
    this.rebuild();
    y += this.mSum[lowerBound(this.mRows, capped)] as number;
    return y;
  }

  /** How tall every row together is. */
  totalHeight(): number {
    return this.heightBefore(this.rows);
  }

  /**
   * The row at a pixel, and how far into it the pixel falls. Clamped to the
   * file: a negative `y` is the top of the first row, and a `y` past the end is
   * the top of the last one. Rows of no height are never the answer.
   */
  rowAtY(y: number): { row: number; offsetPx: number } {
    if (this.rows === 0) return { row: 0, offsetPx: 0 };
    const total = this.totalHeight();
    if (y <= 0) return { row: total === 0 ? 0 : this.nextShown(0), offsetPx: 0 };
    if (y >= total) {
      const last = this.lastShown();
      return { row: last, offsetPx: Math.max(0, Math.min(this.heightOf(last), y - this.heightBefore(last))) };
    }
    // `heightBefore` never falls, so the first row whose top is past `y` is
    // found by bisection and the row wanted is the one before it.
    let lo = 0;
    let hi = this.rows;
    while (lo < hi) {
      const mid = Math.floor((lo + hi) / 2);
      if (this.heightBefore(mid + 1) <= y) lo = mid + 1;
      else hi = mid;
    }
    const row = Math.min(lo, this.rows - 1);
    return { row, offsetPx: y - this.heightBefore(row) };
  }

  private rebuild(): void {
    if (!this.measuredDirty) return;
    this.measuredDirty = false;
    const rows = Float64Array.from(this.measured.keys()).filter((r) => !this.isHidden(r)).sort();
    const sum = new Float64Array(rows.length + 1);
    for (let i = 0; i < rows.length; i++) {
      sum[i + 1] = (sum[i] as number) + (this.measured.get(rows[i] as number) as number);
    }
    this.mRows = rows;
    this.mSum = sum;
  }
}

/** The first index of `arr` whose value is at least `v`. */
function lowerBound(arr: Float64Array, v: number): number {
  let lo = 0;
  let hi = arr.length;
  while (lo < hi) {
    const mid = Math.floor((lo + hi) / 2);
    if ((arr[mid] as number) < v) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}
