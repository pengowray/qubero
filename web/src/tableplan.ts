// Whether a list reads as a table, and what its rows and columns are.
//
// Three answers, tried in that order, because they know different amounts:
//
//   1. The template said so. A `TableShape` on the field says how many
//      elements make a row, what the columns are called, what one row is and
//      how fast the rows come. Nothing here has to recognise a format.
//   2. `records.ts` said so. SQLite and GGUF keep their columns somewhere no
//      declaration could point at, and those readers already find them; a plan
//      of theirs is wrapped as rows here rather than built again.
//   3. The elements look like one. A list whose first few elements are records
//      with the same field names in the same order is a table whether or not
//      anybody wrote that down, which is what gets dBase and every other
//      record file a table without a shape.
//
// The plan is lazy on purpose: a ten-minute stereo WAV is twenty-six million
// rows, and the count, the columns and the facts are all answerable without
// reading one of them. Rows arrive a window at a time, and a row whose bytes
// are still coming answers null rather than a guess.
//
// No DOM here, so the naming, the grouping arithmetic and the heuristic can be
// run under `node --test`. `tableview.ts` is the half that draws.

import type { Doc, FrameCell, TableFact, TableShape, TemplateNode } from "./doc.ts";
import { isRecordList, recordTable, type CellPlace, type RecordCell, type RecordTable } from "./records.ts";
import { childWord, countText, TABLE } from "./strings.ts";
import { columnTimeText, timeColumn } from "./timetext.ts";
import { unreadTitle } from "./unreadable.ts";

/** One column of the table: what it is called, and what it is measured in.
 *  The unit is a UCUM code and is empty for a column that has none. */
export type TableColumn = {
  readonly name: string;
  readonly unit: string;
  /** What the name means, for its hover, where the name is shorthand:
   *  `pol 0 real` is "Polarisation [0] (of 2), real part". */
  readonly title?: string;
};

/** One row, and where its bytes are so the reader can go to them. The cells
 *  are `records.ts`'s, so a table drawn here and a record table drawn in the
 *  listing colour their values the same way. */
export type TableRow = {
  readonly cells: readonly RecordCell[];
  readonly offsetBits: number;
  readonly sizeBits: number;
  /** The field the row was read from, which is what picking it goes to. */
  readonly path: readonly number[];
  /** Which address space the row's offset counts in. 0, and left out, for the
   *  tab's own bytes. */
  readonly space?: number;
  /** True when the row's cells are in several places rather than one run, so
   *  the offset above is the first cell's and not the whole row's. A frame's
   *  row is one value out of each of several blocks. */
  readonly apart?: boolean;
  /** What the format calls this row, where it calls it anything: a TDMS
   *  channel's path, which is the only thing telling one run of numbers from
   *  the next. Only on the rows of a plan whose `rowNames` is true. */
  readonly name?: string;
  /** The colour the row's element says it is, where the template calls it
   *  one: a palette entry, a pixel. The cells are its samples; this is what
   *  they come to, drawn beside the row's number. */
  readonly colour?: string;
  /** Where each cell is stored, cell for cell. A table drawn turned has a
   *  record down each column, so a row of it is one field out of every record
   *  and is stored in as many places as there are records; the cell the reader
   *  clicked is the only part of it with an address. Absent where the plan
   *  cannot say, which is every table a format reader builds.
   *
   *  A row read from the elements of a list says where its cells are here, in
   *  the tab's own space, since that is where a field it read from lives. A
   *  computed table's cells carry their own `at` instead (see `RecordCell`),
   *  which can be in an unpacked stream and can be missing altogether. */
  readonly spans?: readonly CellSpan[];
};

/** Where one cell of a row is stored, and the field it was read from. */
export type CellSpan = {
  readonly offsetBits: number;
  readonly sizeBits: number;
  readonly path: readonly number[];
};

