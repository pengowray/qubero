// Virtualised address + hex + ascii view.
//
// The browser cannot host a scroll container billions of pixels tall, so this view
// does not use native scrolling for the document. It keeps a place in the file —
// a top row and how far into that row the top edge falls — and renders only the
// rows that fit, with its own scrollbar mapped pixel <-> file offset.
//
// Rows are not all one height: a heading above a part, the extra line a heading
// inside a row cuts it into, and chips that wrap all make a row taller. So the
// view scrolls in pixels over `RowHeights`, a ledger of what each row is worth,
// and a finger that moves twenty pixels moves the bytes twenty pixels whatever
// it is passing over.
//
// What this file owns is the place in the file, the scrolling and pointer work
// that moves it, the cursor and the selection, and the drawing of a row. What
// it asks other files for: `valuefetch.ts` gets the fields and the values from
// the core and holds the last answer while the next is on its way,
// `chipplan.ts` and `chipfit.ts` say where the chips go, `valuelayout.ts` and
// `valuetable.ts` say where the values go, and `hexchips.ts`, `valuecells.ts`
// and `hexheadings.ts` write them into the document.

import type { Doc, Span, Unreadable } from "./doc.ts";
import type { Viewport } from "./outline.ts";
import { layComputed, type HexHeading } from "./computedfields.ts";
import { CHIP_LINES, GUESS_TEXT, type ChipMeasure } from "./chipfit.ts";
import { chipCursorBit, placeChips, type Chip, type ChipBlock } from "./chipplan.ts";
import { ASCII_GLYPHS, fieldStart, glyphOf, HEX, mirrorBit, type GlyphSet } from "./hexcell.ts";
import { HexRows } from "./hexrows.ts";
import { HexLinks, type LinkPlan } from "./hexlinks.ts";
import type { ChipEl } from "./hexchips.ts";
import { segmentPick } from "./segments.ts";
import { headingName, type HeadEl, type PointerAt } from "./hexheadings.ts";
import { PartColors } from "./partcolors.ts";
import { HexLanes, type LaneSpan, type LaneSpot } from "./hexlanes.ts";
import { fieldsTop, headingHeight, headingsByRow, planRows, rowPieces, screenRuns, type HeadingSizes, type ScreenRun } from "./rowpieces.ts";
import { EditMap, movedHeadings, type Runs } from "./editmap.ts";
import { RecordHeads } from "./recordheads.ts";
import { FIELDS, headingByte, inOffsetOrder, Levels, NOTCH_PX, Notches, shownHeadings, shutAt, shutWithin, Zones, type Shut, type Stretch, type Zone } from "./hexzoom.ts";
import { HexFields, PLANS_KEPT } from "./hexfields.ts";
import { FIELD_LINE_PX, type FieldPlan, type FieldRow } from "./fieldrows.ts";
import type { FlatOptions } from "./flatten.ts";
import { RowHeights } from "./rowheights.ts";
import { HEXLANES, HEXGLYPHS } from "./strings.ts";
import { gutterWidth } from "./format.ts";
import type { Cell } from "./doc.ts";
import { ValueFetch } from "./valuefetch.ts";
import { fieldStep, stepDepth, type FieldAt } from "./fieldstep.ts";
import {
  alignedWidth,
  chooseLayout,
  NO_VALUES,
  planRowValues,
  rowLayout,
  uniformWidth,
  type Layout,
  type RowValues,
  type RunCells,
} from "./valuetable.ts";

export type Pane = "hex" | "ascii";
/**
 * What sits to the right of the bytes: the text, the fields, or both. The
 * `-condensed` readings cap a row's chips at three lines and count the rest;
 * without it a row is as tall as its chips need.
 */
export type RightColumn = "text" | "fields" | "fields-condensed" | "both" | "both-condensed";
/** Every reading of the column setting, in the order they are offered. */
export const RIGHT_COLUMNS: readonly RightColumn[] = ["text", "fields", "fields-condensed", "both", "both-condensed"];
/**
 * The same measure with an answer per string kept for as long as it is held.
 *
 * Canvas `measureText` is the expensive call in the value table's arithmetic,
 * and a screenful of a quantised tensor asks it about a couple of thousand
 * cells that between them say a few dozen different things. One table per
 * draw, thrown away with it, so a change of font or of zoom is picked up on
 * the next frame without anything having to say so.
 */
function memoText(measure: ChipMeasure): ChipMeasure {
  const names = new Map<string, number>();
  const values = new Map<string, number>();
  const memo =
    (of: (t: string) => number, seen: Map<string, number>) =>
    (text: string): number => {
      const had = seen.get(text);
      if (had !== undefined) return had;
      const w = of(text);
      seen.set(text, w);
      return w;
    };
  return { name: memo(measure.name, names), value: memo(measure.value, values) };
}

/** Whether a saved or typed value is one of them. */
export function isRightColumn(v: string | null): v is RightColumn {
  return v !== null && (RIGHT_COLUMNS as readonly string[]).includes(v);
}
/** A run of bits, `[startBit, endBit)`. A run of no bits is a place rather than
 *  a stretch, which is what a field of no length has. */
export type BitRange = { readonly startBit: number; readonly endBit: number };

/** Hex shows two digits per byte; binary shows the eight bits. */
export type ViewMode = "hex" | "binary";

export type CursorState = {
  readonly offset: number;
  /** Absolute bit position. In hex mode this is always `offset * 8`. */
  readonly bitOffset: number;
  readonly pane: Pane;
  readonly insertMode: boolean;
  readonly mode: ViewMode;
};

/** How many bytes one copy may carry. A selection can be the whole file, and
 *  the bytes have to be fetched and turned into a string before the clipboard
 *  sees them, so past some size the honest answer is no. */
const COPY_LIMIT_BYTES = 256 * 1024;