export type TablePlan = {
  readonly path: readonly number[];
  /** How many rows there are. */
  readonly count: number;
  /** What one row is: a sample, a record, a value. */
  readonly rowWord: string;
  readonly columns: readonly TableColumn[];
  /** Whether the columns are places in a list and nothing more, which is when
   *  they are called `0`, `1`, `2`. Set by `plainIndexes`. */
  readonly indexColumns: boolean;
  /** Whether the rows have names of their own, which get a column. */
  readonly rowNames: boolean;
  /** What the shape calls one column, for the sentence saying what a row is.
   *  Null for a table whose columns are named individually or not at all. */
  readonly columnWord: string | null;
  /** The fields that describe the table, shown above it. Empty for a table
   *  nothing describes, which is every table without a shape. */
  readonly facts: readonly TableFact[];
  /** Rows a second, when the rows are spaced in time. */
  readonly rate: number | null;
  /** Row `i`, or null while its bytes are still being read. */
  row: (i: number) => TableRow | null;
  /** Which row a bit of the file falls in, or null for a bit outside the
   *  table. The cursor moving is the one question the view cannot answer for
   *  itself: how a row is put together out of elements is the plan's business,
   *  and a table of a format reader's rows is not made of elements at all. */
  rowFor: (bit: number) => number | null;
  /** Throw away what has been read. The plan has no listener of its own: what
   *  a row said may have been read from bytes that have since arrived or been
   *  edited, and the view holding the plan is the one that hears about it. */
  forget: () => void;
};

/** How many elements are read in one go. One call covers a screenful several
 *  times over, which is what keeps a scroll from being one wait per row. */
const WINDOW = 256;

/** How many elements the heuristic looks at before deciding. Enough that a
 *  list whose first element is unlike the rest is caught, few enough that
 *  asking costs one read. */
const SAMPLED = 4;

/** The most fields one row of a guessed table is read as. */
const ROW_FIELDS_MAX = 4096;

// ----- the pure half: naming, arithmetic, and the shape of a record -----

/** Which elements make row `i` when `columns` of them do. Half-open, and
 *  clamped to the end: the last row of a list that does not divide evenly is
 *  short rather than reaching past the list. */
export function rowRange(i: number, columns: number, count: number): { readonly from: number; readonly to: number } {
  const from = i * columns;
  return { from, to: Math.min(count, from + columns) };
}

/** How many rows `count` elements make, at `columns` elements each. */
export function rowCount(count: number, columns: number): number {
  return columns <= 1 ? count : Math.ceil(count / columns);
}

/**
 * What the columns of a shaped table are called.
 *
 * The names are used only when there are exactly as many of them as a row has
 * columns. A file whose channel count disagrees with the names the template
 * wrote is a file where one name would sit over another column's data, and a
 * wrong name is worse than a number: `channel 0` says nothing untrue.
 *
 * Columns are numbered from 0, as the inspector numbers a list's elements and
 * as the table's title numbers the lists it sits in.
 */
export function shapeColumns(shape: TableShape, columns: number): TableColumn[] {
  const named = shape.names.length === columns;
  const unit = (i: number): string => (shape.units.length === columns ? (shape.units[i] ?? "") : "");
  const word = shape.column_word ?? TABLE.columnFallback;
  if (named) {
    const titled = shape.titles.length === columns;
    return Array.from({ length: columns }, (_, i) => ({
      name: shape.names[i] ?? TABLE.column(word, i),
      unit: unit(i),
      ...(titled ? { title: shape.titles[i] ?? "" } : {}),
    }));
  }
  // Columns in groups are named by their group as well, `IF 1 channel 4`,
  // when there is more than one group and the groups divide the row evenly.
  // Otherwise a column named by its group would be wrong somewhere. Where the
  // file names the groups, a column is `CR channel 4` instead of `pol 2
  // channel 4`, and the hover keeps the number.
  const g = shape.groups;
  if (g !== null && g.count > 1 && columns % g.count === 0) {
    const per = columns / g.count;
    const named = g.names.length === g.count;
    return Array.from({ length: columns }, (_, i) => {
      const group = Math.floor(i / per);
      const n = i % per;
      const name = named ? (g.names[group] ?? "") : "";
      return {
        name: named ? TABLE.namedGroupColumn(name, word, n) : TABLE.groupColumn(g.word, group, word, n),
        unit: unit(i),
        title: named
          ? TABLE.namedGroupColumnTitle(g.spelled, name, group, g.count, word, n, per)
          : TABLE.groupColumnTitle(g.spelled, group, g.count, word, n, per),
      };
    });
  }
  return Array.from({ length: columns }, (_, i) => ({ name: TABLE.column(word, i), unit: unit(i) }));
}

/**
 * The name of one element of a list, as a column heading.
 *
 * A list's elements arrive named by their place in it, and where the format
 * named them as well the name follows the index: `[0] NAME` is the dBase field
 * called NAME. The index is what the row already is, so only the name is kept.
 * An element with nothing but an index keeps it, since a column has to be
 * called something.
 */
export function columnNameOf(name: string): string {
  const named = /^\[\d+\]\s+(.+)$/.exec(name);
  return named?.[1] ?? name;
}

/** What the format named an element of a list, or undefined for an element
 *  that has only its place. The other half of `columnNameOf`: there the name
 *  heads a column, here it names a row. */
export function rowNameOf(name: string): string | undefined {
  return /^\[\d+\]\s+(.+)$/.exec(name)?.[1];
}

/** Where a field is stored, as the span of the cell made from it. */
export function spanOf(n: TemplateNode): CellSpan {
  return { offsetBits: n.offset_bits, sizeBits: n.size_bits, path: n.path };
}

/** What one cell of a row says: a value, or the count of what is under a field
 *  holding more fields. A wrong value is carried through so the table can mark
 *  it, which for a run of samples is the only view that ever shows it. */
export function cellOf(n: TemplateNode): RecordCell {
  if (n.unread !== undefined && n.value === "" && !n.composite) return { text: "??", kind: "note", unread: unreadTitle(n) ?? "" };
  const text = n.composite ? countText(n.child_count, childWord(n)) : n.value;
  return n.problem === undefined ? { text, kind: n.kind } : { text, kind: n.kind, problem: n.problem };
}

/**
 * The columns one element of a list flattens to, in order.
 *
 * One level of nesting is expanded, and one only: dBase keeps a record as
 * `{deleted, values[]}`, and the columns a reader wants are `deleted` and the
 * named values inside it, not a cell reading `12 values`. Expanding further
 * would run a whole tree into one row.
 *
 * `elements` is asked for the elements of a nested list, and answers null
 * while they are still being read, which makes the whole answer null: a row
 * half flattened would have its cells under the wrong headings.
 */
export function flatFields(
  children: readonly TemplateNode[],
  elements: (child: TemplateNode) => readonly TemplateNode[] | null,
): TemplateNode[] | null {
  const out: TemplateNode[] = [];
  for (const child of children) {
    if (!child.list || child.child_count === 0) {
      out.push(child);
      continue;
    }
    const inner = elements(child);
    if (inner === null) return null;
    out.push(...inner);
  }
  return out;
}

/** The headings those fields make. */
export function flatNames(fields: readonly TemplateNode[]): string[] {
  return fields.map((f) => columnNameOf(f.name));
}

/**
 * Whether a run of elements is uniform enough to be rows of one table.
 *
 * The same names in the same order, at least twice, with at least two columns
 * to put under them. Two is the floor because one column of values is a list,
 * and the pane already shows a list better than a table of one column would.
 */
export function uniformColumns(rows: readonly (readonly string[])[]): string[] | null {
  const first = rows[0];
  if (first === undefined || first.length < 2 || rows.length < 2) return null;
  for (const row of rows.slice(1)) {
    if (row.length !== first.length || !row.every((name, i) => name === first[i])) return null;
  }
  return [...first];
}

/**
 * How wide a column is drawn, in characters, and which way its values sit.
 *
 * A track list has to be one list shared by the header and every row, so the
 * widths cannot be measured row by row the way a real table's are. They are
 * worked out from the rows that have been read instead: the heading to start
 * with, widened by the longest value seen and never narrowed, so a table that
 * has settled does not shift under a scroll. The cap keeps one long string
 * from making a column a screen wide; the rest is on hover.
 *
 * `numeric` is decided by the first value seen and then kept, since a column
 * that changed sides as the rows came in would be worse than one that sits
 * on the wrong side. Null until a value has been seen.
 */
export type ColumnFit = {
  readonly width: number;
  readonly numeric: boolean | null;
};

/** Narrower than this and a heading has nowhere to go. */
export const FIT_MIN = 6;
/** Wider than this and one column is most of the tab. */
export const FIT_MAX = 40;

/** A column's fit before any row has been read: its heading's width. */
export function fitOf(header: string): ColumnFit {
  return { width: Math.min(FIT_MAX, Math.max(FIT_MIN, header.length)), numeric: null };
}