/** How long a message stays up before it goes away on its own. */
const NOTICE_MS = 5000;
/** How long after the last edit the records of an archive are read again. */
const REREAD_MS = 250;
/** The keys that move the cursor, and with Shift held take the selection along. */
const MOVES: ReadonlySet<string> = new Set(["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "PageUp", "PageDown", "Home", "End"]);

/** What is left of a throw's speed after a millisecond: about half of it every
 *  350ms, so a hard flick covers tens of rows and a gentle one a handful. */
const GLIDE_DECAY = 0.998;
/** Pixels per millisecond below which a throw is over. Five pixels a second is
 *  not scrolling. */
const GLIDE_STOP = 0.08;

const COPY_TOO_BIG = (bytes: number): string =>
  `Selection too large to copy: ${Math.round(bytes / 1024).toLocaleString()} KB, limit ${COPY_LIMIT_BYTES / 1024} KB.`;
const COPY_PENDING = "Selection is still loading. Try again in a moment.";
const COPY_FAILED = "Couldn't copy to the clipboard.";
/** `why` is what the listing says of a part of a joined stream that will not
 *  unpack: `blocks[50].compressed unpacks to 2098 bytes, not the 2099 the
 *  file says`. */
const COPY_UNREADABLE = (why: string): string => `Couldn't copy: the selection includes unreadable bytes (${why}).`;
const COPY_DONE = (bytes: number, asText: boolean): string =>
  `Copied ${bytes.toLocaleString()} ${bytes === 1 ? "byte" : "bytes"} as ${asText ? "text" : "hex"}.`;

/** What a cursor move does to the selection. An anchor extends from that bit,
 *  which is the one thing a plain "keep" cannot say. */
type Select = "keep" | "clear" | { readonly anchor: number };

/** Where the spans on screen land. See `HexView.placeSpans`, which puts what
 *  `valuefetch.ts` answered onto the rows. */
type Placed = {
  spans: Span[];
  more: boolean;
  trouble: string | null;
  byteSpan: Int32Array;
  band: Uint8Array;
  byRow: Chip[][];
  /** The spans of each run of rows, in the order of the runs. */
  ofRun: Span[][];
};

/** Nothing to place: no template, or the column is turned off. */
const NO_SPANS = (windowBytes: number): Placed => ({
  spans: [],
  more: false,
  trouble: null,
  byteSpan: new Int32Array(windowBytes).fill(-1),
  band: new Uint8Array(0),
  byRow: [],
  ofRun: [],
});

/**
 * What one draw is drawing: the shape the view is in, the bytes and the spans
 * for the rows on screen, and where the headings fall.
 *
 * Read once at the top of `render` and handed down, so that the steps of a
 * draw agree about what they are drawing however many of them there are, and
 * so that none of them asks the document for the same answer twice.
 */
/** What the stylesheet says the rows are built out of: the heading lines, a
 *  line of chips, and a line of a table of values. */
export type Sizes = HeadingSizes & {
  readonly valLine: number;
};

/**
 * Everything one draw needs, gathered before any of it is written: the shape
 * the view is in, the bytes and the fields for the rows on screen, where the
 * headings fall, and where the cursor is. `hexrows.ts` writes it into the
 * elements and reaches for nothing else while it does.
 */
export type Frame = {
  readonly bpr: number;
  readonly len: number;
  readonly addrWidth: number;
  /** The first byte on screen. */
  readonly start: number;
  /** The row of the file at each place on screen, from the top down. Rows of a
   *  closed structure are left out, so one is not always one more than the last,
   *  and what is held below for the bytes on screen goes by their place on
   *  screen: byte `i` of the row at place `r` is at `r * bpr + i`. */
  readonly rows: readonly number[];
  /** Where the first of them comes in a count of the rows that have a height. */
  readonly order: number;
  /** The structures drawn as their heading line alone, as stretches of bytes. */
  readonly shut: readonly Shut[];
  readonly bytes: Uint8Array;
  /** By place on screen: false while some of the row's bytes are on their
   *  way. */
  readonly complete: readonly boolean[];
  /** Bytes on screen that cannot be made, drawn as `??` with `why` on hover:
   *  a part of a joined stream that will not unpack, or a block missing from
   *  a dump. Each stretch has its own reason, in order. Empty when there are
   *  none. */
  readonly unreadables: readonly Unreadable[];
  readonly binary: boolean;
  readonly fields: boolean;
  readonly showText: boolean;
  /** True when the chips are drawn under the bytes rather than beside them. */
  readonly below: boolean;
  readonly templated: boolean;
  /** How many lines of chips a row may hold before the rest is counted. */
  readonly maxLines: number;
  readonly selection: BitRange | null;
  readonly spans: Span[];
  /** True when the column stopped short of naming every field on screen. */
  readonly more: boolean;
  readonly trouble: string | null;
  readonly byteSpan: Int32Array;
  /** 1 for a span whose bytes are shaded, by index into `spans`. */
  readonly band: Uint8Array;
  readonly byRow: Chip[][];
  readonly headsByRow: HexHeading[][];
  /** The table of values each row draws under its chips, one per row on
   *  screen. `NO_VALUES` for a row no folded run covers. */
  readonly values: readonly RowValues[];
  /** How wide an aligned table is drawn, so a byte of it has the pitch of a
   *  byte of the bytes. */
  readonly valsWidth: number;
  /** Where the cursor is and what it looks like, taken once at the start of
   *  the draw. Every mark on the bytes is settled here rather than read off
   *  the view row by row, so that what one row shows cannot disagree with
   *  what the next one does. */
  readonly cursor: number;
  readonly bit: number;
  /** The characters the text column writes, one per byte value. */
  readonly glyphs: GlyphSet;
  readonly pane: Pane;
  readonly nibble: 0 | 1;
  readonly insertMode: boolean;
  readonly highlight: readonly BitRange[];
  readonly linked: BitRange | null;
  /** The cursor as a bit offset, which is what marks a cell of a value
   *  table. */
  readonly cursorBit: number;
  /** How far the top row is scrolled up past the top edge. */
  readonly topPx: number;
  /** A row's own height, and how wide the column beside it is. */
  readonly rowHeight: number;
  readonly noteWidth: number;
  /** What the stylesheet says the rest of a row is built out of. */
  readonly sizes: Sizes;
  /** True for the readings that trade room for rows: the chips stop at three
   *  lines and every heading stays above the row. */
  readonly condensed: boolean;
  /** How wide the chips' own text is drawn, with an answer kept per string
   *  for the length of the draw. @see memoText */
  readonly chipMeasure: ChipMeasure;
  /** What the top row carries in from above, put here by the row that finds
   *  it and read by the strip pinned over the rows. */
  pinned: ChipBlock | null;
};

/** A place in the file kept at one height on screen while the rows around it
 *  change: a byte, or the heading `key` names if there is one, and how far its
 *  top edge is below the top of the box the rows are in. */
type Anchor = {
  readonly byte: number;
  readonly key: string | null;
  readonly y: number;
  /** The bit, where the byte is on the rows of two fields that share it and
   *  the place is on one of them. */
  readonly bit?: number;
  /** The row of a field, by the structure's heading and the item's key, where
   *  the place is the row and not one of its bytes. Many rows show no byte, so
   *  a byte alone cannot name them. In a narrow view the bytes are a line below
   *  the top of the row, so the two are at different heights there. */
  readonly row?: { readonly key: string; readonly item: string };
};

/** What an anchor is on, without the height. */
type Place = Omit<Anchor, "y">;

/** How long after the last edit the rows of a very long structure are read
 *  again. */
const FIELDS_LATER_MS = 250;

/** The view's width below which a field's row is two lines, the name and the
 *  value over the bytes: there is no room beside eight bytes for both. */
const TWO_LINES_BELOW = 560;

/** What the rows of a structure's fields are known by where they go on after a
 *  field that kept its address rows. The first block is under the structure's
 *  own heading and has its key. */
function blockKey(key: string, block: number): string {
  return block === 0 ? key : `${key}#${block}`;
}

/** The key of the structure's own heading, from the key of any of its blocks. */
function headKey(key: string): string {
  return key.replace(/#\d+$/, "");
}

/** The anchor of the last change of level, where the view stood once it was
 *  drawn, and where the pointer was for it. No pointer for a change made from
 *  the keyboard or by moving the cursor. */
type Held = Anchor & {
  readonly from: { readonly x: number; readonly y: number; readonly spot: LaneSpot | null } | null;
  readonly topRow: number;
  readonly topPx: number;
};

export class HexView {
  readonly el: HTMLElement;
  private readonly rowsEl: HTMLElement;
  /** The elements the grid is drawn in, and the writing of a frame into
   *  them. @see hexrows.ts */
  private readonly grid: HexRows;
  private readonly track: HTMLElement;
  private readonly thumb: HTMLElement;

  private topRow = 0;
  /** How far into the top row the top edge of the view falls, in pixels. Always
   *  less than that row's height: `render` normalises it after measuring. */
  private topPx = 0;
  /** What each row is worth in pixels, so a scroll can be one. */
  private readonly ledger = new RowHeights();
  /** How many times in a row a draw has moved the top row while keeping its
   *  place, so a file whose rows keep changing height cannot draw forever. */
  private renormPasses = 0;
  private visibleRows = 1;
  private rowHeight = 20;
  private bytesPerRow = 16;
  private cursor = 0;
  private nibble: 0 | 1 = 0;
  /** Bit within the cursor byte, 0 = most significant. Set by a bit move or by
   * picking a field that starts inside a byte; any byte-level move clears it. */
  private bit = 0;
  private mode: ViewMode = "hex";
  private pane: Pane = "hex";
  private insertMode = false;
  /**
   * A touch drag that is scrolling. Enough of the recent movement is kept to
   * throw the view when the finger lifts.
   */
  private dragging: { startY: number; startPx: number; lastY: number; lastT: number; velocity: number } | null = null;
  /** The frame request of a throw still slowing down, if one is running. */
  private glide: number | null = null;
  /** Wheel travel not yet drawn, and the frame booked to draw it. A wheel
   *  reports several times a frame, and every report used to be a draw. */
  private wheelPx = 0;
  private wheelFrame: number | null = null;
  /** The wheel turned over something it changes the level of. */
  private readonly notches = new Notches();
  private readonly lanes = new HexLanes();
  private readonly partColors: PartColors;
  /**
   * A mouse drag that is selecting rather than scrolling. The pane is fixed at
   * the button press: a drag that wandered from the bytes into the text column
   * would be selecting two different things at once.
   */
  private selDrag: { pane: Pane; anchor: number; unit: number; x: number; y: number; raf: number | null } | null = null;
  /**
   * The two ends of the selection, in absolute bits. A null anchor means
   * nothing is selected, and so does an anchor equal to the focus.
   *
   * Bits rather than bytes because everything else here is bits: a selection
   * dragged in hex or text snaps to whole bytes, one dragged over binary bits
   * does not, and both are the same value.
   */
  private selAnchor: number | null = null;
  private selFocus = 0;
  /**
   * How long one record of what is on the screen is, where the screen is a run
   * of records and they are mostly one length.
   *
   * A stream of records read sixteen bytes to a row is a stream read across
   * the grain: every record starts at a different column and nothing lines up
   * with anything. Read at the length of a record, the same field of every
   * record is in the same column and the stream is a table. `every` says
   * whether they are all that length or only most, which is the difference
   * between a row that is a record and a row that usually is.
   *
   * Answered from what is on the screen rather than from the whole file: the
   * question is asked about what the reader is looking at, and reading a
   * quarter of a million records to answer it is not worth a row width.
   */
  recordStride(): { bytes: number; every: boolean; unit: string | null } | null {
    const sizes = new Map<number, number>();
    let records = 0;
    let unit: string | null = null;
    for (const run of this.onScreen) {
      for (const c of run.cells) {
        if (c.kind !== "composite" || c.size_bits % 8 !== 0) continue;
        const bytes = c.size_bits / 8;
        records += 1;
        unit ??= run.unit;
        sizes.set(bytes, (sizes.get(bytes) ?? 0) + 1);
      }
    }
    // Too few to have a rhythm, and a row of three bytes is not a row.
    if (records < 4) return null;
    let bytes = 0;
    let most = 0;
    for (const [n, count] of sizes) {
      if (count > most || (count === most && n > bytes)) [bytes, most] = [n, count];
    }
    if (bytes < 4 || bytes > 64 || most * 2 < records) return null;
    return { bytes, every: most === records, unit };
  }

  /**
   * The bit runs to highlight: usually one, the field the cursor is in, but a
   * value the format does not keep in one piece takes more than one. A five-bit
   * ggml weight is four bits of `qs` and one bit of `qh` sixteen bytes away,
   * and marking only the four would be marking the wrong thing.
   */
  private highlight: readonly BitRange[] = [];
  /**
   * The stretch this view's bytes are linked to another tab's by: the bits a
   * byte of an unpacked stream came from, or the bytes a compressed field
   * unpacked to. Drawn as an outline rather than as a fill, because it is
   * neither the cursor nor the selection: it says where the *other* tab is
   * looking, and clicking it goes there.
   */
  private linked: BitRange | null = null;
  private rightColumn: RightColumn = "text";
  /** The characters the text column writes, and the name the reader picked
   *  them by. ASCII until told otherwise, which is what a hex dump's text
   *  column has always been. */
  private glyphs: GlyphSet = ASCII_GLYPHS;
  private glyphsName = "ASCII";
  /** What the field column asks the core for, which fields are on screen and
   *  what a folded run's elements read as — and what it keeps on screen while
   *  it waits for the next answer. */
  private readonly fetch: ValueFetch;
  /** Width of the annotation column, measured from the last frame. */
  private noteWidth = 0;
  /** How wide the chips under the heading of a part with no bytes may be.
   *  Read again with every change of shape. Zero while the view is hidden. */
  private headWidth = 0;
  /** Width of one byte of the hex column, measured from the last frame, so a
   *  byte of an aligned value table can be drawn at the same pitch. */
  private hexPitch = 0;
  /** How a value cell's text is measured, read from a drawn cell's own font.
   *  Null until there has been one on screen to read; the chips' font stands
   *  in until then, which is a size larger and so errs towards uniform. */
  private valFonts: ChipMeasure | null = null;
  /** The folded runs the last draw put on the screen, for the question the
   *  row-width control asks about them. */
  private onScreen: readonly RunCells[] = [];
  /**
   * Where the chips are drawn. Beside the bytes while there is room for them;
   * below the bytes, across the whole row, when a wide row has squeezed the
   * side column down to nothing.
   *
   * Three states rather than a flag, because the measurement that decides it
   * is the one the decision changes: chips below are as wide as the row, so
   * measuring them again would always say "there is room" and send them back.
   * Only `unknown` decides; `remeasure` puts it back there.
   */
  private arrangement: "unknown" | "side" | "below" = "unknown";
  /** Below which side column the chips go under the bytes instead. A column
   *  narrower than this holds one short chip and cuts every other one off. */
  private static readonly NOTE_MIN = 120;
  /** How a chip's two runs of text are measured, read from a drawn chip's own
   *  fonts. Null until there has been a chip on screen to read. */
  private chipFonts: ChipMeasure | null = null;
  /** The two sizes only the browser can answer: how wide the field column is,
   *  which decides how many chips fit on a row, and how tall the scrollbar
   *  track is. Both are asked for at the end of a redraw, after it has written
   *  to the document, so each one costs a fresh layout of the whole view. Only
   *  a resize or a change of shape moves them, and `relayout` — which every one
   *  of those goes through — throws them away. */
  private metrics: { readonly noteWidth: number; readonly noteLeft: number; readonly trackH: number } | null = null;
  /** The third size only the browser can answer: how tall a row is and how
   *  many of them fit. Measuring it reads `clientHeight` and a computed style,
   *  which forces a layout of everything the draw just wrote, so it is held
   *  here and thrown away by `relayout` alongside `metrics`. */
  private fit: { readonly rowHeight: number; readonly visibleRows: number } | null = null;
  /** How tall the space for rows is, from the same measurement. */
  private viewH = 0;
  /** How wide the box the rows are laid out in was when it was last drawn, so
   *  a resize can say whether a row could have come out a different height.
   *  Negative until there has been a box to measure, which makes the first
   *  layout a change of width and so measures everything. */
  private boxWidth = -1;
  /** What the stylesheet says a heading line, a smaller one, and one line of
   *  chips are tall, so a row's height can be worked out before it is drawn.
   *  Read with `fit`, since only a change of style moves them. */
  private sizes: Sizes = {
    heading: [36, 26],
    /** The heading for the part that starts at the front of the file, which
     *  has nothing above it to be spaced away from. */
    headingFirst: [26, 20],
    chipLine: 22,
    valLine: 18,
  };
  /** True while a press in the field column is being answered, so a cursor
   *  move made in answer to it leaves the view where it is. See `inPlace`. */
  private holding = false;
  /** True while a move is still settling, so `render` puts the work off to the
   *  end of it. Moving the cursor draws the rows, then tells the rest of the
   *  app, which comes straight back with the field to highlight and draws them
   *  a second time. The first drawing is never seen: both happen inside one
   *  event, and the browser paints once at the end of it. */
  private settling = false;
  /** Whether the last frame drawn had the cursor's whole cell on screen, and
   *  where the view stood for it. A frame that starts from the same place
   *  and pushes the cursor off has grown rows above it: chips and values for
   *  bytes that arrived after the jump, which a large file sends in pieces.
   *  That frame brings the cursor back. One that starts from somewhere else
   *  was scrolled, and is left where the scroll put it; one whose cursor has
   *  moved, or whose view has changed height, is a move or a resize, each of
   *  which decides for itself what to show (`settle`, `relayout`). */
  private cursorShown: { readonly topRow: number; readonly topPx: number; readonly cursor: number; readonly viewH: number } | null = null;
  /** The bit the cursor was on when the rows were last drawn. A cursor that is
   *  somewhere else when the view is laid out was moved while the view was
   *  hidden: a pick in the text, the listing or a report. */
  private cursorDrawn = 0;
  /** Whether the cursor's whole cell was on screen when the rows were last
   *  drawn, wherever that draw was made from. */
  private cursorSeen = false;
  /** True while the view has no box to draw in: another view or another tab
   *  is showing. */
  private away = false;
  /** True from a move of the cursor that brought it on screen until the reader
   *  scrolls or changes a level. While it is true, a draw that finds the
   *  cursor off screen brings it back: the structures around it are read
   *  again after an edit, and their rows can come out taller or shorter. */
  private following = false;
  /** True while `revealCursor` is moving the view, so the frames it draws do
   *  not each start another reveal. */
  private revealing = false;
  /** True while a press of the mouse on a byte moves the cursor there. */
  private pressing = false;
  /** The same as `revealing`, for `hold`. */
  private holdingStill = false;
  /** How many draws are under way, so only the outermost one decides. */
  private drawing = 0;
  /**
   * How tall the band at the top of the rows is that the strip of fields
   * carried down from above stands in: one line of chips, while the fields
   * are shown, and nothing otherwise. The rows start under it, so the strip
   * covers none of them. It is there whether or not anything is carried, so
   * the rows do not move as a field scrolls past the top edge.
   */
  private band = 0;

  onCursorChange: (c: CursorState) => void = () => {};
  /** A field picked in the annotation column. `atBit`, when there is one, is
   *  where the cursor goes: the bytes beside the chip that was pressed, which
   *  are not always the field's first. */
  onPickField: (path: readonly number[], throughBit?: number, atBit?: number) => void = () => {};
  /** A chip marked as holding a file was pressed twice: open those bytes as a
   *  document of their own. The same thing the listing's Open unpacked does,
   *  reached from the bytes rather than from the list of parts. */
  onOpenUnpacked: (path: readonly number[]) => void = () => {};
  /** Open a run of records as a table, on the same second press. */
  onOpenTable: (path: readonly number[]) => void = () => {};
  /** Whether a list reads as a table. Answered by the page: it takes the file,
   *  which the view does not read for itself. */
  tableAt: (path: readonly number[]) => boolean = () => false;
  /** The selection after it changed, or null when there is none. */
  onSelectionChange: (r: BitRange | null) => void = () => {};
  /** The stretch of the file on screen, after every draw. The rail marks the
   *  part of the file it falls in. */
  onViewport: (v: Viewport) => void = () => {};
  /** The parts of the file, as the listing names them. Drawn as heading lines
   *  before the row each one starts in. */
  sections: readonly HexHeading[] = [];
  /** Every heading given, including the ones this reading leaves out, moved to
   *  where the edits since have put them. */
  private allSections: readonly HexHeading[] = [];
  /** The headings as they were given, and what the document was made of then. */
  private given: readonly HexHeading[] = [];
  private givenRuns: Runs;
  /** The ones the listing gave, before the records of a long archive were put
   *  among them, and what the document was made of then. */
  private listed: readonly HexHeading[] = [];
  private listedRuns: Runs;
  private readonly records: RecordHeads;
  /** The timer for reading the records again after an edit. */
  private reread = 0;
  /** The row of a field that was across the top edge at the last draw, and
   *  how far under the top of the box its top was. Null when none was. */
  private topField: Anchor | null = null;
  /** The timer of `learnLater`, or 0. */
  private fieldsLater = 0;
  /** How far the top row has moved down the file, in pixels, by headings being
   *  found above it. What keeps a distance from the top of the file across a
   *  draw has to add what this has grown by. */
  private shifted = 0;
  /** What the document is made of now. */
  private runs: Runs;
  /** The structures those headings name, by the bytes they cover. */
  private zones = new Zones([], 0);
  /** The level each of them is at. A file arrives with all of them at Bytes. */
  private readonly levels = new Levels();
  /** The rows of the ones shown as one row per field. */
  private readonly fields: HexFields;
  /** How the listing walks a part of the file into rows, given by the app:
   *  see `ListingReport.partOpts`. */
  set fieldOpts(opts: () => FlatOptions) {
    this.fields.opts = opts;
  }
  /** The edits made to the file when it last changed. */
  private edits = 0;
  /** The paths of the headings drawn, for `placeSpans`. */
  private headed: { readonly of: readonly HexHeading[]; readonly paths: ReadonlySet<string> } = { of: [], paths: new Set() };
  /** The template they were set under. */
  private levelsOf: string | null = null;
  /** The stretches of the file that take no rows because of it, and the
   *  headings that are left. Worked out by `rebuildStructural`. */
  private shut: readonly Shut[] = [];
  private heads: readonly HexHeading[] = [];
  /** The lane the last press of a button or a finger was on, or null. */
  private pressedLane: LaneSpot | null = null;
  /** Whether the last drag ended over a closed structure, which the selection
   *  went into and the cursor did not. */
  private cursorBehind = false;
  /** What the last change of level kept in place, for as long as nothing else
   *  moves the view. See `hold`. */
  private held: Held | null = null;

  /** Where a one-off message goes. The grid has no status bar of its own, and
   *  a copy that did not happen has to say so where the user is looking. */
  private readonly notice: HTMLElement;
  private noticeTimer = 0;
  /** The arrows drawn from the fields a field depends on to the field itself.
   *  Off by default, and inert while it is off. */
  readonly links: HexLinks;

  constructor(private readonly doc: Doc) {
    this.fetch = new ValueFetch(doc, () => this.render());
    this.partColors = new PartColors(doc);
    this.edits = doc.editCount;
    this.runs = this.givenRuns = this.listedRuns = doc.runs();
    this.records = new RecordHeads(doc);
    this.fields = new HexFields(doc);
    this.levels.can = (z) => this.canList(z);
    this.el = document.createElement("div");
    this.el.className = "hexview";
    this.el.tabIndex = 0;
    this.el.setAttribute("role", "grid");
    this.el.setAttribute("aria-label", "File contents");

    this.grid = new HexRows({
      field: this.pickField,
      value: this.pickValue,
      heading: { go: this.pressHeading, fold: this.foldHeading, list: this.listHeading },
      folds: (h) => this.zones.of(h) !== null,
      listed: (h) => {
        const z = this.zones.of(h);
        return z === null || !this.canList(z) ? null : this.levels.of(z) === FIELDS;
      },
      fields: (body, h) => this.fields.place(body, h),
      color: (h) => this.partColors.of(h),
      isTable: (path) => this.tableAt(path),
      lowBitFirst: this.lowBitFirst,
      originNote: (path) => this.originNotes.get(path.join(".")) ?? null,
    });
    this.rowsEl = document.createElement("div");
    this.rowsEl.className = "hv-rows";
    this.links = new HexLinks((byte) => this.byteBox(byte));
    this.links.nextShown = (byte) => this.nextDrawnByte(byte);
    // Last, so the arrows are over the bytes rather than under them. It draws
    // nothing until it is switched on, and never takes part in layout.
    this.rowsEl.append(this.grid.inner, this.lanes.el, this.grid.pinned, this.links.el);
    const body = document.createElement("div");
    body.className = "hv-body";
    body.append(this.grid.header, this.rowsEl);

    this.track = document.createElement("div");
    this.track.className = "hv-track";
    this.track.setAttribute("aria-hidden", "true");
    this.thumb = document.createElement("div");
    this.thumb.className = "hv-thumb";
    this.track.append(this.thumb);

    this.notice = document.createElement("div");
    this.notice.className = "hv-notice";
    this.notice.setAttribute("aria-live", "polite");
    this.notice.hidden = true;

    this.el.append(body, this.track, this.notice);

    new ResizeObserver(() => this.relayout()).observe(this.rowsEl);
    this.el.addEventListener("wheel", (e) => this.onWheel(e), { passive: false });
    // The view scrolls itself, so no touch here is ever a page gesture. Saying
    // so with `touch-action` alone is not enough: a drag down means scroll up,
    // and the browser reads a drag down from the top of the page as pull to
    // refresh, which throws the file away mid-scan.
    this.el.addEventListener("touchmove", (e) => e.preventDefault(), { passive: false });
    this.el.addEventListener("keydown", (e) => this.onKey(e));
    // Delegated rather than a handler per chip: six hundred chips are on
    // screen at once and they are reused across redraws, so a listener each
    // would be six hundred to attach and none of them would survive a chip
    // being filled with a different field.
    this.el.addEventListener("dblclick", (e) => {
      const t = e.target;
      if (!(t instanceof HTMLElement)) return;
      const at = t.closest<HTMLElement>("[data-opens]")?.dataset["opens"];
      if (at !== undefined) {
        e.preventDefault();
        this.onOpenUnpacked(at === "" ? [] : at.split(".").map(Number));
        return;
      }
      // The other thing a second press opens: the run under the chip, read as
      // the rows it is.
      const table = t.closest<HTMLElement>("[data-table]")?.dataset["table"];
      if (table === undefined) return;
      e.preventDefault();
      this.onOpenTable(table === "" ? [] : table.split(".").map(Number));
    });
    this.el.addEventListener("relayout", () => this.relayout());
    this.rowsEl.addEventListener("pointerdown", (e) => this.onPointerDown(e));
    this.rowsEl.addEventListener("pointermove", (e) => this.onPointerMove(e));
    this.rowsEl.addEventListener("pointerover", (e) => this.onChipOver(e));
    this.rowsEl.addEventListener("pointerout", (e) => this.onChipOut(e));
    this.rowsEl.addEventListener("pointerdown", () => this.restOn(null), true);
    this.rowsEl.addEventListener("pointerup", (e) => this.onPointerUp(e));
    this.rowsEl.addEventListener("pointercancel", (e) => this.onPointerUp(e));
    this.rowsEl.addEventListener("click", (e) => this.onLaneClick(e));
    this.rowsEl.addEventListener("click", (e) => this.onFieldClick(e));
    this.track.addEventListener("pointerdown", (e) => this.onTrackDown(e));
    this.track.addEventListener("pointermove", (e) => this.onTrackMove(e));
    this.track.addEventListener("pointerup", (e) => this.onTrackUp(e));
    this.track.addEventListener("pointercancel", (e) => this.onTrackUp(e));
    doc.onChange(() => {
      // An undo can take away the bytes the cursor or the selection was on,
      // and a key typed past the end of the file stops the editor for good.
      const bits = doc.lengthBits;
      if (this.selAnchor !== null && Math.max(this.selAnchor, this.selFocus) > bits) this.setSelection(Math.min(this.selAnchor, bits), Math.min(this.selFocus, bits));
      if (this.cursor * 8 + this.bit > bits) {
        this.cursor = Math.floor(bits / 8);
        this.bit = bits % 8;
        this.nibble = 0;
        this.onCursorChange(this.cursorState);
      }
      this.forgetOrigins();
      const edited = doc.editCount !== this.edits;
      this.edits = doc.editCount;
      this.fetch.forgetAll();
      this.fields.stale();
      const at = edited && this.levels.any ? this.anchorOf({ byte: this.cursor, key: null }) : null;
      // An insert or a delete moves every later byte onto a different row, so
      // what those rows were measured at belongs to bytes that are no longer
      // there. The headings move with the bytes at once, and arrive again
      // through `setSections` when the edited file has been read.
      const rows = this.ledger.rowCount;
      this.ledger.setRows(this.totalRows);
      this.ledger.clearMeasured();
      const moved = edited && this.followEdit();
      // The rows of the structures on screen that are shown as their fields
      // are read again here, so that the heights are worked out once.
      if (edited) this.learnLater();
      const listed = this.learnFields();
      if (moved || listed || this.ledger.rowCount !== rows) this.rebuildStructural();
      // The cursor may now be on a byte of a closed structure, and what is
      // typed next must not change a byte that is not drawn.
      if (edited && this.openAtCursor() && at !== null) this.hold(at, null);
      else this.render();
    });
  }

  // ----- geometry -----

  private get totalRows(): number {
    return Math.max(1, Math.ceil((this.doc.lengthBytes + 1) / this.bytesPerRow));
  }
  /** Where the top edge of the view sits, in pixels from the top of the file. */
  private get scrollY(): number {
    return this.ledger.heightBefore(this.topRow) + this.topPx;
  }
  /** The furthest down the view may go: far enough for the last row to be
   *  whole, and no further. */
  private get maxScrollY(): number {
    return Math.max(0, this.ledger.totalHeight() - this.viewH);
  }

  /**
   * What the headings and the closed structures make of the rows, worked out
   * before anything is drawn. See `planRows`.
   */
  private rebuildStructural(): void {
    this.ledger.setBase(this.rowHeight);
    this.ledger.setRows(this.totalRows);
    this.shut = this.levels.any
      ? this.zones.shut(
          (z) => this.levels.isShut(z),
          (z) => this.listedOf(z),
        )
      : [];
    this.heads = this.withFields(shownHeadings(this.sections, this.shut));
    const plan = planRows(this.heads, this.shut, this.bytesPerRow, this.totalRows, this.isCondensed, this.sizes, this.rowHeight);
    this.ledger.setHidden(plan.hidden);
    this.ledger.setStructural(plan.extras);
    // The top row is always one that can be seen.
    if (this.ledger.isHidden(this.topRow)) {
      const next = this.ledger.nextShown(this.topRow);
      this.topRow = next < this.totalRows ? next : this.ledger.lastShown();
      this.topPx = 0;
    }
  }

  // ----- structures shown as one row per field -----

  /** A structure's bytes, cut at the end of the file. */
  private stretchOf(z: Zone): Stretch {
    return { from: z.from, to: Math.min(z.to, this.doc.lengthBytes) };
  }

  /**
   * Whether a structure can be shown as one row per field.
   *
   * A part that has structures inside it cannot: they are what is listed, each
   * under its own heading. Nor can a part with no bytes, which has its values
   * under its heading already, or a structure whose rows were worked out and
   * came to none.
   */
  private canList(z: Zone): boolean {
    if (z.head.computed !== undefined || this.doc.template === null) return false;
    if (z.level === 0 && (this.zones.hasInside(z) || (this.records.active && this.records.isList(z.head)))) return false;
    const plan = this.fields.planOf(z.head.key);
    return plan === null || plan.rows.length > 0;
  }

  /** The rows of a structure, when they are known for the bytes it has now and
   *  the width the rows have now. */
  private planFor(z: Zone): FieldPlan | null {
    const plan = this.fields.planOf(z.head.key);
    if (plan === null || plan.rows.length === 0) return null;
    const s = this.stretchOf(z);
    return plan.bpr === this.bytesPerRow && plan.zone.from === s.from && plan.zone.to === s.to ? plan : null;
  }

  /** The rows of a structure that is drawn as its fields, or null. */
  private drawnPlan(z: Zone): FieldPlan | null {
    return this.levels.isListed(z) ? this.planFor(z) : null;
  }

  /** The stretches of a structure drawn as its fields that have no address
   *  rows, for `Zones.shut`. */
  private listedOf(z: Zone): readonly Stretch[] | null {
    const plan = this.drawnPlan(z);
    if (plan === null) return null;
    // A structure that runs to the end of the file has the place after the
    // last byte as well.
    return plan.listed.map((l) => (l.to === plan.zone.to && z.to === Infinity ? { from: l.from, to: Infinity } : l));
  }

  /** The headings with the rows of the structures drawn as their fields: under
   *  the structure's own heading, and where they go on after a field that
   *  keeps its address rows. */
  private withFields(heads: readonly HexHeading[]): readonly HexHeading[] {
    const plans = new Map<string, FieldPlan>();
    for (const s of this.shut) if (s.listed && !plans.has(s.zone.head.key)) plans.set(s.zone.head.key, this.planFor(s.zone) as FieldPlan);
    // One whose first field keeps its address rows has no stretch to be found
    // by.
    if (this.levels.any && this.fields.size > 0) {
      for (const key of this.fields.keys()) {
        if (plans.has(key)) continue;
        const plan = this.fields.planOf(key) as FieldPlan;
        const z = this.zones.chainAt(plan.zone.from).find((c) => c.head.key === key);
        if (z !== undefined && this.drawnPlan(z) === plan) plans.set(key, plan);
      }
    }
    if (plans.size === 0) return heads;
    const rowPx = this.fields.rowPx;
    const more: HexHeading[] = [];
    const out = heads.map((h) => {
      const plan = plans.get(h.key);
      if (plan === undefined) return h;
      const stamp = this.fields.stampOf(h.key);
      const of = (block: number): HexHeading["fields"] => {
        const b = plan.blocks[block] as FieldPlan["blocks"][number];
        return { plan, block, px: (b.to - b.from) * rowPx, rowPx, stamp };
      };
      for (let k = 1; k < plan.blocks.length; k++) {
        const at = (plan.blocks[k] as FieldPlan["blocks"][number]).at;
        more.push({ ...h, key: blockKey(h.key, k), offsetBits: at * 8, sizeBits: 0, bare: true, fields: of(k) } as HexHeading);
      }
      return { ...h, fields: of(0) } as HexHeading;
    });
    if (more.length === 0) return out;
    more.sort((a, b) => a.offsetBits - b.offsetBits);
    // Both are in order of offset. Where rows go on at the byte another
    // structure starts at, they are the end of this one and come first.
    const merged: HexHeading[] = [];
    let m = 0;
    for (const h of out) {
      while (m < more.length && headingByte(more[m] as HexHeading) <= headingByte(h) && (more[m] as HexHeading).offsetBits <= h.offsetBits) merged.push(more[m++] as HexHeading);
      merged.push(h);
    }
    while (m < more.length) merged.push(more[m++] as HexHeading);
    return merged;
  }

  /** The row that draws a byte of a structure shown as its fields: the
   *  structure, its rows, which of them, and the heading the row is under.
   *  Null for a byte that is on an address row or is not drawn. */
  private fieldAt(bit: number): { readonly zone: Zone; readonly plan: FieldPlan; readonly row: number; readonly block: number; readonly key: string; readonly at: number } | null {
    const byte = Math.floor(bit / 8);
    const s = shutAt(this.shut, byte);
    if (s === null || !s.listed) return null;
    const plan = this.planFor(s.zone);
    if (plan === null) return null;
    const row = plan.rowAt(bit);
    return row < 0 ? null : this.fieldSpot(s.zone, plan, row);
  }

  private fieldSpot(zone: Zone, plan: FieldPlan, row: number): { readonly zone: Zone; readonly plan: FieldPlan; readonly row: number; readonly block: number; readonly key: string; readonly at: number } {
    const block = plan.blockOf(row);
    return { zone, plan, row, block, key: blockKey(zone.head.key, block), at: block === 0 ? headingByte(zone.head) : (plan.blocks[block] as FieldPlan["blocks"][number]).at };
  }

  /** Whether a byte is drawn: on an address row, or on the row of a field. */
  private isDrawn(byte: number): boolean {
    const s = shutAt(this.shut, byte);
    return s === null || (s.listed && this.fieldAt(byte * 8) !== null);
  }

  /** Whether the cursor is on a byte of a structure set to Fields that none of
   *  its rows shows. The structure shows its address rows while it is. */
  private undrawnAt(z: Zone, byte: number): boolean {
    const plan = this.planFor(z);
    if (plan === null) return false;
    // The place after the last byte of the file, where bytes are added, is on
    // an address row and never on the row of a field.
    if (byte >= plan.zone.to) return z.to === Infinity && plan.listed.some((l) => l.to === plan.zone.to);
    return !plan.draws(byte);
  }

  /** The structures near the screen that are set to Fields, which are the ones
   *  whose rows are kept. */
  private fieldZonesNear(): Zone[] {
    const bpr = this.bytesPerRow;
    // Two screens either way, in pixels. Counted in rows of the ledger it
    // would be far more: a structure drawn as its fields is one row of the
    // ledger however many rows of fields it has, so two screens of ledger rows
    // held the rows of thirty structures to draw one.
    const y = this.scrollY;
    const from = this.ledger.rowAtY(Math.max(0, y - 2 * this.viewH)).row * bpr;
    const to = (this.ledger.rowAtY(y + 3 * this.viewH).row + 1) * bpr;
    const out: Zone[] = [];
    for (const zones of [this.zones.parts, this.zones.inner]) {
      let lo = 0;
      let hi = zones.length;
      while (lo < hi) {
        const mid = (lo + hi) >> 1;
        if ((zones[mid] as Zone).to <= from) lo = mid + 1;
        else hi = mid;
      }
      for (let i = lo; i < zones.length && (zones[i] as Zone).from < to && out.length < PLANS_KEPT / 2; i++) {
        const z = zones[i] as Zone;
        if (this.levels.of(z) === FIELDS) out.push(z);
      }
    }
    const own = this.zones.chainAt(this.cursor).find((z) => this.levels.of(z) === FIELDS);
    if (own !== undefined && !out.includes(own)) out.push(own);
    return out;
  }

  /**
   * Read the rows of the structures near the screen that are set to Fields,
   * where they are not known or the file has changed since. True when that
   * changes how tall anything is.
   *
   * Only near the screen, as far as two screens either way: a lane can set
   * every file of an archive to Fields at once, and the rows of fifty thousand
   * of them are not read to draw twenty. The ones further off are drawn as
   * their bytes until the view comes to them.
   */
  private learnFields(): boolean {
    // With nothing at Fields the rows that are known are kept, at most
    // `PLANS_KEPT` structures of them: going back in to a structure of 60,000
    // rows would otherwise read them all again, which takes about 0.4 s.
    if (!this.levels.any) return false;
    if (this.doc.template === null) {
      if (this.fields.size === 0) return false;
      this.fields.forget();
      return true;
    }
    const rowPx = this.headWidth > 0 && this.headWidth < TWO_LINES_BELOW ? 2 * FIELD_LINE_PX : FIELD_LINE_PX;
    let changed = rowPx !== this.fields.rowPx && this.fields.size > 0;
    this.fields.rowPx = rowPx;
    const near = this.fieldZonesNear();
    const bpr = this.bytesPerRow;
    for (const z of near) {
      const s = this.stretchOf(z);
      if (this.fields.isFresh(z.head.key, s, bpr)) continue;
      // A very long one is read again when the typing stops.
      if (this.fieldsLater !== 0 && this.fields.isLarge(z.head.key, s, bpr)) continue;
      const was = this.drawnPlan(z) !== null;
      const moved = this.fields.learn(z.head, s, bpr);
      if (moved && (was || this.drawnPlan(z) !== null)) changed = true;
    }
    if (this.fields.size > PLANS_KEPT) {
      const keep = new Set(near.map((z) => z.head.key));
      for (const key of this.fields.keys()) {
        if (keep.has(key)) continue;
        this.fields.drop(key);
        changed = true;
      }
    }
    return changed;
  }

  /** After an edit, put off reading the rows of very long structures again
   *  until no key has been pressed for a moment. */
  private learnLater(): void {
    if (!this.fields.anyLarge) return;
    window.clearTimeout(this.fieldsLater);
    this.fieldsLater = window.setTimeout(() => {
      this.fieldsLater = 0;
      this.render();
    }, FIELDS_LATER_MS);
  }

  /** What is drawn at the top edge of the view: the row of a field when the
   *  edge is part-way down a structure's rows, and otherwise the first byte
   *  drawn of the top row. */
  private topPlace(): Anchor {
    const bpr = this.bytesPerRow;
    const from = this.topRow * bpr;
    const heads = headingsByRow(this.heads, from, bpr, bpr)[0] ?? [];
    const pieces = rowPieces(heads, from, bpr, this.isCondensed, this.sizes, this.rowHeight, shutWithin(this.shut, from, from + bpr));
    let y = 0;
    for (const [j, hs] of pieces.heads.entries()) {
      for (const h of hs) {
        const px = headingHeight(h, this.sizes, this.rowHeight);
        const rows = y + fieldsTop(h, this.sizes, this.rowHeight);
        if (h.fields !== undefined && this.topPx >= rows && this.topPx < y + px) {
          const block = h.fields.plan.blocks[h.fields.block];
          const row = block === undefined ? undefined : h.fields.plan.rows[block.from + Math.floor((this.topPx - rows) / h.fields.rowPx)];
          if (row !== undefined) {
            const byte = row.shown?.from ?? row.at;
            return { byte, key: null, y: 0, bit: Math.max(byte * 8, Math.min(byte * 8 + 7, row.item.offsetBits)), row: { key: headKey(h.key), item: row.item.key } };
          }
        }
        y += px;
      }
      if (pieces.open[j] === true) y += this.rowHeight;
    }
    return { byte: this.nextDrawnByte(from), key: null, y: 0 };
  }

  /** The same from a draw, with the top of the view kept on what it is on. */
  private takeFields(): void {
    if (!this.learnFields()) return;
    const at = this.topPlace();
    const before = this.scrollY;
    const into = before - this.anchorY(at);
    this.rezone();
    this.putAt(this.anchorY(at) + into);
    // What counts from the top of the file moves by as much as the view did.
    const by = this.scrollY - before;
    this.shifted += by;
    if (this.dragging !== null) this.dragging.startPx += by;
  }

  // ----- structures shown as their heading line alone -----

  /**
   * Change the levels and draw once, with one place in the file kept at the
   * height on screen it is at now.
   *
   * `at` is that place, or null for a change that nothing on screen is to be
   * held for.
   */
  private changeLevels(at: Anchor | null, from: Held["from"], change: () => boolean): void {
    if (!change()) return;
    this.following = false;
    // The rows of a structure that has just been set to Fields, before the
    // heights are worked out from them.
    this.learnFields();
    this.rezone();
    if (at === null) this.render();
    else this.hold(at, from);
  }

  /** Move the structures to where an edit has put their bytes. False when they
   *  are all where they were. */
  private followEdit(): boolean {
    const was = this.runs;
    this.runs = this.doc.runs();
    if (this.runs.same(was)) return false;
    const step = new EditMap(was, this.runs);
    // A structure whose first byte was typed over is the same structure.
    for (const zones of [this.zones.parts, this.zones.inner])
      for (const z of zones) {
        const at = step.at(z.from);
        const id = at === null ? z.id : this.runs.idOf(at) * 2 + z.level;
        if (id === z.id) continue;
        if (this.levels.keeps(z)) this.levels.renamed(z, id);
        z.id = id;
      }
    this.rereadLater();
    if (step.still) return false;
    // From the headings as they were given each time, so that undoing a delete
    // brings back the heading it took away.
    this.allSections = movedHeadings(this.given, new EditMap(this.givenRuns, this.runs));
    this.sections = this.drawnSections();
    this.zones = this.zonesNow();
    return true;
  }

  /**
   * Read the records about to be drawn, for an archive with more of them than
   * the listing names.
   *
   * As far as two screens either way, counted in rows that are shown, so that a
   * scroll finds them here already and the rows it brings in have their full
   * height from the start. Finding them can bring more into reach, where they
   * are closed and take a line each, so it is asked until nothing new turns up.
   *
   * Not between an edit and the reading that follows it: the ones known then
   * are where the edit moved them, and new ones would not be.
   */
  private learnRecords(): void {
    if (!this.records.active || this.reread !== 0) return;
    for (let pass = 0; pass < 12 && this.readAround(); pass++) {
      this.takeRecords();
      if (this.records.waits) return;
    }
  }

  /** One round of that. True when there are new ones. */
  private readAround(): boolean {
    if (!this.records.active) return false;
    const bpr = this.bytesPerRow;
    const reach = 2 * this.visibleRows;
    const top = this.ledger.shownBefore(this.topRow);
    let found = false;
    let from = -1;
    let to = -1;
    // Row by row, since a closed structure in between is not to be read.
    for (let n = Math.max(0, top - reach); n <= top + this.visibleRows + reach; n++) {
      const row = this.ledger.rowAtShown(n);
      if (row !== to) {
        if (from >= 0) found = this.records.need(from * bpr, to * bpr) || found;
        if (this.records.waits) return found;
        from = row;
      }
      to = row + 1;
    }
    if (from >= 0 && !this.records.waits) found = this.records.need(from * bpr, to * bpr) || found;
    if (found) this.records.trim(this.topRow * bpr);
    return found;
  }

  /** Read the records around the cursor, before anything is made of which
   *  structures it is in. */
  private learnAtCursor(): void {
    if (this.records.active && this.reread === 0 && this.records.need(this.cursor, this.cursor + 1)) this.takeRecords();
  }

  /** Put the records read so far among the headings, with the rows on screen
   *  kept where they are. */
  private takeRecords(): void {
    const own = this.ledger.structuralOf(this.topRow);
    this.given = this.records.merged(movedHeadings(this.listed, new EditMap(this.listedRuns, this.runs)));
    this.givenRuns = this.runs;
    this.allSections = this.given;
    this.sections = this.drawnSections();
    this.zones = this.zonesNow();
    this.shifting(() => this.rebuildStructural());
    // A heading over the part of the top row that is above the edge.
    if (this.topPx > 0) this.topPx = Math.max(0, Math.min(this.ledger.heightOf(this.topRow) - 1, this.topPx + this.ledger.structuralOf(this.topRow) - own));
  }

  /** Do something that can change how tall the rows above the view are, and
   *  carry the change over to what counts from the top of the file. */
  private shifting(change: () => void): void {
    const row = this.topRow;
    const above = this.ledger.heightBefore(row);
    change();
    const by = this.ledger.heightBefore(row) - above;
    this.shifted += by;
    if (this.dragging !== null) this.dragging.startPx += by;
  }

  private rereadLater(): void {
    clearTimeout(this.reread);
    this.reread = window.setTimeout(() => this.rereadRecords(), REREAD_MS);
  }

  /** What was asked about the records of an archive, asked again once the
   *  reader has stopped editing. Until then their headings go where the bytes
   *  go and keep their colours. */
  private rereadRecords(): void {
    this.reread = 0;
    const closed = this.closedAtCursor();
    if (!this.records.adopt(movedHeadings(this.listed, new EditMap(this.listedRuns, this.runs)), true)) return this.rereadLater();
    this.partColors.forget();
    if (!this.records.active) return this.render();
    this.readAround();
    this.takeRecords();
    this.learnRecords();
    this.learnAtCursor();
    this.landChange(closed, null);
  }

  private zonesNow(): Zones {
    return new Zones(this.allSections, this.doc.lengthBytes, (byte) => this.runs.idOf(byte));
  }

  /** What the structure that does not draw the cursor's byte is known by, or
   *  null when the byte is drawn. */
  private closedAtCursor(): number | null {
    return this.isDrawn(this.cursor) ? null : (shutAt(this.shut, this.cursor)?.zone.id ?? null);
  }

  /** Work the rows out again after a change of level. */
  private rezone(): void {
    const was = this.shut;
    this.rebuildStructural();
    // A row that a structure shares with what is beside it is now drawn in
    // other pieces, so how tall it came out before says nothing.
    const now = new Set(this.shut.map((s) => s.zone));
    const same = new Set(was.map((s) => s.zone).filter((z) => now.has(z)));
    for (const s of [...was, ...this.shut]) {
      if (same.has(s.zone)) continue;
      this.ledger.unmeasure(Math.floor(s.from / this.bytesPerRow));
      if (s.to === Infinity) continue;
      this.ledger.unmeasure(Math.floor((s.to - 1) / this.bytesPerRow));
      this.ledger.unmeasure(Math.floor(s.to / this.bytesPerRow));
    }
  }

  /** The element an anchor is drawn as: the heading it names while that is on
   *  screen, the heading of the closed structure its byte is in, or the byte's
   *  own cell. */
  /** The row of a field an anchor is on, or null: the row it names when the
   *  structure still has it, and otherwise the row its byte is drawn on. */
  private spotOf(at: Anchor): ReturnType<HexView["fieldAt"]> {
    if (at.row !== undefined) {
      const key = at.row.key;
      const zone = this.zones.chainAt(at.byte).find((z) => z.head.key === key);
      const plan = zone === undefined ? null : this.drawnPlan(zone);
      if (zone !== undefined && plan !== null) {
        const item = at.row.item;
        const row = plan.rows.findIndex((r) => r.item.key === item);
        if (row >= 0) return this.fieldSpot(zone, plan, row);
      }
    }
    return this.fieldAt(at.bit ?? at.byte * 8);
  }

  private anchorEl(at: Anchor): HTMLElement | null {
    const row = Math.floor(at.byte / this.bytesPerRow);
    const own = at.key === null ? null : this.grid.headingOf(at.key, row);
    if (own !== null) return own;
    const spot = at.key === null ? this.spotOf(at) : null;
    if (spot !== null) {
      const drawn = this.fields.rowEl(this.rowsEl, { plan: spot.plan, block: spot.block, px: 0, rowPx: 0, stamp: 0 }, spot.row);
      return at.row === undefined && drawn !== null ? this.fields.bytesOf(drawn) : drawn;
    }
    const zone = shutAt(this.shut, at.byte)?.zone;
    if (zone !== undefined) return this.grid.headingOf(zone.head.key, Math.floor(headingByte(zone.head) / this.bytesPerRow));
    return this.grid.cellOf(at.byte, this.bytesPerRow) ?? null;
  }

  /** How far down the file an anchor is by the ledger, in pixels. Out by the
   *  chips of the pieces above it on its own row, which only a draw can say. */
  private anchorY(at: Anchor): number {
    const bpr = this.bytesPerRow;
    const zone = shutAt(this.shut, at.byte)?.zone;
    const headings = (row: number): HexHeading[] => headingsByRow(this.heads, row * bpr, bpr, bpr)[0] ?? [];
    let row = Math.floor(at.byte / bpr);
    let key = at.key !== null && headings(row).some((h) => h.key === at.key) ? at.key : null;
    // A byte on the row of a field is as far under the heading its row is
    // under as the rows before it are tall.
    const spot = key === null ? this.spotOf(at) : null;
    if (spot !== null) {
      key = spot.key;
      row = Math.floor(spot.at / bpr);
    } else if (key === null && zone !== undefined) {
      key = zone.head.key;
      row = Math.floor(headingByte(zone.head) / bpr);
    }
    const from = row * bpr;
    const pieces = rowPieces(headings(row), from, bpr, this.isCondensed, this.sizes, this.rowHeight, shutWithin(this.shut, from, from + bpr));
    let y = this.ledger.heightBefore(row);
    for (const [j, heads] of pieces.heads.entries()) {
      for (const h of heads) {
        if (h.key === key) {
          if (spot === null) return y;
          const block = spot.plan.blocks[spot.block] as FieldPlan["blocks"][number];
          return y + fieldsTop(h, this.sizes, this.rowHeight) + (spot.row - block.from) * this.fields.rowPx + (at.row === undefined ? this.fields.bytesTop : 0);
        }
        y += headingHeight(h, this.sizes, this.rowHeight);
      }
      const next = pieces.segs[j + 1];
      if (key === null && (next === undefined || at.byte < from + next)) return y;
      if (pieces.open[j] === true) y += this.rowHeight;
    }
    return y;
  }

  /** The anchor for a byte or a heading, at the height it is drawn at now. Null
   *  when it is not on screen. */
  private anchorOf(place: Place): Anchor | null {
    const at = { ...place, y: 0 };
    const el = this.anchorEl(at);
    if (el === null) return null;
    const r = el.getBoundingClientRect();
    const box = this.rowsEl.getBoundingClientRect();
    return r.height > 0 && r.bottom > box.top + this.band && r.top < box.bottom ? { ...at, y: r.top - box.top } : null;
  }

  /** Put the view at a pixel, without drawing it. Not clamped at the end of
   *  the file: closing a structure there can leave the rest of it too short to
   *  fill the screen, and what is held stays where it is rather than following
   *  the last row down. See `pastEnd`. */
  private putAt(y: number): void {
    const at = this.ledger.rowAtY(Math.max(0, Math.round(y)));
    this.topRow = at.row;
    this.topPx = at.offsetPx;
  }

  /**
   * Draw with a place in the file at a height on screen.
   *
   * The ledger places it first and the draw says where it really came out,
   * since how tall the rows above it are is only known once their chips have
   * been laid out. All of it is inside one event, so the browser paints once.
   *
   * The front of the file never comes down from the top edge, so with too
   * little above it the place ends up higher than asked for. What was asked for
   * is kept, and a change back puts it where it was.
   */
  private hold(at: Anchor, from: Held["from"]): void {
    if (this.el.hidden || !this.el.isConnected) return;
    this.dropWheel();
    this.holdingStill = true;
    try {
      this.putAt(this.anchorY(at) + this.band - at.y);
      this.fetch.askNow();
      this.render();
    } finally {
      this.holdingStill = false;
    }
    this.correct(at, from);
  }

  /** Move the view by however far an anchor was drawn from its height, until it
   *  is there or the front of the file is in the way, and remember it. */
  private correct(at: Anchor, from: Held["from"]): void {
    this.holdingStill = true;
    try {
      for (let pass = 0; pass < 6; pass++) {
        const el = this.anchorEl(at);
        const was = this.scrollY;
        if (el === null) this.putAt(this.anchorY(at) + this.band - at.y);
        else {
          const off = el.getBoundingClientRect().top - this.rowsEl.getBoundingClientRect().top - at.y;
          if (Math.abs(off) < 0.5) break;
          this.putAt(was + off);
        }
        if (this.scrollY === was) break;
        this.render();
      }
    } finally {
      this.holdingStill = false;
    }
    this.held = { ...at, from, topRow: this.topRow, topPx: this.topPx };
    this.cursorShown = null;
  }

  /** How far past the limit the view already is, which is where `hold` left it.
   *  A scroll from there goes on from there. */
  private pastEnd(y: number): number {
    const max = this.maxScrollY;
    const now = this.scrollY;
    return now > max && y !== Infinity ? Math.max(max, Math.min(now, y)) : max;
  }

  /** The cursor has arrived somewhere. The structures there show their bytes,
   *  and the ones it has left go back to their own level. Answers what is to
   *  stay in place through that, or null when nothing changed. */
  private landCursor(): Anchor | null {
    // While a selection is being dragged the rows under the pointer stay as
    // they are. The cursor lands when the button is let go.
    if (this.selDrag !== null || this.pressing || !this.levels.any) return null;
    const chain = this.zones.chainAt(this.cursor);
    const shut = [...chain].reverse().find((z) => this.levels.isShut(z));
    const at = this.anchorOf({ byte: this.cursor, key: shut?.head.key ?? null });
    if (!this.openAtCursor()) return null;
    if (at !== null) this.putAt(this.anchorY(at) + this.band - at.y);
    return at;
  }

  /** Open the structures the cursor is in, and close the ones it has left.
   *  False when that changes nothing, and while a drag is selecting. */
  private openAtCursor(): boolean {
    if (this.selDrag !== null || this.pressing || !this.levels.any) return false;
    if (!this.levels.visit(this.zones.chainAt(this.cursor), (z) => this.undrawnAt(z, this.cursor))) return false;
    this.rezone();
    return true;
  }

  /**
   * Whether a byte an edit is about to change is drawn.
   *
   * One in a closed structure is not: the reader can close the structure the
   * cursor is in, and Backspace changes the byte before the cursor. The cursor
   * goes to that byte, which opens the structure, and nothing is changed until
   * the key is pressed again.
   */
  private showsByte(byte: number): boolean {
    if (this.isDrawn(byte)) return true;
    this.setCursor(byte, byte === this.cursor ? { bit: this.bit, nibble: this.nibble } : {});
    this.say(HEXLANES.openedToEdit);
    return false;
  }

  /** The first byte at or after this one that has an address row. */
  private nextOpenByte(byte: number): number {
    return shutAt(this.shut, byte)?.past ?? byte;
  }

  /** The first byte at or after this one that is drawn, on an address row or
   *  on the row of a field. */
  private nextDrawnByte(byte: number): number {
    for (let at = byte; ; ) {
      const s = shutAt(this.shut, at);
      if (s === null) return at;
      if (s.listed && this.fieldAt(at * 8) !== null) return at;
      if (s.to === Infinity) return at;
      at = s.listed && at + 1 < s.to && at - byte < 4096 ? at + 1 : s.to;
    }
  }

  /** The cell a byte is drawn in, on an address row or on the row of a field. */
  private cellAt(byte: number): HTMLElement | undefined {
    return this.fieldAt(byte * 8 + (byte === this.cursor ? this.bit : 0)) !== null ? this.fields.cellOf(this.rowsEl, byte, this.cursorRowEl(byte)) : this.grid.cellOf(byte, this.bytesPerRow);
  }

  /** The row element of the field the cursor's bit is in, when the byte asked
   *  about is the cursor's: two fields that share a byte both draw it. */
  private cursorRowEl(byte: number): HTMLElement | null {
    if (byte !== this.cursor) return null;
    const spot = this.fieldAt(byte * 8 + this.bit);
    return spot === null ? null : this.fields.rowEl(this.rowsEl, { plan: spot.plan, block: spot.block, px: 0, rowPx: 0, stamp: 0 }, spot.row);
  }

  /** The rows on screen from the top one down: as many as the pool has elements
   *  for, leaving out the ones with no height. Past the end of the file they go
   *  on as rows with nothing in them. */
  private rowsOnScreen(): number[] {
    const out: number[] = [];
    for (let row = this.topRow; out.length < Math.max(this.visibleRows, this.grid.size); row++) {
      row = this.ledger.nextShown(row);
      out.push(row);
    }
    return out;
  }

  /**
   * Answer a press in the field column without moving the view.
   *
   * A press there picks what it names and puts the cursor on the bytes beside
   * it, which are on screen. Bringing the cursor's row wholly on screen, which
   * every other move does, would still nudge the view when that row is cut by
   * the top or bottom edge, and the second click of a double click would land
   * on whatever slid under the pointer instead. A chip that opens its bytes as
   * a document is opened by that double click.
   */
  private inPlace(pick: () => void): void {
    const was = this.holding;
    this.holding = true;
    try {
      pick();
    } finally {
      this.holding = was;
    }
  }

  /** Whether the field at a path counts its bits from the bottom of each byte,
   *  as a deflate code does. The cursor counts from the top, so its place on
   *  such a field is `fieldStart` of the field's own first bit. */
  private readonly lowBitFirst = (path: readonly number[]): boolean => {
    const n = this.doc.templateNode(path);
    return n.status === "ok" && n.node.lsb_first;
  };

  /** Pick the field a chip stands for, with the cursor on the bytes the chip is
   *  drawn beside. Held as one function for the life of the view, since every
   *  chip keeps it. */
  private readonly pickField = (path: readonly number[], bits: { readonly from: number; readonly to: number }, throughBit?: number, go?: boolean): void => {
    // A label naming the offset that placed a value goes to that offset, as a
    // heading goes to its part: the offset is usually somewhere else.
    if (go === true) {
      this.onPickField(path, throughBit, fieldStart(bits.from, this.lowBitFirst(path)));
      return;
    }
    const first = chipCursorBit(bits.from, bits.to, this.grid.firstByte * 8);
    const at = first === bits.from ? fieldStart(first, this.lowBitFirst(path)) : first;
    this.inPlace(() => this.onPickField(path, throughBit, at));
  };

  /** Pick the element a value cell stands for, and stand on its first bit,
   *  `bit` being that bit as the element counts.
   *
   *  The cursor as well as the selection, because a path does not always name
   *  one value: thirty-two weights of a packed block share the block's index,
   *  and which of them the inspector opens the block on is read from where the
   *  cursor is. For every other run the cell's first bit is the first bit of
   *  what the path names anyway, so this is where the reader clicked either
   *  way. Held as one function for the life of the view, since every block of
   *  cells keeps it.
   *
   *  The pick first and the cursor after it, in that order: picking a field
   *  sends the cursor to the front of what the path names, which for a packed
   *  block is the block's scale rather than the weight that was clicked. */
  private readonly pickValue = (path: readonly number[], bit: number): void => {
    this.inPlace(() => {
      this.onPickField(path);
      this.setBitCursor(fieldStart(bit, this.lowBitFirst(path)), { pane: "hex" });
    });
  };

  /** Go to the first byte of the part a heading names. Held as one function
   *  for the life of the view, since every heading line keeps it. */
  private readonly pressHeading = (h: HexHeading, by: PointerAt | null = null): void => {
    if (by !== null) this.el.focus({ preventScroll: true });
    this.setBitCursor(h.offsetBits, { pane: "hex" });
    // An empty path is the whole file, which is not what a heading over
    // a run of fields at its front is for.
    if (h.path.length > 0) this.onPickField(h.path);
  };

  /** Hide the bytes under a heading or show them, with the heading kept where
   *  it is on screen. A press with a pointer leaves the keys with the bytes, as
   *  a click anywhere else in the view does. */
  private readonly foldHeading = (h: HexHeading, by: PointerAt | null): void => {
    if (by !== null) this.el.focus({ preventScroll: true });
    const zone = this.zones.of(h);
    if (zone === null) return;
    this.changeLevels(this.anchorOf({ byte: headingByte(h), key: h.key }), by === null ? null : { ...by, spot: null }, () => this.levels.flip(zone));
  };

  /** Show the structure under a heading as one row per field, or as its bytes
   *  again, with the heading kept where it is on screen. */
  private readonly listHeading = (h: HexHeading, by: PointerAt | null): void => {
    if (by !== null) this.el.focus({ preventScroll: true });
    const zone = this.zones.of(h);
    if (zone === null) return;
    this.changeLevels(this.anchorOf({ byte: headingByte(h), key: h.key }), by === null ? null : { ...by, spot: null }, () => this.levels.list(zone));
  };

  /** Whether the file has any structures that can be hidden. */
  get hasStructures(): boolean {
    return !this.zones.empty;
  }

  /** Take the parts of the file to draw headings for. Headings above the
   *  cursor's row push it down, so it is brought back on screen if that
   *  pushed it off; a cursor that was already off screen is left there. */
  setSections(sections: readonly HexHeading[]): void {
    const shown = this.cursorInView();
    const closed = this.closedAtCursor();
    const at = this.levels.any ? this.anchorOf({ byte: this.cursor, key: null }) : null;
    this.listed = inOffsetOrder(sections);
    this.givenRuns = this.listedRuns = this.runs;
    const known = this.records.adopt(this.listed, this.reread !== 0 || this.levelsOf !== this.doc.template);
    clearTimeout(this.reread);
    this.reread = 0;
    if (!known) {
      this.records.clear();
      this.rereadLater();
    }
    this.readAround();
    this.given = this.allSections = this.records.merged(this.listed);
    this.sections = this.drawnSections();
    this.zones = this.zonesNow();
    // Another template reads other structures out of the same bytes.
    if (this.levelsOf !== this.doc.template) {
      this.levels.clear();
      this.fields.clear();
    }
    this.learnFields();
    this.levelsOf = this.doc.template;
    this.partColors.forget();
    if (this.el.classList.contains("has-lanes") === this.zones.empty) {
      // The lanes take room from the rows, so what fits beside the bytes is
      // worked out again.
      this.el.classList.toggle("has-lanes", !this.zones.empty);
      this.remeasure();
    } else this.shifting(() => this.rebuildStructural());
    // The measurements stand: what is kept is what a row's chips wrapped to,
    // over and above the headings it was reckoned to carry, and a heading
    // arriving or leaving changes the reckoning rather than the wrapping.
    //
    // A structure that has come to be around the cursor opens. One the reader
    // closed with the cursor in it stays closed.
    this.learnAtCursor();
    this.landChange(closed, at);
    if (shown) this.revealCursor();
  }

  /** Draw after the structures have changed under the cursor. `closed` is what
   *  `closedAtCursor` gave before, and `at` where the cursor was on screen. */
  private landChange(closed: number | null, at: Anchor | null): void {
    const now = this.closedAtCursor();
    if ((now === null || now !== closed) && this.openAtCursor() && at !== null) this.hold(at, null);
    else this.render();
  }

  /** The headings this reading of the view draws. A part with no bytes has
   *  only its values to show, and with the field column off no field's value
   *  is shown. */
  private drawnSections(): readonly HexHeading[] {
    if (!this.allSections.some((h) => h.computed !== undefined)) return this.allSections;
    if (!this.showsFields) return this.allSections.filter((h) => h.computed === undefined);
    const maxLines = this.isCondensed ? CHIP_LINES : Infinity;
    const measure = this.chipFonts ?? GUESS_TEXT;
    return this.allSections.map((h) => layComputed(h, this.headWidth, maxLines, measure));
  }

  /**
   * Whether a row of `n` bytes, its address, hex and text, fits across the
   * view without being cut off at the right. Worked out from the row drawn at
   * the top, at the width it is drawn now; null before there is one.
   */
  fitsBytesPerRow(n: number): boolean | null {
    const line = this.grid.byteLine();
    const addr = line?.querySelector<HTMLElement>(".hv-addr");
    const cells = line?.querySelector<HTMLElement>(".hv-hex, .hv-bits");
    if (line == null || addr == null || cells == null) return null;
    const text = this.showsText ? line.querySelector<HTMLElement>(".hv-ascii") : null;
    const pitch = cells.firstElementChild?.getBoundingClientRect().width ?? 0;
    const charW = text?.firstElementChild?.getBoundingClientRect().width ?? 0;
    if (pitch === 0) return null;
    const left = addr.getBoundingClientRect().left;
    const right = (text ?? cells).getBoundingClientRect().right;
    const need = right - left + (n - this.bytesPerRow) * (pitch + charW);
    const body = this.rowsEl.getBoundingClientRect();
    return need <= body.right - left + 0.5;
  }

  /**
   * How wide the whole view has to be for `n` bytes to fit on a row with the
   * text column: what `fitsBytesPerRow` compares, plus what the view keeps
   * either side of its rows. Null until a row has been drawn. The decoded
   * pane takes no more room than leaves the view this much.
   */
  widthFor(n: number): number | null {
    const line = this.grid.byteLine();
    const addr = line?.querySelector<HTMLElement>(".hv-addr");
    const cells = line?.querySelector<HTMLElement>(".hv-hex, .hv-bits");
    if (line == null || addr == null || cells == null) return null;
    const text = this.showsText ? line.querySelector<HTMLElement>(".hv-ascii") : null;
    const pitch = cells.firstElementChild?.getBoundingClientRect().width ?? 0;
    const charW = text?.firstElementChild?.getBoundingClientRect().width ?? 0;
    if (pitch === 0) return null;
    const left = addr.getBoundingClientRect().left;
    const right = (text ?? cells).getBoundingClientRect().right;
    const need = right - left + (n - this.bytesPerRow) * (pitch + charW);
    const own = this.el.getBoundingClientRect();
    const body = this.rowsEl.getBoundingClientRect();
    // Two pixels over: measured from rows of eight, sixteen come out a pixel
    // narrower than they are drawn.
    return Math.ceil(left - own.left + need + (own.right - body.right)) + 2;
  }

  setBytesPerRow(n: number): void {
    this.bytesPerRow = n;
    this.remeasure();
    this.showCursor();
  }

  /** Whether the field column is drawn at all. */
  private get showsFields(): boolean {
    return this.rightColumn !== "text";
  }
  /** Whether the bytes' text is drawn. */
  private get showsText(): boolean {
    return this.rightColumn === "text" || this.rightColumn.startsWith("both");
  }
  /** Whether a row's chips are capped and the rest counted. */
  private get isCondensed(): boolean {
    return this.rightColumn.endsWith("-condensed");
  }

  /**
   * Throw away every size the browser answered, and ask again.
   *
   * `keepHeights` is for the one caller that knows a row cannot have come out
   * a different height: a box that is the same width as it was. What a row
   * holds wraps to the width of the field column and to nothing else, so a box
   * that only grew or shrank downwards leaves every measured height standing.
   * Every other caller has changed what a row is made of.
   */
  private remeasure(keepHeights = false): void {
    this.metrics = null;
    this.fit = null;
    // What is on screen after a change of shape is for the caller to say.
    this.held = null;
    if (!keepHeights) {
      // Every measured height was taken at the old shape, so none of them stand.
      this.ledger.clearMeasured();
      // Where the chips go is decided from a measurement that has just been
      // thrown away, so it is decided again.
      this.arrangement = "unknown";
    }
    this.fitRows();
  }

  /** Draw again for a change of the base addresses are written in: the
   *  address column's width, its digits and the chips' offset values. */
  redrawAddresses(): void {
    // A chip's tooltip writes addresses too, and a row is not filled again
    // while its chips say the same thing.
    this.forgetOrigins();
    this.grid.forgetNotes();
    this.remeasure();
    this.render();
  }

  setRightColumn(c: RightColumn): void {
    this.rightColumn = c;
    this.sections = this.drawnSections();
    this.fetch.forgetCells();
    // The text column is where the "ascii" pane lives; without it the cursor
    // has nowhere to be but the bytes.
    if (!this.showsText && this.pane === "ascii") this.pane = "hex";
    this.fetch.forgetSpans();
    // Rows are taller while the field column is shown, so the number of rows
    // that fit has to be worked out again.
    this.el.classList.toggle("has-notes", this.showsFields);
    this.el.classList.toggle("is-condensed", this.isCondensed);
    this.remeasure();
    this.showCursor();
  }

  /**
   * Draw again for a box that is a different size: a window resize, a panel
   * opening, the view coming back on screen.
   *
   * **The place in the file is a byte, not a pixel.** `topPx` is how far into
   * the top row the top edge falls, and a row is only as tall as the chips
   * beside it wrapped to; a narrower column wraps them onto more lines and the
   * same row comes out taller. So the same `topPx` is a different set of bytes
   * after a resize than before it, and the taller the row the further it is
   * out: the row `hdf4/tvattr.hdf` opens with is 214px at one width and 172px
   * at another, and 100px into it is the middle of a heading in one and the
   * middle of a line of bytes in the other. The row the reader was on is what
   * they were reading, so it is put whole against the top edge instead, which
   * is where a reload would have put it.
   *
   * Only when that row really did come out a different height. A box that is
   * the same width leaves every row exactly as it was, and nothing moves.
   *
   * **The cursor is on screen afterwards if it was before, or if it has moved
   * since the rows were last drawn.** A key edits the byte at the cursor, and
   * this is the one place every way back to the view comes through, before it
   * is given the keyboard. A cursor the reader scrolled away from and has not
   * moved since is left there.
   *
   * A hidden view has no box, and what was measured in the last one is kept
   * for when it is shown again: it is the same box more often than not, and
   * then the view is exactly where it was.
   */
  relayout(): void {
    // Read in the same forced layout `fitRows` pays for a moment later. The
    // rows are laid out across this box, so it is the width that says whether
    // anything a row holds could have wrapped differently.
    const width = this.rowsEl.clientWidth;
    this.away = width === 0;
    if (this.away) return;
    const wanted = this.cursorSeen || this.cursorDrawn !== this.cursorState.bitOffset;
    this.following = false;
    const sameWidth = width === this.boxWidth;
    this.boxWidth = width;
    const anchor = Math.min(this.topRow, Math.max(0, this.totalRows - 1));
    const was = this.ledger.heightOf(anchor);
    // With the top edge in the rows of a structure's fields, the row of the
    // ledger can be thousands of pixels tall, and its top is nowhere near what
    // the reader was on. The row of the field is kept instead.
    // As the last draw found it: the ledger does not know how far down its
    // row the rows of fields start when chips are drawn above them.
    const field = this.levels.any ? this.topField : null;
    this.remeasure(sameWidth);
    this.topRow = anchor;
    this.render();
    // The draw above measured the rows on screen, so this is the height the
    // browser really gave the row, not the one it was reckoned to have. Not
    // while a finger is on the view: a resize mid-drag is the window manager's
    // doing and the drag is the reader's.
    if (field !== null && this.dragging === null && this.selDrag === null) {
      // By the row as it is drawn, since the ledger is out by whatever is
      // above the rows on the same row of the ledger.
      this.hold(field, null);
      this.held = null;
    } else if ((this.topPx > 0 || this.topRow !== anchor) && this.dragging === null && this.selDrag === null && this.ledger.heightOf(anchor) !== was) {
      this.topRow = anchor;
      this.topPx = 0;
      this.render();
    }
    // Then pull the view back if it now sits past the end of the file. Only
    // where the last row is on screen to say so: everywhere else the total is
    // an estimate, short by whatever the rows it has never measured really
    // carry, and clamping by it would jog the view while the reader is only
    // resizing the window.
    if (this.drawnToEnd() && this.scrollY > this.maxScrollY) this.scrollToY(this.maxScrollY);
    // A finger on the view, or the glide it leaves behind, is the reader
    // scrolling, and a phone changes the size of the page meanwhile.
    if (!wanted || this.dragging !== null || this.selDrag !== null || this.glide !== null) return;
    // Chips that arrive after this are kept from pushing it off again.
    this.following = true;
    if (!this.cursorInView()) this.showCursor();
  }

  /**
   * Match the number of rows to the space there is for them.
   *
   * The row height is the stylesheet's `min-height` for a row rather than a
   * row's measured box: rows grow to hold their chips and headings, and one
   * row measured at three lines tall would leave the view showing a third of
   * the file it could. The count of rows is how many of that height fit; the
   * rows that grow push the last ones off the bottom, where they are clipped.
   *
   * Called on every render, but it only measures once per layout: both reads
   * force the browser to lay the view out again, and a redraw has just written
   * to every row, so the answer costs a full layout every time it is asked for.
   * Nothing a draw does changes it — only a resize, a change of shape, or the
   * first pass where the rows do not exist yet, and all of those come through
   * `relayout`, which drops the cache. A measurement taken before there was a
   * row to measure is not kept, so the real height is picked up on the pass
   * after the rows are made.
   */
  private fitRows(): void {
    const band = this.showsFields ? this.sizes.chipLine + 2 : 0;
    if (band !== this.band) {
      this.band = band;
      this.fit = null;
      this.rowsEl.classList.toggle("has-pin-band", band > 0);
    }
    if (this.fit !== null) {
      this.grid.ensure(this.visibleRows, this.dragging === null);
      return;
    }
    const probe = this.grid.plainRow();
    const h = probe === undefined ? 0 : parseFloat(getComputedStyle(probe).minHeight);
    if (h > 0) this.rowHeight = h;
    const style = getComputedStyle(this.el);
    const px = (name: string, fallback: number): number => {
      const v = parseFloat(style.getPropertyValue(name));
      return v > 0 ? v : fallback;
    };
    this.sizes = {
      heading: [px("--hv-heading", 36), px("--hv-subheading", 26)],
      headingFirst: [px("--hv-heading-first", 26), px("--hv-subheading-first", 25)],
      chipLine: px("--hv-chip-line", 22),
      valLine: px("--hv-val-line", 18),
    };
    this.viewH = Math.max(0, this.rowsEl.clientHeight - this.band);
    // One more than fills the space: the top row is usually cut off by the
    // scroll position, and without the spare there would be a strip of nothing
    // at the bottom for however much of it is above the edge.
    const fit = Math.max(1, Math.ceil(this.viewH / this.rowHeight) + 1);
    if (fit !== this.visibleRows) {
      this.visibleRows = fit;
      this.topRow = Math.min(this.topRow, Math.max(0, this.totalRows - 1));
    }
    // The heading sizes and the base height have just been read, and both are
    // what a row's known height is built from. So are the lines the chips
    // under a heading wrap to at the view's width, which is read here rather
    // than off a heading, since no heading with chips may be on screen.
    this.headWidth = this.grid.computedWidth();
    this.sections = this.drawnSections();
    this.rebuildStructural();
    if (probe !== undefined) this.fit = { rowHeight: this.rowHeight, visibleRows: fit };
    // Unconditional: on the first pass there are no row elements yet, however
    // many of them fit. Not the shrinking half of it, though, while a finger
    // is on a row: see `ensure`.
    this.grid.ensure(this.visibleRows, this.dragging === null);
  }

  // ----- cursor & scrolling -----

  get cursorState(): CursorState {
    return {
      offset: this.cursor,
      bitOffset: this.cursor * 8 + this.bit,
      pane: this.pane,
      insertMode: this.insertMode,
      mode: this.mode,
    };
  }

  /**
   * Draw the text column in these characters instead.
   *
   * Nothing is remeasured: a cell is one character wide whatever is in it, so
   * no row changes height and the place in the file is untouched.
   *
   * `name` is the set as the chooser shows it, not as the core spells it: it
   * is only ever put in a sentence, and "DOS screen (CP437) isn't..." is the
   * sentence, not the core's longer name for the same rule.
   */
  setGlyphs(glyphs: GlyphSet, name: string): void {
    this.glyphs = glyphs;
    this.glyphsName = name;
    this.render();
  }

  setMode(mode: ViewMode): void {
    this.mode = mode;
    this.nibble = 0;
    // Eight digits a byte instead of two: the bytes take three times the room
    // and what is left for the fields has to be measured again.
    this.remeasure();
    this.showCursor();
    this.onCursorChange(this.cursorState);
  }

  /** The selected bits, or null when nothing is selected. Byte-aligned unless
   *  the selection was made over the bits in binary mode. */
  get selectionRange(): BitRange | null {
    if (this.selAnchor === null || this.selAnchor === this.selFocus) return null;
    return {
      startBit: Math.min(this.selAnchor, this.selFocus),
      endBit: Math.max(this.selAnchor, this.selFocus),
    };
  }

  /**
   * Select a run of bits and put the cursor at its start, for the views that
   * pick out a stretch of the file rather than a place in it. An empty run
   * clears the selection, so one call covers both.
   */
  selectRange(startBit: number, endBit: number, cursorBit?: number): void {
    // The cursor lands at the front of the run unless the caller says
    // otherwise. A selection dragged out in the text view has its caret at the
    // end it is being dragged from, and moving it to the front would collapse
    // the selection the next time it grew.
    this.setBitCursor(cursorBit ?? startBit, { select: "keep" });
    this.setSelection(endBit > startBit ? startBit : null, endBit);
    this.render();
  }

  /** Drop the selection and leave the cursor where it is. */
  clearSelection(): void {
    if (this.selAnchor === null) return;
    this.setSelection(null, 0);
    this.render();
  }

  /** The one place selection state is written, so the callback fires once per
   *  real change rather than once per key handler that touched it. */
  private setSelection(anchor: number | null, focus: number): void {
    const was = this.selectionRange;
    // Clamped here rather than at each caller: a drag into the blank cells
    // right of the last byte, or into a row below the end of a short file,
    // lands past the end, and the core panics on a delete that runs past it.
    const cap = (b: number): number => Math.max(0, Math.min(this.doc.lengthBits, b));
    this.selAnchor = anchor === null ? null : cap(anchor);
    this.selFocus = cap(focus);
    const now = this.selectionRange;
    if (was?.startBit !== now?.startBit || was?.endBit !== now?.endBit) this.onSelectionChange(now);
  }

  /** Called with the cursor already moved, so an anchor extends to where it
   *  now is. */
  private applySelect(s: Select | undefined): void {
    if (s === "keep") return;
    if (s === undefined || s === "clear") return void this.setSelection(null, 0);
    this.setSelection(s.anchor, this.cursorState.bitOffset);
  }

  /**
   * Finish a cursor move: bring it on screen, tell the rest of the app, and
   * draw the rows once at the end.
   *
   * Telling the app comes first because it answers. The field the cursor
   * landed in comes back as a highlight, panels ask to be laid out again, and
   * every one of those asks for a redraw; drawing before the answers arrive
   * draws a screenful nobody sees, since the browser paints once when the
   * event is over either way.
   */
  private settle(): void {
    this.cursorBehind = false;
    this.learnAtCursor();
    let at = this.landCursor();
    if (!this.holding) {
      const was = this.scrollY;
      this.scrollCursorIntoView();
      if (this.scrollY !== was) at = null;
    }
    this.held = null;
    this.settling = true;
    try {
      this.onCursorChange(this.cursorState);
    } finally {
      this.settling = false;
    }
    this.following = !this.holding;
    if (at === null) this.render();
    else this.hold(at, null);
    if (!this.holding) this.revealCursor();
  }

  /** Draw with the cursor on screen, for a change that moved nothing but may
   *  have changed what fits. */
  private showCursor(): void {
    this.scrollCursorIntoView();
    this.render();
    this.revealCursor();
  }

  /**
   * Bring the cursor's cell onto the screen by where it was drawn, not by its
   * row number. Rows are not all one height, so a row inside the count that
   * fits can still sit below the bottom edge. The view moves down by the rows
   * the shortfall is worth and looks again.
   *
   * Not during a drag that is selecting: that scrolls at its own pace, and a
   * second hand on the view would double it.
   */
  private revealCursor(): void {
    if (this.selDrag !== null || this.revealing) return;
    this.revealing = true;
    try {
      const bpr = this.bytesPerRow;
      const cursorRow = Math.floor(this.cursor / bpr);
      for (let pass = 0; pass < 6; pass++) {
        // A cursor in a closed structure has no cell to bring on screen.
        const listed = this.fieldAt(this.cursor * 8 + this.bit) !== null;
        if (!listed && shutAt(this.shut, this.cursor) !== null) return;
        // Above the top edge after the rows over it changed height: placed
        // by the ledger again, which the draw just made has measured.
        const above = !listed && cursorRow < this.topRow;
        const cell = above ? undefined : this.cellAt(this.cursor);
        const was = this.scrollY;
        if (cell === undefined) {
          // Past the last row element: the rows above it came out taller than
          // the count of elements allowed for. The draw just made measured
          // them, so placing the row by the ledger again lands nearer, and
          // the next pass finishes the job from the cell.
          this.scrollCursorIntoView();
          this.render();
        } else {
          const c = cell.getBoundingClientRect();
          const box = this.rowsEl.getBoundingClientRect();
          const deficit = c.bottom - box.bottom;
          // The row of a field can also be above the top edge, part-way down a
          // block of rows that starts there.
          const over = listed ? box.top + this.band - c.top : 0;
          if (deficit <= 0.5 && over <= 0.5) return;
          this.scrollToY(deficit > 0.5 ? was + deficit : was - over);
        }
        if (this.scrollY === was) return;
      }
    } finally {
      this.revealing = false;
    }
  }

  /** Whether the cursor's whole cell is inside the box the rows are clipped
   *  to, as last drawn. */
  private cursorInView(): boolean {
    const bpr = this.bytesPerRow;
    const cursorRow = Math.floor(this.cursor / bpr);
    const listed = this.fieldAt(this.cursor * 8 + this.bit) !== null;
    if (!listed && cursorRow < this.topRow) return false;
    const cell = this.cellAt(this.cursor);
    if (cell === undefined) return false;
    const c = cell.getBoundingClientRect();
    const box = this.rowsEl.getBoundingClientRect();
    return c.height > 0 && c.top >= box.top + this.band - 0.5 && c.bottom <= box.bottom + 0.5;
  }

  /** How far a page key moves, in pixels: everything on screen but nothing
   *  that is not, which for one screenful is the screen itself. */
  private pageStep(): number {
    return Math.max(this.rowHeight, this.viewH);
  }

  /** Scroll down a screenful. Returns how many rows the cursor should move, so
   *  it keeps its place on screen. */
  private pageDown(): number {
    const from = this.ledger.shownBefore(this.topRow);
    this.scrollToY(this.scrollY + this.pageStep());
    const moved = this.ledger.shownBefore(this.topRow) - from;
    return moved > 0 ? moved : Math.max(1, Math.floor(this.viewH / this.rowHeight));
  }

  /** Scroll up a screenful. Returns how many rows the cursor should move. */
  private pageUp(): number {
    const from = this.ledger.shownBefore(this.topRow);
    this.scrollToY(this.scrollY - this.pageStep());
    const moved = from - this.ledger.shownBefore(this.topRow);
    return moved > 0 ? moved : Math.max(1, Math.floor(this.viewH / this.rowHeight));
  }

  /** Where the cursor is after moving by this many rows on screen, in the same
   *  column. A closed structure in between counts as the row its heading is on,
   *  not as the rows its bytes would take. */
  private cursorBy(rows: number): { byte: number; bit?: number } {
    const bpr = this.bytesPerRow;
    if (!this.ledger.hidesRows) return { byte: this.cursor + rows * bpr };
    // With a structure drawn as its fields, one row of the ledger can be many
    // rows on screen, so the rows are stepped through one at a time.
    if (this.shut.some((s) => s.listed)) {
      let at: { byte: number; bit: number } = { byte: this.cursor, bit: this.bit };
      const way = rows > 0 ? 1 : -1;
      // As many rows as a screen holds. `rows` counts rows of the ledger the
      // view scrolled by, which is one for all the rows of a structure.
      for (let i = Math.max(1, Math.floor(this.viewH / this.rowHeight)); i > 0; i--) {
        const next = this.rowStepFrom(at, way, true);
        if (next.byte === at.byte && next.bit === at.bit) break;
        at = next;
        if (at.byte <= 0 || at.byte >= this.doc.lengthBytes) break;
      }
      return at;
    }
    const at = this.ledger.shownBefore(Math.floor(this.cursor / bpr)) + rows;
    return { byte: this.ledger.rowAtShown(Math.max(0, at)) * bpr + (this.cursor % bpr) };
  }

  /** The row of a field that the cursor's byte is drawn on, or null. */
  private fieldRowAt(byte: number): FieldRow | null {
    const spot = this.fieldAt(byte * 8 + (byte === this.cursor ? this.bit : 0));
    return spot === null ? null : (spot.plan.rows[spot.row] ?? null);
  }

  /**
   * Where the cursor is one row up or down.
   *
   * On address rows that is a row's worth of bytes. On the rows of a
   * structure's fields it is the row above or below, as far along it as the
   * cursor is along this one. A step from address rows that would land in or
   * beyond such rows stops at the nearest of them, so no row is stepped over.
   */
  private rowStep(way: 1 | -1): { byte: number; bit?: number } {
    return this.rowStepFrom({ byte: this.cursor, bit: this.bit }, way, false);
  }

  /** That, from any place. `overShut` steps over a structure drawn as its
   *  heading alone, as a page key does. An arrow key goes into it, and it
   *  opens. The bit says which row, where two fields share a byte. */
  private rowStepFrom(from: { byte: number; bit: number }, way: 1 | -1, overShut: boolean): { byte: number; bit: number } {
    const bpr = this.bytesPerRow;
    const spot = this.fieldAt(from.byte * 8 + from.bit);
    if (spot !== null) {
      const shown = (spot.plan.rows[spot.row] as FieldRow).shown as Stretch;
      const next = spot.plan.rowBeside(spot.row, way);
      if (next >= 0) {
        const row = spot.plan.rows[next] as FieldRow;
        const to = row.shown as Stretch;
        const byte = Math.min(to.to - 1, to.from + (from.byte - shown.from));
        // Two bit fields can be drawn with the same byte. The first bit of
        // the field in that byte is the one only its row has.
        return { byte, bit: Math.max(0, Math.min(7, row.item.offsetBits - byte * 8)) };
      }
      // Off the end of a block of rows: the address rows after it, or
      // whatever is beside the structure.
      const s = shutAt(this.shut, from.byte) as Shut;
      return { byte: way > 0 ? Math.min(this.doc.lengthBytes, s.to) : Math.max(0, s.from - 1), bit: 0 };
    }
    let to = from.byte + way * bpr;
    if (overShut) {
      const at = this.ledger.shownBefore(Math.floor(from.byte / bpr)) + way;
      to = this.ledger.rowAtShown(Math.max(0, at)) * bpr + (from.byte % bpr);
    }
    const [lo, hi] = way > 0 ? [from.byte + 1, to + 1] : [to, from.byte];
    const listed = shutWithin(this.shut, Math.max(0, lo), Math.max(0, hi)).filter((s) => s.listed);
    const s = way > 0 ? listed[0] : listed.at(-1);
    if (s === undefined) return { byte: to, bit: 0 };
    const plan = this.planFor(s.zone);
    if (plan === null) return { byte: to, bit: 0 };
    if (way > 0) return { byte: this.nextDrawnByte(Math.max(s.from, lo)), bit: 0 };
    // Up into the rows: the last of them that shows bytes before the place.
    for (let byte = Math.min(from.byte, s.to === Infinity ? this.doc.lengthBytes : s.to) - 1; byte >= s.from && byte >= from.byte - 4096; byte--) {
      for (let bit = 7; bit >= 0; bit--) {
        const row = plan.rowAt(byte * 8 + bit);
        if (row < 0) continue;
        const r = plan.rows[row] as FieldRow;
        const first = (r.shown as Stretch).from;
        return { byte: first, bit: Math.max(0, Math.min(7, r.item.offsetBits - first * 8)) };
      }
    }
    return { byte: to, bit: 0 };
  }

  /** Put the cursor where a step by rows ends. */
  private setCursorAt(at: { byte: number; bit?: number }, select: Select | undefined): void {
    this.setCursor(at.byte, { ...(at.bit ? { bit: at.bit } : {}), ...(select === undefined ? {} : { select }) });
  }

  /** Move the cursor to an absolute bit. Bit 0 is the top bit of byte 0. */
  setBitCursor(bitOffset: number, opts: { pane?: Pane; select?: Select } = {}): void {
    if (opts.pane) this.pane = opts.pane;
    const at = Math.max(0, Math.min(this.doc.lengthBits, Math.floor(bitOffset)));
    this.cursor = Math.floor(at / 8);
    this.bit = at % 8;
    this.nibble = 0;
    this.applySelect(opts.select);
    this.settle();
  }

  setCursor(offset: number, opts: { pane?: Pane; nibble?: 0 | 1; bit?: number; select?: Select } = {}): void {
    const max = this.doc.lengthBytes; // one past the end is a valid insert position
    this.cursor = Math.max(0, Math.min(max, Math.floor(offset)));
    this.nibble = opts.nibble ?? 0;
    this.bit = Math.max(0, Math.min(7, opts.bit ?? 0));
    if (opts.pane) this.pane = opts.pane;
    this.applySelect(opts.select);
    this.settle();
  }

  /** A message about something the user just asked for, which goes away on its
   *  own. */
  private say(text: string): void {
    this.notice.textContent = text;
    this.notice.hidden = false;
    clearTimeout(this.noticeTimer);
    this.noticeTimer = window.setTimeout(() => {
      this.notice.hidden = true;
    }, NOTICE_MS);
  }

  /** Called when the user dismisses the field highlight with Escape. */
  onHighlightClear: () => void = () => {};

  /** One run, several, or nothing. Runs may be in any order and need not
   *  touch. */
  /**
   * Mark the stretch that answers the other tab's cursor, or clear it.
   *
   * Only one, because there is one cursor over there. `onLinkedPick` fires when
   * the reader clicks it.
   */
  setLinkedRange(startBit: number | null, endBit = 0): void {
    const next = startBit === null ? null : { startBit, endBit };
    const same =
      (next === null && this.linked === null) ||
      (next !== null &&
        this.linked !== null &&
        next.startBit === this.linked.startBit &&
        next.endBit === this.linked.endBit);
    if (same) return;
    this.linked = next;
    this.render();
  }

  /** The stretch the other tab is looking at, or null. */
  get linkedRange(): BitRange | null {
    return this.linked;
  }

  /** The linked mark was clicked: the reader is asking to follow it. */
  onLinkedPick: (startBit: number, endBit: number) => void = () => {};

  setHighlight(range: BitRange | readonly BitRange[] | null): void {
    this.highlight = range === null ? [] : Array.isArray(range) ? range : [range as BitRange];
    this.render();
  }

  /** Put a row at the top of the view, its first pixel against the top edge. */
  scrollTo(row: number): void {
    this.following = false;
    this.scrollToY(this.ledger.heightBefore(Math.max(0, Math.floor(row))));
  }

  /**
   * Put the view at a pixel and draw it there.
   *
   * Rounded, because a row drawn at half a pixel is a row of blurred text. The
   * clamp is by the total the ledger holds, which is an estimate for the rows
   * that have never been drawn; near the end of the file drawing it is what
   * corrects the estimate, so a scroll that landed there asks once more.
   */
  private scrollToY(y: number): void {
    // Anything but a reveal is the reader moving the view themselves.
    if (!this.revealing) this.following = false;
    for (let pass = 0; pass < 3; pass++) {
      const want = Math.round(Math.max(0, Math.min(this.pastEnd(y), y)));
      const shifted = this.shifted;
      const at = this.ledger.rowAtY(want);
      if (pass > 0 && at.row === this.topRow && at.offsetPx === this.topPx) break;
      this.topRow = at.row;
      this.topPx = at.offsetPx;
      this.render();
      y += this.shifted - shifted;
      // Away from the end the total does not move enough to be worth a second
      // draw, and asking again on every wheel tick would double the cost of
      // scrolling.
      if (!this.drawnToEnd()) break;
    }
  }

  /** Whether the last row of the file has an element on screen to draw it. */
  private drawnToEnd(): boolean {
    return this.ledger.shownBefore(this.topRow) + this.grid.rows.length > this.ledger.shownBefore(this.ledger.lastShown());
  }

  private scrollCursorIntoView(): void {
    // A hidden view has no height to bring it into. `relayout` does it when
    // the view is shown.
    if (this.away || this.el.hidden) return;
    // On the row of a field, by where that row is under its heading.
    if (this.fieldAt(this.cursor * 8 + this.bit) !== null) {
      const top = this.anchorY({ byte: this.cursor, bit: this.cursor * 8 + this.bit, key: null, y: 0 }) - this.fields.bytesTop;
      const bottom = top + this.fields.rowPx;
      const y = this.scrollY;
      if (top < y) this.putAt(top);
      else if (bottom > y + this.viewH) this.putAt(Math.max(0, Math.min(top, bottom - this.viewH)));
      return;
    }
    const row = Math.floor(this.cursor / this.bytesPerRow);
    const top = this.ledger.heightBefore(row);
    const bottom = top + this.ledger.heightOf(row);
    const y = this.scrollY;
    // Above the top edge — which includes a cursor in the row the edge cuts
    // through, so a step up onto it brings the whole row down.
    if (top < y) {
      this.topRow = row;
      this.topPx = 0;
      return;
    }
    if (bottom <= y + this.viewH) return;
    // Below it: bring the row's foot up to the bottom edge, but never past the
    // row's own head. A row is as tall as the headings that start on it, and
    // the first row of a file can carry five of them; stood on its foot, a row
    // taller than the view has its head, the headings and its first bytes,
    // pushed off the top. The same clamp answers a cursor moved while the view
    // was hidden, when the height it would be stood in is nothing at all: the
    // row goes to the top instead of off it.
    const at = this.ledger.rowAtY(Math.round(Math.max(0, Math.min(this.maxScrollY, top, bottom - this.viewH))));
    this.topRow = at.row;
    this.topPx = at.offsetPx;
  }

  /**
   * Move the view by a wheel's travel, at most once a frame.
   *
   * A mouse with a notched wheel reports once a notch, but a trackpad and a
   * free-spinning wheel report several times a frame, and drawing for each of
   * them spends the frame's budget several times over on screenfuls nobody
   * sees. The first report of a frame is drawn at once, so a single notch is
   * as immediate as it ever was; the rest are added up and drawn on the next
   * frame, which is the soonest the screen could have shown them anyway.
   */
  private onWheel(e: WheelEvent): void {
    e.preventDefault();
    this.stopGlide();
    this.following = false;
    // A file with no headings has no structures, and Ctrl changes nothing.
    if (!this.zones.empty && (e.ctrlKey || e.metaKey || this.spotFor(e.clientX, e.clientY) !== null)) {
      const way = this.notches.turn(e.deltaMode === WheelEvent.DOM_DELTA_PIXEL ? e.deltaY : Math.sign(e.deltaY) * NOTCH_PX, e.timeStamp);
      if (way !== 0) this.zoomAt(e.clientX, e.clientY, way);
      return;
    }
    this.wheelPx +=
      e.deltaMode === WheelEvent.DOM_DELTA_LINE
        ? e.deltaY * this.rowHeight
        : e.deltaMode === WheelEvent.DOM_DELTA_PAGE
          ? e.deltaY * this.viewH
          : e.deltaY;
    if (this.wheelFrame !== null) return;
    this.spendWheel();
    this.bookWheel();
  }

  /** Whether a pointer is where it was for the last change of level. What it
   *  is over then is still what that change was for, even when that has since
   *  been drawn somewhere else. */
  private stayed(x: number, y: number): Held | null {
    const from = this.held?.from ?? null;
    return from !== null && Math.abs(from.x - x) <= 4 && Math.abs(from.y - y) <= 4 ? this.held : null;
  }

  /** The lane a pointer is on, or was on when it last changed a level. */
  private spotFor(x: number, y: number): LaneSpot | null {
    const held = this.stayed(x, y);
    return held !== null ? (held.from?.spot ?? null) : this.lanes.spotAt(x, y);
  }

  /** The part of the file at a height on screen: the byte under the pointer
   *  if it is on one, and otherwise the heading there or the first byte of the
   *  line there. */
  private placeAt(x: number, y: number): Place | null {
    const el = document.elementFromPoint(x, y);
    if (!(el instanceof Element) || !this.rowsEl.contains(el)) return null;
    const press = this.fields.pressAt(el);
    if (press !== null) {
      // The row of a field: the byte under the pointer if it is on one, and
      // the row itself otherwise. Two fields can share a byte, so the bit says
      // which row.
      const cell = el.closest<HTMLElement>("[data-off]");
      const byte = cell !== null ? Number(cell.dataset["off"]) : press.row.at;
      const at = { byte, key: null, bit: Math.max(byte * 8, Math.min(byte * 8 + 7, press.row.item.offsetBits)) };
      return cell !== null ? at : { ...at, row: { key: headKey(press.key), item: press.row.item.key } };
    }
    const cell = el.closest<HTMLElement>("[data-off]");
    if (cell !== null) return { byte: Number(cell.dataset["off"]), key: null };
    for (const [slot, row] of this.grid.rows.entries()) {
      const r = row.getBoundingClientRect();
      if (y < r.top || y >= r.bottom) continue;
      const at = this.grid.piecesOf(slot, this.bytesPerRow).filter((p) => p.y <= y - r.top).at(-1);
      return at === undefined ? null : { byte: at.byte, key: at.head?.key ?? null };
    }
    return null;
  }

  /** The structures at a place, the innermost first. On a heading they are the
   *  one it names and the one around that. */
  private chainOf(at: { readonly byte: number; readonly key: string | null }): Zone[] {
    const chain = this.zones.chainAt(at.byte);
    const own = chain.findIndex((z) => z.head.key === at.key);
    return own > 0 ? chain.slice(own) : chain;
  }

  /** Change the structure under the pointer by one level, in for a `way` below
   *  zero and out for one above it. */
  private zoomAt(x: number, y: number, way: number): void {
    if (this.dragging !== null || this.selDrag !== null) return;
    const spot = this.spotFor(x, y);
    const held = this.stayed(x, y);
    const place = held === null ? this.placeAt(x, y) : null;
    const at = held ?? (place === null ? null : this.anchorOf(place));
    if (at === null) return;
    this.changeLevels(at, { x, y, spot }, () => {
      if (spot === null) {
        const chain = this.chainOf(at);
        return way > 0 ? this.levels.out(chain) : this.levels.in(chain);
      }
      // Over a lane it is what the lane is of there, with what is inside it.
      const zone = spot.zone;
      const inner = zone === null ? this.zones.inner : spot.lane === 1 ? this.zones.insideOf(zone) : [];
      // The records of an archive that have not been read are inside too.
      const more = this.records.active && (zone === null || (spot.lane === 1 && this.records.isList(zone.head)));
      if (zone !== null && inner.length === 0 && !more) return way > 0 ? this.levels.out([zone]) : this.levels.in([zone]);
      return this.levels.step(way, zone, zone === null ? this.zones.parts : [zone], inner, more);
    });
  }

  /** The same for the structure at the cursor, from the keyboard. */
  private zoomCursor(way: number): void {
    const chain = this.zones.chainAt(this.cursor);
    if (chain.length === 0) return;
    const again = this.held !== null && this.held.from === null && this.held.byte === this.cursor;
    // A cursor off screen is brought to the top edge, since there is nothing
    // on screen for the change to be seen in otherwise.
    const at = (again ? this.held : this.anchorOf({ byte: this.cursor, key: null })) ?? { byte: this.cursor, key: null, y: this.band };
    this.changeLevels(at, null, () => (way > 0 ? this.levels.out(chain) : this.levels.in(chain)));
  }

  /**
   * A press on the row of a field that is not on one of its bytes.
   *
   * The fold marker opens or shuts the structure the row is, and the end of a
   * list that is partly drawn draws another page of it, both with the row kept
   * where it is. Anywhere else on the row puts the cursor on the field's first
   * byte and picks the field, as a press on its chip beside the bytes does.
   */
  private onFieldClick(e: MouseEvent): void {
    const t = e.target;
    if (!(t instanceof Element) || t.closest("[data-off]") !== null) return;
    const press = this.fields.pressAt(t);
    if (press === null) return;
    const item = press.row.item;
    const path = (attr: string): number[] | null => {
      const v = t.closest<HTMLElement>(`[data-${attr}]`)?.dataset[attr];
      return v === undefined ? null : v === "" ? [] : v.split(".").map(Number);
    };
    const unpacked = path("unpacked");
    if (unpacked !== null) return this.onOpenUnpacked(unpacked);
    const table = path("table");
    if (table !== null) return this.onOpenTable(table);
    const reads = path("reads");
    if (reads !== null) {
      const n = this.doc.templateNode(reads);
      // A field in what a compressed run unpacks to has no place in the
      // file, and picking it would send the cursor to its own offset.
      if (n.status === "ok" && n.node.space === 0) this.pickValue(reads, n.node.offset_bits);
      return;
    }
    const zone = press.fields.plan.zone;
    const z = this.zones.chainAt(zone.from).find((c) => c.from === zone.from && this.planFor(c) === press.fields.plan);
    const folds = item.kind === "more" ? this.fields.more(press.row) : t.closest(".rp-twist") !== null && this.fields.fold(press.row);
    if (folds && z !== undefined) {
      const box = this.rowsEl.getBoundingClientRect();
      const y = press.rowEl.getBoundingClientRect().top - box.top;
      this.fields.learn(z.head, this.stretchOf(z), this.bytesPerRow);
      this.rezone();
      // The row pressed is the same row of the new rows, since only what is
      // under it or after it changed.
      const rows = this.planFor(z)?.rows ?? [];
      const row = rows[Math.min(press.index, rows.length - 1)];
      if (row === undefined) return this.render();
      return this.hold({ byte: row.shown?.from ?? row.at, key: null, y, row: { key: headKey(press.key), item: row.item.key } }, null);
    }
    if (item.kind === "more" || item.kind === "pending") return;
    this.el.focus({ preventScroll: true });
    // A row of the contents of a compressed run has no bytes in the file. A
    // click on it goes to the first stored byte of the run it was unpacked
    // from, and never to its own offset, which counts unpacked bytes.
    if (!press.row.file) this.setCursor(press.row.at, { pane: "hex" });
    else if (item.kind === "row") this.pickValue(item.path, item.offsetBits);
    else this.setBitCursor(item.offsetBits, { pane: "hex" });
  }

  /** A click on a lane goes where a click on the heading of what it is of
   *  does. The whole file has no heading, and is at its first byte. */
  private onLaneClick(e: MouseEvent): void {
    const spot = this.lanes.spotAt(e.clientX, e.clientY);
    // A drag that selected bytes can be let go over a lane, and the browser
    // calls that a click as well.
    if (spot === null || spot.zone !== this.pressedLane?.zone) return;
    if (spot.zone === null) this.setBitCursor(0, { pane: "hex" });
    else this.pressHeading(spot.zone.head);
  }

  /** The lanes for the rows as they were drawn. `real` is how tall each came
   *  out. */
  private drawLanes(real: readonly number[]): void {
    if (this.zones.empty) return;
    const foot = this.band + this.viewH;
    const runs: { lane: 0 | 1 | 2; zone: Zone | null; top: number; bottom: number }[] = [];
    // The stretch each lane is in the middle of, which the next piece either
    // goes on with or ends.
    const on: ((typeof runs)[number] | null)[] = [null, null, null];
    const put = (lane: 0 | 1 | 2, zone: Zone | null | undefined, top: number, bottom: number): void => {
      const cur = on[lane] ?? null;
      if (zone !== undefined && cur !== null && cur.zone === zone && cur.bottom === top) cur.bottom = bottom;
      else if (zone === undefined) on[lane] = null;
      else runs.push((on[lane] = { lane, zone, top, bottom }));
    };
    let y = this.band - this.topPx;
    for (const [slot, h] of real.entries()) {
      if (h === 0 || y >= foot) break;
      const pieces = this.grid.piecesOf(slot, this.bytesPerRow);
      for (const [i, p] of pieces.entries()) {
        const top = y + (i === 0 ? 0 : p.y);
        const bottom = y + (pieces[i + 1]?.y ?? h);
        put(0, null, top, bottom);
        put(1, this.zones.partAt(p.byte) ?? undefined, top, bottom);
        // The heading of a part stands over the structures in it.
        put(2, (p.head?.level === 0 ? null : this.zones.innerAt(p.byte)) ?? undefined, top, bottom);
      }
      y += h;
    }
    const spans: LaneSpan[] = [];
    for (const { lane, zone, top, bottom } of runs) {
      const from = Math.max(this.band, top);
      const to = Math.min(foot, bottom);
      if (to <= from) continue;
      const part = zone === null || zone.level === 0 ? zone : this.zones.partAt(zone.from);
      spans.push({
        lane,
        zone,
        top: from,
        bottom: to,
        color: (zone === null ? null : this.partColors.of(zone.head)) ?? (part === null ? (zone?.head.color ?? "") : (this.partColors.of(part.head) ?? "")),
        file: zone !== null && zone.level === 1 && this.partColors.of(zone.head) !== null,
        title: zone === null ? HEXLANES.file : HEXLANES.part(headingName(zone.head, this.doc.lengthBits)),
      });
    }
    this.lanes.draw(spans);
  }

  /** Draw whatever the wheel has turned since the last draw, and book another
   *  frame while it is still turning. */
  private bookWheel(): void {
    this.wheelFrame = requestAnimationFrame(() => {
      this.wheelFrame = null;
      if (this.wheelPx === 0) return;
      this.spendWheel();
      this.bookWheel();
    });
  }

  private spendWheel(): void {
    const px = this.wheelPx;
    this.wheelPx = 0;
    if (px !== 0) this.scrollToY(this.scrollY + px);
  }

  /** Forget wheel travel that has not been drawn. A finger or a keypress
   *  places the view itself, and a notch left over from before would move it
   *  again a frame later. */
  private dropWheel(): void {
    this.wheelPx = 0;
    if (this.wheelFrame !== null) cancelAnimationFrame(this.wheelFrame);
    this.wheelFrame = null;
  }

  private onPointerDown(e: PointerEvent): void {
    this.el.focus();
    this.pressedLane = this.lanes.spotAt(e.clientX, e.clientY);
    this.stopGlide();
    this.dropWheel();
    if (e.pointerType === "touch") {
      this.dragging = { startY: e.clientY, startPx: this.scrollY, lastY: e.clientY, lastT: e.timeStamp, velocity: 0 };
      this.following = false;
      this.rowsEl.setPointerCapture(e.pointerId);
      return;
    }
    if (e.button !== 0) return;
    const hit = this.hitAt(e.clientX, e.clientY);
    if (hit === null) return;
    e.preventDefault();
    // A click on the mark the other tab put here follows it there, rather than
    // moving this view's cursor to a byte the reader was only pointing at.
    // By the byte, the same rule the mark is drawn by: a step may start and end
    // inside a byte, and a reader clicking a byte that is outlined means that
    // byte, not the particular bit of it their pointer landed on.
    const link = this.linked;
    const clicked = Math.floor(hit.bit / 8);
    if (link !== null && !e.shiftKey && clicked * 8 < link.endBit && (clicked + 1) * 8 > link.startBit) {
      this.onLinkedPick(link.startBit, link.endBit);
      return;
    }
    if (e.shiftKey) {
      // Shift+click extends the selection there is, or starts one from where
      // the cursor already is.
      const anchor = this.selAnchor ?? this.cursorState.bitOffset;
      this.setSelection(anchor, hit.bit >= anchor ? hit.bit + hit.unit : hit.bit);
      this.setCursor(Math.floor(hit.bit / 8), { pane: hit.pane, bit: hit.bit % 8, select: "keep" });
      return;
    }
    // No drag follows most presses, and a press that stays put is a click,
    // which clears the selection. That is what `setCursor` does by default.
    // A structure the cursor leaves closes when the button is let go: near the
    // front of the file closing it moves the rows, and a drag that had begun
    // would go on from under another byte.
    this.pressing = true;
    try {
      this.setCursor(Math.floor(hit.bit / 8), { pane: hit.pane, bit: hit.bit % 8 });
    } finally {
      this.pressing = false;
    }
    this.selDrag = { pane: hit.pane, anchor: hit.bit, unit: hit.unit, x: e.clientX, y: e.clientY, raf: null };
    this.rowsEl.setPointerCapture(e.pointerId);
  }

  private onPointerMove(e: PointerEvent): void {
    if (this.selDrag !== null) {
      this.selDrag.x = e.clientX;
      this.selDrag.y = e.clientY;
      this.dragExtend();
      return;
    }
    if (!this.dragging) return;
    const dt = e.timeStamp - this.dragging.lastT;
    if (dt > 0) {
      // Smoothed, because the last sample before a finger lifts is often a
      // stumble, and on its own it would decide the whole throw.
      const v = (this.dragging.lastY - e.clientY) / dt;
      this.dragging.velocity = this.dragging.velocity === 0 ? v : this.dragging.velocity * 0.7 + v * 0.3;
      this.dragging.lastY = e.clientY;
      this.dragging.lastT = e.timeStamp;
    }
    this.scrollToY(this.dragging.startPx + (this.dragging.startY - e.clientY));
  }

  private onPointerUp(e: PointerEvent): void {
    if (this.selDrag !== null) {
      this.stopAutoScroll();
      this.selDrag = null;
      if (this.rowsEl.hasPointerCapture(e.pointerId)) this.rowsEl.releasePointerCapture(e.pointerId);
      const at = this.landCursor();
      if (at !== null) this.hold(at, null);
      return;
    }
    if (!this.dragging) return;
    const { startY, startPx, lastT, velocity } = this.dragging;
    this.dragging = null;
    // The finger is off, so a pool held open through the drag can be trimmed
    // now. It is only ever bigger than the view if the viewport shrank while
    // the drag was running.
    this.grid.ensure(this.visibleRows);
    this.fields.sweep(this.rowsEl);
    if (Math.abs(startY - e.clientY) <= 6) return void this.clickCell(e.target);
    // A finger that came to rest before lifting was placing the view, not
    // throwing it, however fast it was moving a moment earlier.
    if (e.type === "pointerup" && e.timeStamp - lastT < 80 && Math.abs(velocity) > GLIDE_STOP)
      this.startGlide(startPx + (startY - e.clientY), velocity);
  }

  /** Keep scrolling after the finger lifts, slowing to a stop. A file is long
   *  and a screen is short, and without a throw every screenful costs a drag.
   *  `pos` is where the view is in pixels, `velocity` pixels per millisecond. */
  private startGlide(pos: number, velocity: number): void {
    let last = -1;
    const step = (now: number): void => {
      // A frame the browser skipped still happened; a frame it took its time
      // over should not fling the view a page further, hence the ceiling.
      const dt = last < 0 ? 16 : Math.min(now - last, 64);
      last = now;
      pos += velocity * dt;
      velocity *= Math.pow(GLIDE_DECAY, dt);
      const stopped = pos < 0 || pos > this.maxScrollY || Math.abs(velocity) < GLIDE_STOP;
      const shifted = this.shifted;
      this.scrollToY(pos);
      pos += this.shifted - shifted;
      this.glide = stopped ? null : requestAnimationFrame(step);
    };
    this.glide = requestAnimationFrame(step);
  }

  private stopGlide(): void {
    if (this.glide !== null) cancelAnimationFrame(this.glide);
    this.glide = null;
  }

  private clickCell(target: EventTarget | null): void {
    if (!(target instanceof HTMLElement)) return;
    const off = target.dataset["off"];
    const pane = target.dataset["pane"];
    if (off === undefined || (pane !== "hex" && pane !== "ascii")) return;
    const bit = target.dataset["bit"];
    this.setCursor(Number(off), { pane, bit: bit === undefined ? 0 : Number(bit) });
  }

  /**
   * The bit the pointer is over and how much of the file the cell under it
   * stands for.
   *
   * Read from the element at the point rather than from the event's target,
   * because a captured drag reports the capturing element for every move. A
   * given `pane` also pins the x into that column, which is both what keeps a
   * drag in the column it started in and what stops it falling into the
   * address gutter or the field chips.
   */
  private hitAt(x: number, y: number, pane?: Pane): { pane: Pane; bit: number; unit: number } | null {
    let cx = x;
    if (pane !== undefined) {
      const which = pane === "ascii" ? ".hv-ascii" : this.mode === "binary" ? ".hv-bits" : ".hv-hex";
      const col = this.grid.byteLine()?.querySelector(which);
      if (col instanceof HTMLElement) {
        const r = col.getBoundingClientRect();
        cx = Math.min(r.right - 1, Math.max(r.left + 1, x));
      }
    }
    const at = document.elementFromPoint(cx, y);
    if (!(at instanceof HTMLElement)) return null;
    // The field column is part of a row but is not part of the file: pressing a
    // chip picks that field, and moving the cursor to the row first would undo
    // what the press was for.
    if (at.closest(".hv-note") !== null) return null;
    // The row of a field. A byte on it is that byte. The rest of the row is
    // the field: a press there is answered by `onFieldClick`, and a drag
    // across it reads as the nearest byte the row shows.
    const press = this.fields.pressAt(at);
    if (press !== null) {
      const cell = at.closest<HTMLElement>("[data-off]");
      if (cell !== null) return { pane: pane ?? "hex", bit: Number(cell.dataset["off"]) * 8, unit: 8 };
      if (pane === undefined) return null;
      const shown = press.row.shown;
      if (shown === null) return { pane, bit: press.row.at * 8, unit: 8 };
      const last = press.rowEl.querySelector<HTMLElement>(".hv-fbytes > :last-child");
      const past = last !== null && cx > last.getBoundingClientRect().right;
      return { pane, bit: (past ? shown.to - 1 : shown.from) * 8, unit: 8 };
    }
    // A heading is not part of the file either: it names the part that starts
    // under it, and pressing it goes there. A drag across it is another
    // matter: that reads as the byte the heading sits before, or as every byte
    // of a structure that is only its heading.
    const head = at.closest<HTMLElement>(".hv-headings");
    if (head !== null) {
      if (pane === undefined) return null;
      const h = at.closest<HeadEl>(".hv-heading")?._head;
      const s = h === undefined ? undefined : this.shut.find((c) => !c.listed && c.zone.head.key === h.key);
      if (s !== undefined) return { pane, bit: s.from * 8, unit: (Math.min(s.to, this.doc.lengthBytes) - s.from) * 8 };
      const off = Number(head.dataset["segOff"]);
      if (Number.isFinite(off)) return { pane: pane ?? this.pane, bit: off * 8, unit: 8 };
    }
    const cell = at.closest<HTMLElement>("[data-off]");
    if (cell !== null) {
      const p = cell.dataset["pane"];
      const off = Number(cell.dataset["off"]);
      const bit = cell.dataset["bit"];
      if ((p !== "hex" && p !== "ascii") || !Number.isFinite(off)) return null;
      if (bit === undefined) return { pane: pane ?? p, bit: off * 8, unit: 8 };
      return { pane: pane ?? p, bit: off * 8 + Number(bit), unit: 1 };
    }
    // A cell held open and empty, on the far side of a cut row. It has no byte
    // of its own, but it sits under the column that names one: the byte its
    // place in the row stands for, which is the one the reader is pointing at.
    const col = at.parentElement;
    const row0 = at.closest<HTMLElement>(".hv-row");
    if (col !== null && row0 !== null && /\bhv-(?:hex|bits|ascii)\b/.test(col.className)) {
      const idx = this.grid.rows.indexOf(row0);
      const i = Array.prototype.indexOf.call(col.children, at);
      if (idx >= 0 && i >= 0) {
        const off = this.grid.rowNumber(idx) * this.bytesPerRow + i;
        if (off <= this.doc.lengthBytes) return { pane: pane ?? this.pane, bit: off * 8, unit: 8 };
      }
    }
    // Rows past the end of the file have no cells in them, so the row itself is
    // all there is to go on.
    const row = at.closest<HTMLElement>(".hv-row");
    if (row === null) return null;
    const idx = this.grid.rows.indexOf(row);
    if (idx < 0) return null;
    const off = Math.min(this.doc.lengthBytes, this.grid.rowNumber(idx) * this.bytesPerRow);
    return { pane: pane ?? this.pane, bit: off * 8, unit: 8 };
  }

  /**
   * Carry the selection to wherever the pointer is, scrolling first when it has
   * left the grid.
   *
   * The two have to happen together: the view is virtually scrolled, so the
   * rows under a pointer held past the edge change as it moves, and a scroll
   * that did not re-read the position would stop extending.
   *
   * Both ends move so that the byte pressed on and the byte under the pointer
   * are always both in, which is what a hex editor's drag means and what a
   * text editor's caret-between-characters model does not give.
   */
  private dragExtend(): void {
    const d = this.selDrag;
    if (d === null) return;
    const r = this.rowsEl.getBoundingClientRect();
    const before = this.scrollY;
    const top = r.top + this.band;
    const above = d.y < top;
    const below = d.y > r.bottom;
    if (above || below) {
      const over = above ? top - d.y : d.y - r.bottom;
      const step = Math.min(8, 1 + Math.floor(over / 24)) * this.rowHeight;
      const want = before + (above ? -step : step);
      const at = this.ledger.rowAtY(Math.max(0, Math.min(this.pastEnd(want), want)));
      this.topRow = at.row;
      this.topPx = at.offsetPx;
      if (d.raf === null) {
        d.raf = requestAnimationFrame(() => {
          if (this.selDrag === null) return;
          this.selDrag.raf = null;
          this.dragExtend();
        });
      }
    } else {
      this.stopAutoScroll();
    }
    // Pinned to the last row rather than the bottom edge: the rows do not
    // always fill the space, and a point in the slack under them is nowhere.
    const last = this.grid.lastRow()?.getBoundingClientRect().bottom ?? r.bottom;
    const y = Math.min(r.bottom - 1, last - 1, Math.max(top + 1, d.y));
    const hit = this.hitAt(d.x, y, d.pane);
    const anchor = hit === null ? 0 : hit.bit >= d.anchor ? d.anchor : d.anchor + d.unit;
    const focus = hit === null ? 0 : hit.bit >= d.anchor ? hit.bit + hit.unit : hit.bit;
    if (hit === null || (this.selAnchor === anchor && this.selFocus === focus)) {
      if (this.scrollY !== before) this.render();
      return;
    }
    this.setSelection(anchor, focus);
    // Into a closed structure the selection goes and the cursor does not, so
    // that letting go there leaves it closed.
    if (!this.isDrawn(Math.floor(hit.bit / 8))) {
      this.cursorBehind = true;
      this.render();
    } else this.setCursor(Math.floor(hit.bit / 8), { pane: d.pane, bit: hit.bit % 8, select: "keep" });
  }

  private stopAutoScroll(): void {
    const d = this.selDrag;
    if (d !== null && d.raf !== null) {
      cancelAnimationFrame(d.raf);
      d.raf = null;
    }
  }

  private onTrackDown(e: PointerEvent): void {
    this.stopGlide();
    this.following = false;
    this.track.setPointerCapture(e.pointerId);
    this.onTrackMove(e);
  }
  private onTrackMove(e: PointerEvent): void {
    if (!this.track.hasPointerCapture(e.pointerId)) return;
    const r = this.track.getBoundingClientRect();
    const thumbH = this.thumb.offsetHeight;
    const frac = (e.clientY - r.top - thumbH / 2) / Math.max(1, r.height - thumbH);
    // The bottom of the track is the end of the file.
    // Infinity rather than the limit as it stands: the end of the file is
    // where the track's bottom means, and how far that is is only settled once
    // the last rows have been drawn and measured.
    this.scrollToY(frac >= 1 ? Infinity : Math.max(0, frac) * this.maxScrollY);
  }
  private onTrackUp(e: PointerEvent): void {
    if (this.track.hasPointerCapture(e.pointerId)) this.track.releasePointerCapture(e.pointerId);
  }

  // ----- editing -----

  /** Pick the field Alt+↑ or Alt+↓ goes to; picking it puts the cursor on its
   *  start and brings that on screen. `outer` steps by the list or structure
   *  around the field at the cursor instead of by the field. */
  private stepField(dir: "up" | "down", outer: boolean): void {
    const node = (path: readonly number[]) => {
      const n = this.doc.templateNode(path);
      return n.status === "ok" ? n.node : null;
    };
    const here = this.doc.locate(this.cursorState.bitOffset);
    if (here.status !== "ok") return;
    const depth = outer ? stepDepth(here.node) : here.node.length;
    const holding = (bit: number) => {
      const found = this.doc.locate(bit);
      if (found.status !== "ok") return null;
      const path = found.node.slice(0, depth);
      const n = node(path);
      return n === null ? null : { path, start: n.offset_bits, end: n.offset_bits + n.size_bits, low: n.lsb_first };
    };
    // Where a field starts and ends is in the field's own count, which for a
    // deflate code is from the bottom of each byte. `locate` and the cursor
    // count from the top.
    const at: FieldAt = (bit) => {
      const low = holding(mirrorBit(bit));
      return low?.low === true ? low : holding(bit);
    };
    const bit = this.cursorState.bitOffset;
    const to = fieldStep(at, fieldStart(bit, holding(bit)?.low === true), dir, this.doc.lengthBits);
    if (to !== null) this.onPickField(to.path);
  }

  private onKey(e: KeyboardEvent): void {
    this.stopGlide();
    // A button in the view that has the keyboard's focus is pressed by Space,
    // which is otherwise a character to type.
    if (e.key === " " && e.target instanceof HTMLButtonElement) return;
    const bpr = this.bytesPerRow;
    const mod = e.ctrlKey || e.metaKey;
    if (mod && e.key.toLowerCase() === "z" && !e.shiftKey) return void (e.preventDefault(), this.doc.undo());
    if (mod && (e.key.toLowerCase() === "y" || (e.key.toLowerCase() === "z" && e.shiftKey)))
      return void (e.preventDefault(), this.doc.redo());

    // Shift turns every move into an extension. The anchor is where the cursor
    // was when the first shifted key was pressed, so extending and then
    // shrinking again ends with nothing selected.
    const sel: Select = e.shiftKey ? { anchor: this.selAnchor ?? this.cursorState.bitOffset } : "clear";
    // After a drag that ended over a closed structure the selection goes on
    // from its own end, since the cursor is still on the near side.
    if (e.shiftKey && this.cursorBehind && this.selAnchor !== null && MOVES.has(e.key)) {
      this.cursor = Math.floor(this.selFocus / 8);
      this.bit = this.selFocus % 8;
      this.nibble = 0;
    }

    if (mod && e.key.toLowerCase() === "a") {
      e.preventDefault();
      // The cursor stays where it is. Jumping to the end of a four gigabyte
      // file to say that all of it is selected loses the reader's place.
      this.setSelection(0, this.doc.lengthBits);
      this.render();
      return;
    }
    if (mod && e.key.toLowerCase() === "c") {
      e.preventDefault();
      void this.copySelection();
      return;
    }
    // Alt+↑ and Alt+↓ move by fields rather than rows. One level up, by the
    // list or structure around the field, has three spellings, since each is
    // taken by something on some desktop: Alt+Shift+↑/↓, Ctrl+Alt+↑/↓ and
    // Alt+PageUp/PageDown. See `fieldstep.ts`.
    if (e.altKey && !e.metaKey && (e.key === "ArrowUp" || e.key === "ArrowDown")) {
      e.preventDefault();
      return this.stepField(e.key === "ArrowUp" ? "up" : "down", e.shiftKey || e.ctrlKey);
    }
    if (e.altKey && !mod && (e.key === "PageUp" || e.key === "PageDown")) {
      e.preventDefault();
      return this.stepField(e.key === "PageUp" ? "up" : "down", true);
    }
    if (mod && (e.key === "Home" || e.key === "End")) {
      // Ctrl+Home and Ctrl+End are the ends of the file. Plain Home and End
      // used to mean that with shift held, which took shift away from the one
      // thing it means everywhere else, so the file ends moved onto Ctrl.
      e.preventDefault();
      return this.setCursor(e.key === "Home" ? 0 : this.doc.lengthBytes, { select: sel });
    }
    if (mod) return;
    // An unpacked stream takes no edit, and its cursor stays where it is.
    if ((e.key === "Delete" || e.key === "Backspace" || e.key === "Insert") && this.doc.refusesEdit()) return void e.preventDefault();

    // The row of a field shows its bytes as hex digits, whatever the view is
    // set to and whichever column the cursor was in. A key does what the row
    // shows, so there it is a hex digit of the byte.
    const onField = this.fieldAt(this.cursor * 8 + this.bit) !== null;
    if (onField && this.pane === "ascii") this.pane = "hex";
    const bitMode = this.mode === "binary" && this.pane === "hex" && !onField;
    if ((e.key === "Delete" || e.key === "Backspace") && this.selectionRange !== null) {
      e.preventDefault();
      this.deleteSelection();
      return;
    }
    switch (e.key) {
      case "ArrowLeft":
        e.preventDefault();
        if (bitMode) return this.setBitCursor(this.cursorState.bitOffset - 1, { select: sel });
        if (this.pane === "hex" && this.nibble === 1) return this.setCursor(this.cursor, { nibble: 0, select: sel });
        return this.setCursor(this.cursor - 1, { select: sel });
      case "ArrowRight":
        e.preventDefault();
        if (bitMode) return this.setBitCursor(this.cursorState.bitOffset + 1, { select: sel });
        return this.setCursor(this.cursor + 1, { select: sel });
      case "ArrowUp":
        e.preventDefault();
        return this.setCursorAt(this.rowStep(-1), sel);
      case "ArrowDown":
        e.preventDefault();
        return this.setCursorAt(this.rowStep(1), sel);
      case "PageUp": {
        e.preventDefault();
        const rows = this.pageUp();
        return this.setCursorAt(this.cursorBy(-rows), sel);
      }
      case "PageDown": {
        e.preventDefault();
        const rows = this.pageDown();
        return this.setCursorAt(this.cursorBy(rows), sel);
      }
      case "Home": {
        e.preventDefault();
        const shown = this.fieldRowAt(this.cursor)?.shown;
        return this.setCursor(shown != null ? shown.from : this.cursor - (this.cursor % bpr), { select: sel });
      }
      case "End": {
        e.preventDefault();
        const shown = this.fieldRowAt(this.cursor)?.shown;
        return this.setCursor(shown != null ? shown.to - 1 : this.cursor - (this.cursor % bpr) + bpr - 1, { select: sel });
      }
      case "Tab":
        e.preventDefault();
        // The row of a field has no text column to go to.
        if (onField) return;
        return this.setCursor(this.cursor, { pane: this.pane === "hex" ? "ascii" : "hex", select: "keep" });
      case "Insert":
        e.preventDefault();
        this.insertMode = !this.insertMode;
        this.render();
        return this.onCursorChange(this.cursorState);
      case "Delete":
        e.preventDefault();
        if (!this.showsByte(this.cursor)) return;
        if (bitMode) {
          const at = this.cursorState.bitOffset;
          if (at < this.doc.lengthBits) this.doc.deleteBits(at, 1);
          return this.setBitCursor(at);
        }
        if (this.cursor < this.doc.lengthBytes) this.doc.delete(this.cursor, 1);
        return this.setCursor(this.cursor);
      case "Backspace":
        e.preventDefault();
        if (!this.showsByte(Math.max(0, bitMode ? Math.floor((this.cursorState.bitOffset - 1) / 8) : this.cursor - 1))) return;
        if (bitMode) {
          const at = this.cursorState.bitOffset;
          if (at > 0) {
            this.doc.deleteBits(at - 1, 1);
            this.setBitCursor(at - 1);
          }
          return;
        }
        if (this.cursor > 0) {
          this.doc.delete(this.cursor - 1, 1);
          this.setCursor(this.cursor - 1);
        }
        return;
      case "Escape":
        // One thing per press, the newest first: the selection the user just
        // made, then the field the cursor is in.
        if (this.selectionRange !== null) {
          this.clearSelection();
          return;
        }
        // Move first, then drop the highlight: the cursor event can pick a new
        // field, and Escape's job is to leave nothing highlighted.
        this.setCursor(this.cursor, { nibble: 0 });
        if (this.highlight.length > 0) {
          this.setHighlight(null);
          this.onHighlightClear();
        }
        return;
    }

    if (e.key.length !== 1 || e.altKey) return;
    e.preventDefault();
    // Neither is a digit of a byte. In the text column both are characters, and
    // half-way through a byte the reader is typing one.
    if ((e.key === "+" || e.key === "-") && this.pane === "hex") {
      if (this.nibble === 0) this.zoomCursor(e.key === "-" ? 1 : -1);
      return;
    }
    // Whether the key is one this pane takes is settled before anything is
    // deleted: a stray letter in the bytes column must not take a selection
    // with it.
    const usable = bitMode
      ? e.key === "0" || e.key === "1"
      : this.pane === "hex"
        ? !Number.isNaN(parseInt(e.key, 16))
        // A character the column can show is a character it can take: the set
        // in use is what turns the one into the other, both ways round.
        : this.glyphs.includes(e.key);
    if (!usable) {
      // Said rather than ignored, and said before the selection is touched: a
      // reader who types an accent into a CP437 column is owed the difference
      // between "not in this set" and a key that did nothing.
      if (!bitMode && this.pane === "ascii") this.say(HEXGLYPHS.refused(e.key, this.glyphsName));
      return;
    }
    if (this.doc.refusesEdit()) return;
    // Typing over a selection replaces it, and the delete and the first digit
    // are one thing the user did, so they undo together.
    const replacing = this.selectionRange !== null;
    if (!replacing && !this.showsByte(this.cursor)) return;
    if (replacing) {
      this.doc.beginBatch();
      this.deleteSelection();
    }
    if (bitMode) this.typeBit(e.key, replacing);
    else if (this.pane === "hex") this.typeHex(e.key, replacing);
    else this.typeAscii(e.key, replacing);
    if (replacing) this.doc.endBatch();
  }

  /**
   * Remove the selected bits as one undo step and leave the cursor where they
   * were. A byte-aligned run is one byte-level delete, since the piece table
   * splits pieces rather than moving bytes.
   */
  private deleteSelection(): boolean {
    const sel = this.selectionRange;
    if (sel === null) return false;
    const bits = sel.endBit - sel.startBit;
    if (sel.startBit % 8 === 0 && bits % 8 === 0) this.doc.delete(sel.startBit / 8, bits / 8);
    else this.doc.deleteBits(sel.startBit, bits);
    this.setBitCursor(sel.startBit);
    return true;
  }

  /** `insert` is what typing over a selection wants whatever the mode: the
   *  bytes that would be overwritten are the ones after the deleted range. */
  private typeBit(ch: string, insert = false): void {
    if (ch !== "0" && ch !== "1") return;
    const at = this.cursorState.bitOffset;
    const data = Uint8Array.of(ch === "1" ? 0x80 : 0);
    if (insert || this.insertMode || at >= this.doc.lengthBits) this.doc.insertBits(at, data, 1);
    else this.doc.overwriteBits(at, data, 1);
    this.setBitCursor(at + 1);
  }

  private currentByte(): number {
    return this.doc.read(this.cursor, 1).bytes[0] ?? 0;
  }

  private typeHex(ch: string, insert = false): void {
    const v = parseInt(ch, 16);
    if (Number.isNaN(v)) return;
    const atEnd = this.cursor >= this.doc.lengthBytes;
    if (this.nibble === 0) {
      if (insert || this.insertMode || atEnd) {
        this.doc.insert(this.cursor, Uint8Array.of(v << 4));
      } else {
        this.doc.overwrite(this.cursor, Uint8Array.of((v << 4) | (this.currentByte() & 0x0f)));
      }
      this.setCursor(this.cursor, { nibble: 1 });
    } else {
      this.doc.amendOverwrite(this.cursor, Uint8Array.of((this.currentByte() & 0xf0) | v));
      this.setCursor(this.cursor + 1, { nibble: 0 });
    }
  }

  private typeAscii(ch: string, insert = false): void {
    // The byte this column would have shown the character for. The lowest one
    // where a set draws the same character twice, which is the byte a reader
    // typing it means: in CP437 as a screen draws it, 0x0D and 0x266A are one
    // character, and the low byte is the one somebody typing a note wants.
    const code = this.glyphs.indexOf(ch);
    if (code < 0) return;
    const atEnd = this.cursor >= this.doc.lengthBytes;
    if (insert || this.insertMode || atEnd) this.doc.insert(this.cursor, Uint8Array.of(code));
    else this.doc.overwrite(this.cursor, Uint8Array.of(code));
    this.setCursor(this.cursor + 1);
  }

  /**
   * Put the selection on the clipboard: hex pairs from the bytes column, the
   * text as it is shown from the text column. Hex pairs are what the search
   * bar's hex box takes, so a copy from here pastes straight into a search.
   *
   * The size is checked before the bytes are asked for. Fetching a gigabyte in
   * order to refuse it afterwards is the wait this limit exists to prevent.
   */
  private async copySelection(): Promise<void> {
    const sel = this.selectionRange;
    if (sel === null) return;
    const start = Math.floor(sel.startBit / 8);
    const n = Math.ceil(sel.endBit / 8) - start;
    if (n > COPY_LIMIT_BYTES) return this.say(COPY_TOO_BIG(n));
    const { bytes, complete, unreadable } = await this.doc.readLoaded(start, n);
    if (unreadable) return this.say(COPY_UNREADABLE(unreadable.why));
    if (!complete) return this.say(COPY_PENDING);
    const asText = this.pane === "ascii";
    // The text column's own reading, byte for byte, so what is copied is what
    // is on screen rather than a decode it never showed.
    const text = asText
      ? Array.from(bytes, (b) => glyphOf(this.glyphs, b)).join("")
      : Array.from(bytes, (b) => HEX[b] ?? "").join(" ");
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      return this.say(COPY_FAILED);
    }
    this.say(COPY_DONE(n, asText));
  }

  // ----- rendering -----

  /** Where the spans on screen land: which one covers each byte, and which
   *  start on each row. A field is named on the row it starts on; one that
   *  started above the view is named on the first row, so nothing on screen is
   *  left unexplained. */
  private placeSpans(runs: readonly ScreenRun[], slots: number, bpr: number): Placed {
    // An element the view already heads, a PNG chunk or a JPEG segment, is
    // not named again in front of its first field, nor shaded.
    if (this.headed.of !== this.sections) this.headed = { of: this.sections, paths: new Set(this.sections.map((h) => h.path.join("."))) };
    const isHeading = (path: readonly number[]): boolean => this.headed.paths.has(path.join("."));
    const only = runs[0];
    if (runs.length === 1 && only !== undefined && only.slot === 0) {
      const { spans, more, error: trouble } = this.fetch.spansForView(only.start, only.rows * bpr);
      const { byteSpan, band, byRow } = placeChips(spans, only.start, only.rows * bpr, bpr, only.rows, isHeading);
      return { spans, more, trouble, byteSpan, band, byRow, ofRun: [spans] };
    }
    // One run after another into the arrays of the whole screen.
    const answers = this.fetch.spansForRuns(runs.map((run) => ({ start: run.start, count: run.rows * bpr })));
    const spans: Span[] = [];
    const bands: number[] = [];
    const byteSpan = new Int32Array(slots * bpr).fill(-1);
    const byRow: Chip[][] = Array.from({ length: slots }, () => []);
    for (const [n, run] of runs.entries()) {
      const own = (answers[n] as { spans: Span[] }).spans;
      const at = placeChips(own, run.start, run.rows * bpr, bpr, run.rows, isHeading);
      for (const [i, s] of at.byteSpan.entries()) if (s >= 0) byteSpan[run.slot * bpr + i] = spans.length + s;
      // Only the top of the screen names a field that started above it. Lower
      // down, what is above a run is a closed structure with a heading of its
      // own, and a chip here would come and go with where the row is on screen.
      for (const [i, chips] of at.byRow.entries()) byRow[run.slot + i] = n === 0 ? chips : chips.filter((c) => !c.carried);
      for (const b of at.band) bands.push(b);
      for (const s of own) spans.push(s);
    }
    return {
      spans,
      more: answers.some((a) => a.more),
      trouble: answers.find((a) => a.error !== null)?.error ?? null,
      byteSpan,
      band: Uint8Array.from(bands),
      byRow,
      ofRun: answers.map((a) => a.spans),
    };
  }

  /**
   * The table each row on screen draws, and how wide an aligned one is.
   *
   * @see memoText for why the measure is wrapped.
   *
   * Which layout a run gets is decided once per screenful by `chooseLayout`,
   * so that the tables do not change shape row by row, and a row two runs
   * reach takes whatever the two of them agree on. Both answers are one word
   * each, so a fourth layout is one more case in `chooseLayout` and one more
   * branch in the placement, and nothing here.
   */
  private planValues(ofRun: readonly { readonly run: ScreenRun; readonly cells: readonly RunCells[] }[], shown: readonly number[], bpr: number, maxLines: number, valsWidth: number): RowValues[] {
    const bitWidth = valsWidth / (bpr * 8);
    // Measured through a table kept for the draw. A screenful of a quantised
    // tensor is a couple of thousand cells and the width of each is asked for
    // more than once — by the layout, by the row it is on — but the run of a
    // packed block says `-8` to `7` and the whole screenful is a few dozen
    // distinct strings. Canvas `measureText` is the one expensive call in this
    // path, so it is made once per string rather than once per cell.
    const measure = memoText(this.valFonts ?? this.chipFonts ?? GUESS_TEXT);
    const fit = { bpr, noteWidth: this.noteWidth, hexPitch: this.hexPitch, measure };
    const rows = shown.length;
    const perRow: RunCells[][] = Array.from({ length: rows }, () => []);
    const layouts: Layout[][] = Array.from({ length: rows }, () => []);
    for (const { run, on } of ofRun.flatMap(({ run: on, cells }) => cells.map((run) => ({ run, on })))) {
      const layout = chooseLayout(run, fit);
      const byRow = new Map<number, Cell[]>();
      for (const c of run.cells) {
        const first = Math.floor((Math.floor(c.offset_bits / 8) - on.start) / bpr);
        // Uniform and flow draw an element once, on the row it starts on;
        // aligned draws it on every row its bits reach, with the rows that do
        // not carry its text drawn empty.
        const last =
          layout === "aligned" ? Math.floor((Math.floor((c.offset_bits + c.size_bits - 1) / 8) - on.start) / bpr) : first;
        for (let n = Math.max(0, first); n <= Math.min(on.rows - 1, last); n++) {
          // A value in a closed structure that shares the row with this one.
          if (this.shut.length > 0 && shutAt(this.shut, Math.max(on.start + n * bpr, Math.floor(c.offset_bits / 8))) !== null) continue;
          const r = on.slot + n;
          const at = byRow.get(r);
          if (at === undefined) byRow.set(r, [c]);
          else at.push(c);
        }
      }
      for (const [r, cells] of byRow) {
        (perRow[r] as RunCells[]).push({ ...run, cells });
        (layouts[r] as Layout[]).push(layout);
      }
    }
    return perRow.map((rs, r) =>
      rs.length === 0
        ? NO_VALUES
        : planRowValues({
            runs: rs,
            rowStart: (shown[r] as number) * bpr,
            bpr,
            layout: rowLayout(layouts[r] ?? []),
            measure,
            bitWidth,
            // The width is the row's own runs, not the screenful's: a run with
            // wider values scrolling off the bottom must not narrow the cells
            // of the run still on screen, since every row of it would rewrap.
            cellWidth: uniformWidth(rs, measure),
            noteWidth: this.noteWidth,
            maxLines,
            valLine: this.sizes.valLine,
          }),
    );
  }

  /** The headings on each row on screen, by its place there. */
  private headsOnScreen(runs: readonly ScreenRun[], bpr: number): HexHeading[][] {
    const out: HexHeading[][] = [];
    for (const run of runs) for (const [i, heads] of headingsByRow(this.heads, run.start, run.rows * bpr, bpr).entries()) if (heads !== undefined) out[run.slot + i] = heads;
    return out;
  }

  /**
   * Everything one draw needs, gathered once: the shape the view is in, the
   * bytes and the spans for the rows on screen, and where the headings fall.
   *
   * Held together so a row can be drawn from it without asking the document
   * anything of its own.
   */
  private frame(): Frame {
    const chipMeasure = memoText(this.chipFonts ?? GUESS_TEXT);
    const bpr = this.bytesPerRow;
    const len = this.doc.lengthBytes;
    const start = this.topRow * bpr;
    const rows = this.rowsOnScreen();
    // Past the end of the file there is nothing to ask about, but a screen
    // that runs past it is still one run.
    const onRows = screenRuns(rows, bpr).filter((run) => run.slot === 0 || run.start <= len);
    // Nor about rows that are only the headings of closed structures.
    const runs = this.shut.length === 0 ? onRows : onRows.filter((run) => this.nextOpenByte(run.start) < run.start + run.rows * bpr);
    const bytes = new Uint8Array(rows.length * bpr);
    const complete: boolean[] = new Array(rows.length).fill(true);
    const unreadables: Unreadable[] = [];
    for (const run of runs) {
      const read = this.doc.read(run.start, run.rows * bpr);
      bytes.set(read.bytes, run.slot * bpr);
      const holes = read.unreadables ?? (read.unreadable ? [read.unreadable] : []);
      unreadables.push(...holes);
      // A read with bytes that cannot be made is not complete, but none of its
      // bytes are on their way either: those are drawn as `??`, and the rest
      // as they are.
      if (!read.complete && holes.length === 0) complete.fill(false, run.slot, run.slot + run.rows);
    }
    const fields = this.showsFields;
    const templated = this.doc.template !== null;
    const { spans, more, trouble, byteSpan, band, byRow, ofRun } =
      fields && templated ? this.placeSpans(runs, rows.length, bpr) : NO_SPANS(rows.length * bpr);
    const maxLines = this.isCondensed ? CHIP_LINES : Infinity;
    const folded = ofRun.map((own, n) => {
      const run = runs[n] as ScreenRun;
      return { run, cells: this.fetch.runsForView(own, run.start, run.rows * bpr) };
    });
    const cells = folded.flatMap((x) => x.cells);
    this.onScreen = cells;
    // One width for every table on the screenful: a byte of it at the pitch
    // of a hex cell, or wider where a value cut by the row edge needs more.
    const valsWidth = alignedWidth(cells, {
      bpr,
      noteWidth: this.noteWidth,
      hexPitch: this.hexPitch,
      measure: this.valFonts ?? this.chipFonts ?? GUESS_TEXT,
    });
    return {
      bpr,
      len,
      addrWidth: gutterWidth(len),
      start,
      rows,
      order: this.ledger.shownBefore(this.topRow),
      shut: this.shut,
      bytes,
      complete,
      unreadables,
      binary: this.mode === "binary",
      fields,
      showText: this.showsText,
      // Below the bytes once the side column has been squeezed too narrow to
      // hold a chip. Until it has been measured the chips go beside the bytes,
      // which is what the measurement is taken from.
      below: fields && this.arrangement === "below",
      templated,
      // Full rows grow to hold every chip; condensed ones stop at three lines
      // and count the rest.
      maxLines,
      selection: this.selectionRange,
      spans,
      more,
      trouble,
      byteSpan,
      band,
      byRow,
      headsByRow: this.headsOnScreen(onRows, bpr),
      values: this.planValues(folded, rows, bpr, maxLines, valsWidth),
      valsWidth,
      chipMeasure,
      cursor: this.cursor,
      bit: this.bit,
      glyphs: this.glyphs,
      pane: this.pane,
      nibble: this.nibble,
      insertMode: this.insertMode,
      highlight: this.highlight,
      linked: this.linked,
      cursorBit: this.cursorState.bitOffset,
      topPx: this.topPx,
      rowHeight: this.rowHeight,
      noteWidth: this.noteWidth,
      sizes: this.sizes,
      condensed: this.isCondensed,
      pinned: null,
    };
  }

  /**
   * Everything the browser has to be asked, asked together: the widths and
   * the fonts the next layout is worked out from. One forced layout for the
   * lot, at the end of the draw, rather than one per row.
   *
   * `widened` says the rows were drawn against a column width that has since
   * changed, so the caller draws them again.
   */
  private measure(f: Frame): { widened: boolean; refont: boolean; trackH: number } {
    const fields = f.fields;
    const below = f.below;
    // Each font asked for only while it is still unknown, and the value cells'
    // only on a frame that draws one. A file whose fields carry no table of
    // values never draws a cell, so there was never an answer to remember and
    // the question was put again every draw: a search of the grid, a computed
    // style and a throwaway canvas, once a frame, for nothing. Measured on
    // `hello.exe`, which has chips and no values: twenty notches of wheel cost
    // 109 and 88ms of script before and 105 and 82ms after, three runs each,
    // every pair in that direction. Script rather than the draw's own timer,
    // because that timer charges the draw for the layout `heights` forces a
    // moment later, which is a bill this change does not touch.
    const fonts = fields && this.chipFonts === null ? this.grid.chipFont() : null;
    const valFonts =
      fields && this.valFonts === null && f.values.some((v) => v.lines > 0) ? this.grid.valueFont() : null;
    let widened = false;
    let refont = false;
    let relay = false;
    if (valFonts !== null) {
      // Set before the redraw, for the reason the chips' fonts are. A redraw
      // and no more: the font arrives with the first value cell on screen,
      // and only rows holding a table are laid out from it. Every row on
      // screen is measured again by that redraw, so nothing else has to be
      // forgotten. Forgetting it all moved the view: the row above the top
      // edge went back to its estimate, and the rows jumped by the difference.
      this.valFonts = valFonts;
      refont = true;
    }
    // With nothing but headings on screen there is no column to read. What was
    // read before stands, and is read again once there is a row of bytes.
    const readable = this.grid.byteLine() !== null;
    if (readable && (this.metrics === null || this.arrangement === "unknown")) {
      const note = fields ? this.grid.noteMetrics() : null;
      const w = note?.width ?? 0;
      // The note existing is what says the width has been measured. A width of
      // zero is an answer — the column has been squeezed away entirely — and
      // waiting for a wider one would mean measuring again on every draw.
      if (fields && this.arrangement === "unknown" && note !== null) {
        // A side column this narrow shows a sliver of one chip and cuts the
        // rest off, so the chips go under the bytes instead, where the whole
        // row is theirs.
        this.arrangement = w < HexView.NOTE_MIN ? "below" : "side";
        // The width just measured belongs to the side column; a note below the
        // bytes has to be measured again, in the place it will be drawn.
        if (this.arrangement === "below") widened = true;
      }
      // How wide a byte of the bytes is drawn, so a byte of an aligned value
      // table can be drawn at the same pitch. Read in the same forced layout
      // as the width above.
      const pitch = this.grid.hexPitch(f.binary);
      if (pitch > 0 && Math.abs(pitch - this.hexPitch) > 0.5) {
        this.hexPitch = pitch;
        widened = true;
      }
      this.metrics = { noteWidth: w, noteLeft: note?.left ?? 0, trackH: this.track.clientHeight };
      // One redraw when the measured width first disagrees with the guess, so
      // the count of what did not fit is right rather than nearly right.
      if (fields && w > 0 && Math.abs(w - this.noteWidth) > 4) widened = true;
      if (fields && !below) this.noteWidth = w;
    }
    const headed = this.sections.some((h) => h.laid !== undefined);
    if (headed && this.headWidth === 0) {
      this.headWidth = this.grid.computedWidth();
      if (this.headWidth > 0) relay = true;
    }
    // Beside the bytes the strip stands over the column it replaces a line of,
    // not over the row: the bytes underneath stay readable, and the chips keep
    // the column's hairline and indent. Placed after the measurement above, so
    // the draw that first finds where the column is puts the strip there too.
    const metrics = this.metrics ?? { noteWidth: this.noteWidth, noteLeft: 0, trackH: this.track.clientHeight };
    this.grid.setPinnedSide(fields && !below, metrics.noteLeft);
    // A note below the bytes is as wide as the row, whatever the side column
    // was measured at.
    if (below) {
      const rowW = this.grid.rowWidth();
      if (rowW > 0 && Math.abs(rowW - this.noteWidth) > 4) {
        this.noteWidth = rowW;
        widened = true;
      }
    }
    if (fonts !== null) {
      // Set before the redraw, so a font that measures the same cannot send
      // the draw round again.
      this.chipFonts = fonts;
      widened = true;
      relay = headed;
    }
    // The chips under the headings wrap to a width and a font just learned,
    // and the rows they stand over are as tall as their lines.
    if (relay) {
      this.sections = this.drawnSections();
      this.rebuildStructural();
      widened = true;
    }
    return { widened, refont, trackH: metrics.trackH };
  }

  /**
   * Take what the rows actually came out at into the ledger, and say whether
   * the top row had to move for it.
   *
   * The view does not move for it: a row that turned out taller or shorter
   * than expected changes the total, and the thumb may shift a pixel for that,
   * but the bytes the reader is looking at stay where they are. Every row: a
   * row is drawn the same height wherever it falls, now that the fields
   * carried down from above the view are named by the strip pinned over the
   * rows rather than inside the top one, beside the bytes as well as below
   * them.
   */
  private settleHeights(real: readonly number[]): boolean {
    for (const [i, h] of real.entries()) {
      if (h > 0) this.ledger.measure(this.grid.rowNumber(i), h);
    }
    this.ledger.trim(this.topRow);

    // The top row may now be shorter than the offset into it, which is the same
    // place in the file said a different way. Saying it the other way costs a
    // second draw, since the row elements would be standing for the wrong rows.
    let moved = false;
    const last = this.ledger.lastShown();
    while (this.topPx >= this.ledger.heightOf(this.topRow) && this.topRow < last) {
      this.topPx -= this.ledger.heightOf(this.topRow);
      this.topRow = this.ledger.nextShown(this.topRow + 1);
      moved = true;
    }
    if (this.topRow >= last) this.topPx = Math.min(this.topPx, this.ledger.heightOf(this.topRow));
    return moved;
  }

  /** Put the rows at the scroll position, size the scrollbar thumb, and say
   *  what stretch of the file is on screen. */
  /**
   * Where one byte's hex cell is drawn, in the coordinates of the box the rows
   * are clipped to. Null when that byte is not on screen.
   *
   * Read off the cell rather than worked out from a row height: a heading, a
   * wrapped line of chips or a table of values makes any row taller than the
   * one above it, so there is no pitch to multiply by.
   */
  /** How big the dependency overlay is drawn. Read only when there is
   *  something to draw in it: `clientWidth` makes the browser lay the page out
   *  again, and every draw was paying for that to size an overlay that is
   *  switched off unless the reader asked for it. */
  private overlayBox(): { width: number; height: number } {
    // The whole box, band and all: `viewH` is the rows' share of it.
    return { width: this.rowsEl.clientWidth, height: this.viewH + this.band };
  }

  // ----- which fields decided a field -----

  /** What `originOf` said for each field asked so far, by path. Null is a
   *  field nothing decided. A field not in here has not been asked. */
  private readonly originNotes = new Map<string, string | null>();
  private originsQueued = false;
  /** The chip the pointer is on, and the timer that waits for it to rest. */
  private restingOn: string | null = null;
  private restTimer: ReturnType<typeof setTimeout> | null = null;

  /** The fields that decided this field's length, count, type or position, a
   *  line each, for its chip's tooltip. Null when nothing decided it and
   *  undefined when the bytes that would say are not loaded yet. Set by the
   *  page, which has the template. */
  originOf: (path: readonly number[]) => string | null | undefined = () => null;
  /** The pointer came to rest on a field's chip, or left it (null). `range`
   *  is the bits the chip stands for. */
  onFieldRest: (path: readonly number[] | null, range: { startBit: number; endBit: number } | null) => void = () => {};

  /** Forget every answer, after an edit or a change of template. */
  forgetOrigins(): void {
    this.originNotes.clear();
  }

  /**
   * Ask about the chips on screen that have not been asked about, a few
   * milliseconds at a time and off the frame that drew them, and mark the
   * ones that turned out to have an answer.
   *
   * Asked here rather than while the chips are filled: the question is a call
   * into the core for each field, six hundred fields can be on screen, and a
   * wheel notch draws them all. An answer changes a chip's class and tooltip
   * and nothing about its size, so no row moves when it arrives.
   */
  private learnOrigins(): void {
    if (this.originsQueued) return;
    this.originsQueued = true;
    setTimeout(() => {
      this.originsQueued = false;
      if (this.el.hidden || !this.el.isConnected) return;
      // What is kept is for the chips on screen; a long session over a large
      // file should not hold an answer for every field it scrolled past.
      if (this.originNotes.size > 20000) this.originNotes.clear();
      const until = performance.now() + 6;
      let more = false;
      for (const chip of this.rowsEl.querySelectorAll<ChipEl>("button.hv-chip")) {
        const path = chip._path;
        if (path === undefined || chip.hidden) continue;
        const key = path.join(".");
        if (this.originNotes.has(key)) continue;
        if (performance.now() > until) {
          more = true;
          break;
        }
        const note = this.originOf(path);
        if (note === undefined) continue;
        this.originNotes.set(key, note);
        // Written onto the chip here, as `fillChip` will write it from now
        // on. A row whose chips say what they said last frame is not filled
        // again, so drawing the view again would not put the mark there.
        // Not the chip that names a pointer: it is about the field that
        // points here, and `fillLead` leaves it unmarked for the same reason.
        if (note !== null && !chip.classList.contains("hv-chip-from") && !chip.classList.contains("hv-chip-derived")) {
          chip.classList.add("hv-chip-derived");
          chip.title = `${chip.title}\n${note}`;
        }
      }
      if (more) this.learnOrigins();
    }, 60);
  }

  /** The field under the pointer for resting on: a segment's own field where
   *  the pointer is on one, else the chip's. */
  private restAt(e: PointerEvent, target: EventTarget | null): { path: readonly number[]; range: { startBit: number; endBit: number } | null } | null {
    if (e.pointerType !== "mouse" || !(target instanceof Element)) return null;
    const seg = segmentPick(target);
    if (seg !== null) return { path: seg.path, range: { startBit: seg.from, endBit: seg.to } };
    const chip = target.closest<ChipEl>("button.hv-chip");
    if (chip === null || chip._path === undefined) return null;
    return { path: chip._path, range: chip._from === undefined || chip._to === undefined ? null : { startBit: chip._from, endBit: chip._to } };
  }

  private onChipOver(e: PointerEvent): void {
    const at = this.restAt(e, e.target);
    if (at !== null && e.buttons === 0) this.restOn(at.path, at.range);
  }

  private onChipOut(e: PointerEvent): void {
    if (this.restAt(e, e.target) === null) return;
    // Moving between the name and the value of one chip is not leaving it, and
    // moving onto another segment or chip rests there instead: its own
    // `pointerover` follows this.
    if (this.restAt(e, e.relatedTarget) !== null) return;
    this.restOn(null);
  }

  /** The pointer is on this field's chip, or on none. The page hears once it
   *  has stayed a moment: arrows that flash as the pointer crosses the column
   *  on its way somewhere else are noise. */
  private restOn(path: readonly number[] | null, range: { startBit: number; endBit: number } | null = null): void {
    const key = path === null ? null : path.join(".");
    if (key === this.restingOn) return;
    this.restingOn = key;
    if (this.restTimer !== null) clearTimeout(this.restTimer);
    this.restTimer = null;
    if (path === null) {
      this.onFieldRest(null, null);
      return;
    }
    this.restTimer = setTimeout(() => {
      this.restTimer = null;
      this.onFieldRest(path, range);
    }, 160);
  }

  /** Draw the arrows for a field the pointer is resting on, or take them
   *  away. The overlay alone is redrawn, as `markHover` does. */
  previewLinks(plan: LinkPlan | null): void {
    if (!this.links.setPreview(plan)) return;
    if (this.el.hidden || !this.el.isConnected) return;
    this.links.draw(() => this.overlayBox());
  }

  /**
   * Mark the field the reader is pointing at in the sidebar, or clear it.
   *
   * Redraws the overlay alone. The rows have not changed, so laying them out
   * again to move one box would be the whole view's cost for none of its work.
   */
  markHover(range: BitRange | null): void {
    if (!this.links.setHover(range)) return;
    if (this.el.hidden || !this.el.isConnected) return;
    this.links.draw(() => this.overlayBox());
  }

  byteBox(byte: number): { x: number; y: number; w: number; h: number } | null {
    const cell = this.cellAt(byte);
    if (cell === undefined) return null;
    const host = this.rowsEl.getBoundingClientRect();
    const r = cell.getBoundingClientRect();
    if (r.width === 0 && r.height === 0) return null;
    return { x: r.left - host.left, y: r.top - host.top, w: r.width, h: r.height };
  }

  private finish(real: readonly number[], trackH: number, f: Frame): void {
    // First, while the page is still laid out from the heights being read and
    // asking where a heading came out costs nothing.
    this.drawLanes(real);
    this.grid.setOffset(this.topPx, this.band);
    // The rows of the fields that are on screen, now that the blocks they are
    // in are where they will be seen. None is taken out under a finger.
    const box = this.rowsEl.getBoundingClientRect();
    this.fields.fill(this.rowsEl, f, box.top, box.bottom, this.dragging !== null);
    // The row of a field at the top edge, for `relayout`: by the time a
    // resize is heard of the browser has laid the old rows out at the new
    // width, and they are no longer where the reader saw them.
    const across = this.levels.any ? this.fields.rowAcross(this.rowsEl, box.top + this.band) : null;
    this.topField =
      across === null
        ? null
        : { byte: across.row.shown?.from ?? across.row.at, key: null, y: across.top - box.top, row: { key: headKey(across.key), item: across.row.item.key } };

    // Which rows are on screen, by the heights measured above: a row whose
    // top is inside the view is on screen, whatever of it is cut off below.
    // The first one starts above the edge by however much of it is hidden.
    let onScreen = 0;
    let y = -this.topPx;
    for (const h of real) {
      if (h === 0) break;
      if (y < this.viewH) onScreen++;
      y += h;
    }

    // Scrollbar thumb: as long a share of the track as the screen is of the
    // file, and as far down it as the view is through the file.
    const total = Math.max(1, this.ledger.totalHeight());
    const thumbH = Math.min(trackH, Math.max(24, Math.round((this.viewH / total) * trackH)));
    const limit = this.maxScrollY;
    const top = limit === 0 ? 0 : Math.round((Math.min(this.scrollY, limit) / limit) * (trackH - thumbH));
    this.thumb.style.height = `${thumbH}px`;
    this.thumb.style.transform = `translateY(${top}px)`;
    // To the end of the last row on screen, or of the structure that is closed
    // there.
    const lastRow = f.rows[Math.max(0, onScreen - 1)] ?? 0;
    const endBit = Math.min(f.len, this.nextOpenByte((lastRow + 1) * f.bpr)) * 8;
    this.onViewport({ startBit: f.start * 8, endBit });
    // After the rows have settled, so every box the arrows are measured
    // against is the box the browser drew. Costs nothing while the overlay is
    // switched off, which is what it is unless the reader asked for it.
    this.links.setWindow(f.start * 8, endBit, f.bpr);
    this.links.draw(() => this.overlayBox());
    this.learnOrigins();
  }

  render(): void {
    // A move draws once, when it has finished moving.
    // Construction and background document updates also reach here. Measuring
    // a detached or hidden grid gives it the wrong shape and builds cells that
    // will immediately be rebuilt when the view is shown through relayout().
    if (this.settling || this.away || this.el.hidden || !this.el.isConnected) return;
    const shown = this.cursorShown;
    const held = this.held;
    const still = held !== null && held.topRow === this.topRow && held.topPx === this.topPx;
    const steady = shown !== null && shown.topRow === this.topRow && shown.topPx === this.topPx && shown.cursor === this.cursor;
    this.drawing++;
    try {
      this.draw();
      this.cursorDrawn = this.cursorState.bitOffset;
      this.cursorSeen = this.cursorInView();
    } finally {
      this.drawing--;
    }
    // Only the outermost draw decides, once the rows have settled: one asked
    // for by a listener while this one was still drawing, and a reveal's
    // own, are part of this one.
    if (this.revealing || this.holdingStill || this.drawing > 0) return;
    // Chips that arrived since the change of level can have pushed what it held
    // down the screen, so it is put back.
    if (still) return void this.correct(held, held.from);
    this.held = null;
    // The height is only known once `draw` has measured it.
    if (((steady && shown.viewH === this.viewH) || this.following) && !this.cursorInView()) this.revealCursor();
    this.cursorShown = this.cursorInView() ? { topRow: this.topRow, topPx: this.topPx, cursor: this.cursor, viewH: this.viewH } : null;
  }

  private draw(): void {
    this.fitRows();
    this.learnRecords();
    this.takeFields();
    this.partColors.begin();
    const f = this.frame();
    // What each row will be tall once the browser has laid it out, from what
    // was put in it: its lines of chips and the headings above it. Zero for a
    // row past the end of the file.
    const heights = this.grid.write(f);
    const { widened, refont, trackH } = this.measure(f);
    if (widened || refont) {
      // Those rows were drawn against a column width that has just changed, so
      // how tall they came out says nothing about how tall they will be.
      if (widened) this.ledger.clearMeasured();
      this.draw();
      return;
    }
    // How tall each row actually came out. A row past the end of the file is
    // still a box with a minimum height, so the prediction is what says which
    // rows are there at all.
    const real = this.grid.heights(heights);
    if (this.settleHeights(real) && this.renormPasses < 3) {
      this.renormPasses++;
      this.draw();
      this.renormPasses--;
      return;
    }
    this.finish(real, trackH, f);
  }
}