/** The same fit after one more cell of the column has been seen. Returns the
 *  fit it was given when nothing changed, so a caller can tell by identity. */
export function fitCell(fit: ColumnFit, cell: RecordCell | undefined): ColumnFit {
  if (cell === undefined) return fit;
  const width = Math.min(FIT_MAX, Math.max(fit.width, cell.text.length));
  const numeric = fit.numeric ?? isNumberKind(cell.kind);
  return width === fit.width && numeric === fit.numeric ? fit : { width, numeric };
}

/** Whether a value of this kind reads as a number, which is what decides the
 *  side of the column it sits against: digits line up on the right. The same
 *  kinds `fieldstyle.ts` colours as numbers. */
export function isNumberKind(kind: string): boolean {
  return kind === "uint" || kind === "int" || kind === "float" || kind === "unset";
}

/** How wide the row-number column is, for the last row's number: a table of
 *  twenty-six million rows needs room for the separators too. */
export function indexWidth(count: number): number {
  return Math.max(3, Math.max(0, count - 1).toLocaleString().length);
}

/** How wide the time column is, for its heading and the last row's time. */
export function timeWidth(count: number, rate: number): number {
  const column = timeColumn(count, rate);
  return Math.max(TABLE.time(column.unit.symbol).length, columnTimeText(Math.max(0, count - 1), column).length);
}

// ----- which way round the table is drawn -----
//
// A table means one thing: a row is a record, a column is a field, and that is
// what a copy of it, an export of it and anything else built on it can rely
// on. Which way round it is DRAWN is a separate question with a different
// answer for different tables. Two channels of five hundred values each, kept
// channel after channel, are two records of five hundred fields; drawn that
// way they are a strip five hundred columns wide and two rows tall, and
// nobody reads numbers along a strip. Turned, they are two columns to read
// down, which is how every other table of samples looks.

/** The most records a table can have and still be drawn turned. A turned
 *  table has a column for every record, and drawing any row of it means
 *  having read all of them; a run of twenty-six million samples is never going
 *  to be twenty-six million columns. */
export const TURN_MAX = 1000;

/** Whether a table of this many records can be drawn turned at all. */
export function canTurn(count: number): boolean {
  return count > 0 && count <= TURN_MAX;
}

/** The most columns a table is drawn with the right way up. Every drawn row
 *  holds a cell for each, and a filterbank of 45,056 channels and 4 IFs has
 *  180,224 of them, which no row can be built with. */
export const ACROSS_MAX = 4096;

/** Whether a table of this many columns can be drawn the right way up. */
export function canDrawAcross(columns: number): boolean {
  return columns <= ACROSS_MAX;
}

/** Whether every column is called by its place and nothing else: `[0]`,
 *  `[1]`, and so on. Those are the columns of a list of lists, where what runs
 *  across is more of the same thing rather than different facts about one
 *  thing. */
export function indexOnly(columns: readonly TableColumn[]): boolean {
  return columns.length > 0 && columns.every((c) => /^\[\d+\]$/.test(c.name) && c.unit === "");
}

/**
 * Columns that are only places, called by the number alone.
 *
 * A list's elements are named `[0]`, `[1]`, `[2]` in the tree, where the
 * brackets tell a place from a name among the fields around it. Over a table
 * every heading has them or none does, so they tell nothing apart: five
 * hundred headings each spend two of their characters saying what the other
 * four hundred and ninety-nine also say. Where even one column has a name the
 * brackets are back to doing their job, and stay.
 *
 * This is the rule rather than a setting. There is nothing the brackets say
 * that a reader could want back, and a setting nobody has a reason to change
 * is one more thing in the bar.
 */
export function plainIndexes(columns: readonly TableColumn[]): { readonly columns: readonly TableColumn[]; readonly indexColumns: boolean } {
  if (!indexOnly(columns)) return { columns, indexColumns: false };
  return { columns: columns.map((c) => ({ name: c.name.slice(1, -1), unit: c.unit })), indexColumns: true };
}

/** What `turnsByDefault` needs to know of a plan. */
export type TurnFacts = {
  readonly count: number;
  readonly columns: { readonly length: number };
  readonly indexColumns: boolean;
};

/** Wider than this many columns and a table no longer fits across a tab. */
const WIDE = 20;

/**
 * Whether a table is better drawn turned before the reader has said anything.
 *
 * All three of: it can be; its columns are places rather than names, so
 * nothing is lost by reading them down instead of across; and there are far
 * more of them than there are rows, more than fit on a screen and at least
 * four to every row. A square of numbers stays as the file has it, since a
 * matrix has no better way up.
 */
export function turnsByDefault(plan: TurnFacts): boolean {
  const columns = plan.columns.length;
  if (!canDrawAcross(columns)) return canTurn(plan.count);
  return canTurn(plan.count) && plan.indexColumns && columns > WIDE && columns >= 4 * plan.count;
}

/**
 * Which way round a table starts, given what the reader chose last time.
 *
 * The choice that is kept is about the tables `turnsByDefault` picks out and
 * no others. A reader who turns one table of records to read a single record
 * down the page has not asked for every table of records to arrive sideways
 * from then on; a reader who turns a strip of samples back has said how they
 * want strips of samples.
 */
export function startsTurned(plan: TurnFacts, kept: string | null): boolean {
  if (!canDrawAcross(plan.columns.length)) return canTurn(plan.count);
  return turnsByDefault(plan) && kept !== "0";
}

// ----- asking the file -----

/** The elements of a list, read a window at a time and kept until the file
 *  changes. Every plan holds one; a window is one call for a screenful rather
 *  than one wait per row. */
class Elements {
  private readonly have = new Map<number, TemplateNode>();
  private readonly doc: Doc;
  private readonly path: readonly number[];
  private readonly count: number;

  constructor(doc: Doc, path: readonly number[], count: number) {
    this.doc = doc;
    this.path = path;
    this.count = count;
  }

  clear(): void {
    this.have.clear();
  }

  /** Element `i`, or null while it is being read. */
  at(i: number): TemplateNode | null {
    const known = this.have.get(i);
    if (known !== undefined) return known;
    if (i < 0 || i >= this.count) return null;
    const from = Math.floor(i / WINDOW) * WINDOW;
    const to = Math.min(this.count, from + WINDOW);
    const reply = this.doc.templateChildren(this.path, from, to);
    // Not an answer, so nothing is kept: the draw after the bytes land asks
    // again, and `Doc` has already gone for them.
    if (reply.status !== "ok") return null;
    reply.node.forEach((node, at) => this.have.set(from + at, node));
    return this.have.get(i) ?? null;
  }
}

/** The children of one node, all of them, or null while they are being read. */
function childrenOf(doc: Doc, node: TemplateNode): readonly TemplateNode[] | null {
  if (node.child_count === 0) return [];
  // A node with more children than a row has cells is not a record: a GGUF
  // file's `data` holds tensors of eight million weights each, and asking the
  // core for all of one's children at once ran it out of memory, which took
  // the whole document down with it.
  if (node.child_count > ROW_FIELDS_MAX) return null;
  const reply = doc.templateChildren(node.path, 0, node.child_count);
  return reply.status === "ok" ? reply.node : null;
}

/** Which element of a list a bit falls in, by walking the tree down to it.
 *  A list is its own index, so this is a step of the path rather than a
 *  search. Null for a bit that is not inside the list at all. */
function elementAt(doc: Doc, path: readonly number[], bit: number): number | null {
  const at = doc.locate(bit);
  if (at.status !== "ok" || at.node.length <= path.length) return null;
  if (!path.every((step, i) => at.node[i] === step)) return null;
  return at.node[path.length] ?? null;
}

/** One element of a list flattened into the fields a row is made of. */
function rowFields(doc: Doc, element: TemplateNode): TemplateNode[] | null {
  const kids = childrenOf(doc, element);
  if (kids === null) return null;
  return flatFields(kids, (child) => childrenOf(doc, child));
}

// ----- the three plans -----

/** A list the template gave a shape: the columns, the row word, the rate and
 *  the facts all come from it, and a row is however many elements it says. */
function shapedPlan(doc: Doc, node: TemplateNode, shape: TableShape): TablePlan | null {
  const columns = Math.max(1, shape.columns ?? 1);
  const elements = new Elements(doc, node.path, node.child_count);
  const headings = shapedColumns(doc, node, shape, columns, elements);
  if (headings === null) return null;
  return {
    path: node.path,
    forget: () => elements.clear(),
    rowFor: (bit) => {
      const at = elementAt(doc, node.path, bit);
      return at === null ? null : Math.floor(at / columns);
    },
    count: rowCount(node.child_count, columns),
    rowWord: shape.row_word ?? childWord(node),
    columns: headings,
    indexColumns: false,
    rowNames: false,
    columnWord: shape.column_word,
    facts: shape.facts,
    rate: shape.rate,
    row: (i) => {
      const { from, to } = rowRange(i, columns, node.child_count);
      const cells: RecordCell[] = [];
      const spans: CellSpan[] = [];
      let first: TemplateNode | null = null;
      let last: TemplateNode | null = null;
      for (let at = from; at < to; at++) {
        const element = elements.at(at);
        if (element === null) return null;
        // A composite element is a record of its own and flattens the way the
        // heuristic's rows do; a scalar one is a value and is one cell.
        if (element.composite) {
          const fields = rowFields(doc, element);
          if (fields === null) return null;
          cells.push(...fields.map(cellOf));
          spans.push(...fields.map(spanOf));
        } else {
          cells.push(cellOf(element));
          spans.push(spanOf(element));
        }
        first ??= element;
        last = element;
      }
      if (first === null || last === null) return null;
      return {
        cells,
        spans,
        offsetBits: first.offset_bits,
        sizeBits: last.offset_bits + last.size_bits - first.offset_bits,
        path: [...node.path, from],
      };
    },
  };
}

/**
 * The columns of a shaped table.
 *
 * A shape that groups elements into rows names the columns itself: `columns`
 * channels, called what `names` says. A shape that groups nothing is a claim
 * about a list of records, dBase's, and the columns are the record's fields,
 * read from the first element the way the heuristic reads them; the shape
 * still says what a row is called and what describes the table. The names in
 * the shape are used over those only when there are as many, which for a
 * format whose fields are named in the file there never are. Null while the
 * first element is being read.
 */
function shapedColumns(doc: Doc, node: TemplateNode, shape: TableShape, columns: number, elements: Elements): TableColumn[] | null {
  if (shape.columns !== null || node.child_count === 0) return shapeColumns(shape, columns);
  const first = elements.at(0);
  if (first === null) return null;
  if (!first.composite) return shapeColumns(shape, columns);
  const fields = rowFields(doc, first);
  if (fields === null) return null;
  const names = flatNames(fields);
  if (shape.names.length === names.length) return shapeColumns(shape, names.length);
  return names.map((name) => ({ name, unit: "" }));
}

/** A table one of the format readers already builds. It answers with every row
 *  at once, so the plan is a window onto what it made rather than a lazy read
 *  of its own. */
function recordsPlan(doc: Doc, node: TemplateNode): TablePlan | null {
  let built: RecordTable | null = recordTable(doc, node);
  if (built === null) return null;
  const table = (): RecordTable | null => (built ??= recordTable(doc, node));
  return {
    path: node.path,
    forget: () => {
      built = null;
    },
    // A format reader's rows are not elements of anything: a SQLite page's
    // cells are scattered through it and one row can even be a field of the
    // page header. So the row holding a bit is found by asking the rows where
    // they are, which is cheap because a page holds tens of them, not
    // millions.
    rowFor: (bit) => {
      const rows = table()?.rows ?? [];
      const at = rows.findIndex((r) => bit >= r.offsetBits && bit < r.offsetBits + r.sizeBits);
      return at < 0 ? null : at;
    },
    count: built.rows.length,
    rowWord: built.rowWord ?? childWord(node),
    columns: built.columns.map((name) => ({ name, unit: "" })),
    indexColumns: false,
    rowNames: false,
    columnWord: null,
    facts: [],
    rate: null,
    row: (i) => {
      const rows = table()?.rows;
      const row = rows?.[i];
      if (row === undefined) return null;
      return { cells: row.cells, offsetBits: row.offsetBits, sizeBits: row.sizeBits, path: row.path };
    },
  };
}

/** The names the first few elements of a list flatten to, for the heuristic
 *  and for the columns it settles on. Null while any of them is being read. */
function sampledNames(doc: Doc, node: TemplateNode, elements: Elements): string[][] | null {
  const looked = Math.min(SAMPLED, node.child_count);
  const rows: string[][] = [];
  for (let i = 0; i < looked; i++) {
    const element = elements.at(i);
    if (element === null || !element.composite) return null;
    const fields = rowFields(doc, element);
    if (fields === null) return null;
    rows.push(flatNames(fields));
  }
  return rows;
}

/** A list nobody declared, whose elements are records of the same shape. */
function guessedPlan(doc: Doc, node: TemplateNode): TablePlan | null {
  if (!node.list || node.child_count < 2) return null;
  const elements = new Elements(doc, node.path, node.child_count);
  const names = sampledNames(doc, node, elements);
  if (names === null) return null;
  const columns = uniformColumns(names);
  if (columns === null) return null;
  // Whether the rows are named is asked of the same few elements the columns
  // were: the name column has to be there before any row is drawn, and a list
  // names all of its elements or none of them.
  const named = rowNameOf(elements.at(0)?.name ?? "") !== undefined;
  return {
    path: node.path,
    forget: () => elements.clear(),
    rowFor: (bit) => elementAt(doc, node.path, bit),
    count: node.child_count,
    rowWord: childWord(node),
    columns: columns.map((name) => ({ name, unit: "" })),
    indexColumns: false,
    rowNames: named,
    columnWord: null,
    facts: [],
    rate: null,
    row: (i) => {
      const element = elements.at(i);
      if (element === null) return null;
      const fields = rowFields(doc, element);
      if (fields === null) return null;
      const name = named ? rowNameOf(element.name) : undefined;
      return {
        cells: fields.map(cellOf),
        spans: fields.map(spanOf),
        offsetBits: element.offset_bits,
        sizeBits: element.size_bits,
        path: [...node.path, i],
        ...(name === undefined ? {} : { name }),
        ...(element.colour === undefined ? {} : { colour: element.colour }),
      };
    },
  };
}

/** The shape the template put on this field, or null for the field it did
 *  not, for the file that cannot answer yet, and for a `src/pkg` built before
 *  the core could be asked. */
function shapeOf(doc: Doc, node: TemplateNode): TableShape | null {
  if (node.table !== true) return null;
  const reply = doc.tableShape(node.path);
  const shape = reply.status === "ok" ? reply.node : null;
  // A shape that says where its cells are is not a run of values, so it is not
  // laid out from a count: `computedPlan` below reads one, and one of the
  // readers in `records.ts` walks the other.
  return shape !== null && shape.cells !== null ? null : shape;
}

/** The same shape, for the two cases that are not laid out from a count. */
function cellShapeOf(doc: Doc, node: TemplateNode): TableShape | null {
  if (node.table !== true) return null;
  const reply = doc.tableShape(node.path);
  const shape = reply.status === "ok" ? reply.node : null;
  return shape !== null && shape.cells !== null ? shape : null;
}

/**
 * A table whose cells the core works out, which is a pandas frame.
 *
 * Lazy like the shaped plan and for the same reason: a frame is as long as it
 * is, and the columns, the count and the row word are all answerable without
 * reading a cell. A window of rows is read at a time and kept until the view
 * says to forget it.
 */
/** How many columns a computed table that named none has: whatever one row
 *  came back with, since the core works the cells out and the rows are all the
 *  same width. One column for a table with no rows to ask about. */
/** One cell of a computed table as the view draws it: the core's value, and
 *  either where its bytes are or why it has none. */
export function computedCell(cell: FrameCell): RecordCell {
  const masked = cell.masked ? { masked: true as const } : {};
  if (cell.at.kind === "bytes") {
    const at = { space: cell.at.space, offsetBits: cell.at.offset_bits, sizeBits: cell.at.size_bits };
    return { text: cell.text, kind: cell.kind, at, ...masked };
  }
  return { text: cell.text, kind: cell.kind, noBytes: cell.at.kind, ...masked };
}

/** Where a row of such a table is, from where its cells are.
 *
 * A row that is one run of one space is shown the way an ordinary table's row
 * is: its start and its length. A row whose cells are in several places, which
 * is every frame row and every transposed tensor row, shows the first cell's
 * address and says that the rest are elsewhere, since adding a length to it
 * would cover bytes the row does not hold. A row with no cell in any space has
 * no offset to show at all.
 */
export function rowRun(places: readonly (CellPlace | null)[]): { offsetBits: number; sizeBits: number; space: number; apart: boolean } {
  const held = places.filter((p): p is CellPlace => p !== null);
  const first = held[0];
  if (first === undefined) return { offsetBits: 0, sizeBits: 0, space: 0, apart: false };
  let next = first.offsetBits;
  for (const place of held) {
    if (place.space !== first.space || place.offsetBits !== next) {
      return { offsetBits: first.offsetBits, sizeBits: first.sizeBits, space: first.space, apart: true };
    }
    next = place.offsetBits + place.sizeBits;
  }
  return { offsetBits: first.offsetBits, sizeBits: next - first.offsetBits, space: first.space, apart: false };
}

/** The place a drawn cell carries, or null for one with no bytes. */
function cellPlace(cell: FrameCell): CellPlace | null {
  return cell.at.kind === "bytes" ? { space: cell.at.space, offsetBits: cell.at.offset_bits, sizeBits: cell.at.size_bits } : null;
}

function columnsOf(doc: Doc, node: TemplateNode, rows: number): number {
  if (rows === 0) return 1;
  const reply = doc.pickleCells(node.path, 0, 1);
  if (reply.status !== "ok") return 1;
  return Math.max(1, reply.node[0]?.length ?? 1);
}

function computedPlan(doc: Doc, node: TemplateNode, shape: TableShape, rows: number): TablePlan {
  let held: { from: number; cells: readonly (readonly FrameCell[])[] } | null = null;
  const read = (i: number): readonly FrameCell[] | null => {
    if (held === null || i < held.from || i >= held.from + held.cells.length) {
      const from = Math.floor(i / WINDOW) * WINDOW;
      const reply = doc.pickleCells(node.path, from, Math.min(from + WINDOW, rows));
      if (reply.status !== "ok") return null;
      held = { from, cells: reply.node };
    }
    return held.cells[i - held.from] ?? null;
  };
  return {
    path: node.path,
    count: rows,
    rowWord: shape.row_word ?? childWord(node),
    // A frame names its columns; an array's are places along an axis and it
    // names none, so those fall back the same way the ordinary table over a
    // run of numbers does rather than leaving the table with no columns.
    columns:
      shape.names.length > 0
        ? shape.names.map((name, i) => ({ name, unit: shape.units[i] ?? "" }))
        : shapeColumns(shape, columnsOf(doc, node, rows)),
    indexColumns: false,
    rowNames: false,
    columnWord: shape.column_word,
    facts: shape.facts,
    rate: shape.rate,
    row: (i) => {
      const cells = read(i);
      if (cells === null) return null;
      return { ...rowRun(cells.map(cellPlace)), cells: cells.map(computedCell), path: node.path };
    },
    // A frame's rows are not a run of bytes: one row is one value out of each
    // of several blocks, scattered through the file. So a bit of the file is
    // in no row rather than in the wrong one.
    rowFor: () => null,
    forget: () => {
      held = null;
    },
  };
}

/**
 * Whether this node is worth offering a table of. Asked of the field at the
 * cursor and of every ancestor above it, so it stops at the first answer and
 * never builds the rows.
 */
export function isTable(doc: Doc, node: TemplateNode): boolean {
  if (shapeOf(doc, node) !== null) return true;
  if (cellShapeOf(doc, node) !== null) return true;
  if (isRecordList(doc, node)) return true;
  return guessedPlan(doc, node) !== null;
}

/** How this node reads as a table, or null when it does not read as one. */
export function tablePlan(doc: Doc, node: TemplateNode): TablePlan | null {
  const plan = planOf(doc, node);
  return plan === null ? null : { ...plan, ...plainIndexes(plan.columns) };
}

function planOf(doc: Doc, node: TemplateNode): TablePlan | null {
  const shape = shapeOf(doc, node);
  if (shape !== null) return shapedPlan(doc, node, shape);
  const cells = cellShapeOf(doc, node);
  if (cells !== null && cells.cells?.kind === "computed") return computedPlan(doc, node, cells, cells.cells.rows);
  if (isRecordList(doc, node)) return recordsPlan(doc, node);
  return guessedPlan(doc, node);
}
