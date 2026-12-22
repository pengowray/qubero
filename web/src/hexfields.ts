// The structures of the hex view that are drawn as one row per field: the
// rows of each, kept between draws, and how a block of them is written.
//
// The rows are the listing's. `partItems` in `flatten.ts` walks one structure
// the way the listing walks the file, `planFields` in `fieldrows.ts` says
// which row draws each byte, and `drawItem` in `listingdraw.ts` draws the
// name, the value and the rest of a row as it does in the listing. What is
// added here is the row's address and its bytes, in the columns the address
// rows have them in.
//
// A block of rows is one element as tall as all of its rows, under the
// structure's heading. Only the rows near the screen are in it, each placed by
// its number, so a structure of fifty thousand fields costs what a screenful
// does. A row is never taken out while a finger is on the screen: the browser
// calls the touch off when the element under it goes.

import type { Doc } from "./doc.ts";
import type { HeadingFields, HexHeading } from "./computedfields.ts";
import { HEXLANES } from "./strings.ts";
import { tagged as el } from "./dom.ts";
import { FIELD_LINE_PX, FieldPlan, planFields, type FieldRow } from "./fieldrows.ts";
import { pathKey, PAGE, partItems, type FlatOptions, type Item, type ListingState, type TreeSource, type Window } from "./flatten.ts";
import { gutterText } from "./format.ts";
import { cellDraw, highlightBits, selectionBits, setText, type Bits, type GlyphSet } from "./hexcell.ts";
import type { Stretch } from "./hexzoom.ts";
import { drawItem, itemOpens, setLevel, settleValue, type DrawContext } from "./listingdraw.ts";
import { checkGap, type GapVerdict } from "./gapcheck.ts";

/** Rows drawn above and below the screen, so that a scroll has rows to show
 *  before the next draw. */
const OVERSCAN = 8;

/** The most structures whose rows are kept. Past this the ones furthest from
 *  the screen are let go, and are worked out again when they come back. */
/** A structure with more rows than this is read again a moment after an edit
 *  and not at once: reading 60,000 rows takes about 0.7 s, which is too long
 *  to wait for after each key. Its bytes show the edit straight away. */
export const LATER_ROWS = 2000;

export const PLANS_KEPT = 512;

/** What the view is showing, as far as a field row needs it. */
export type FieldsFrame = {
  readonly bpr: number;
  readonly len: number;
  readonly addrWidth: number;
  readonly cursor: number;
  readonly nibble: 0 | 1;
  readonly insertMode: boolean;
  readonly glyphs: GlyphSet;
  readonly selection: Bits | null;
  readonly highlight: readonly Bits[];
  readonly linked: Bits | null;
  /** Whether the bytes are tinted by the kind of field they are in. */
  readonly fields: boolean;
};

/** The rows kept for one structure. */
type Kept = {
  plan: FieldPlan;
  /** What the plan comes to, for telling whether a new one moves any row. */
  shape: string;
  /** Changes whenever the rows do, so a block drawn from an older plan is
   *  drawn again. */
  stamp: number;
  /** False once the file has changed since the rows were read. */
  fresh: boolean;
  pending: boolean;
  readonly zone: Stretch;
  readonly bpr: number;
};

type BodyEl = HTMLElement & { _fields?: HeadingFields | undefined; _key?: string; _owner?: string; _rows?: Map<number, RowEl> };
type RowEl = HTMLElement & { _row: number; _cells: HTMLElement[]; _item: Item; _addr: HTMLElement };

/** A press on a field row that is not on one of its bytes. */
export type FieldPress = {
  readonly head: HexHeading;
  readonly row: FieldRow;
  readonly index: number;
  /** What was pressed: the fold marker, one end of a list that is partly
   *  drawn, or the rest of the row. */
  readonly on: "fold" | "more" | "row";
};

export class HexFields {
  /** How the listing walks a part, given by the app. */
  opts: () => FlatOptions = () => ({});
  /** How tall a row is: one line, or two where the view is too narrow for the
   *  bytes and the value side by side. Set by the view. */
  rowPx = FIELD_LINE_PX;

  private readonly doc: Doc;
  private readonly src: TreeSource;
  private readonly kept = new Map<string, Kept>();
  private stamps = 0;
  /** How many items the plans hold between them, which counts against the
   *  listing's budget for structures that arrive open. */
  private items = 0;
  /** Which rows the reader has opened and shut in the hex view. The Listing
   *  tab keeps its own, so a fold shut here stays open there. */
  private open = new Set<string>();
  private closed = new Set<string>();
  private shown = new Map<string, Window>();
  private verdicts = new Map<string, GapVerdict>();

  constructor(doc: Doc) {
    this.doc = doc;
    this.src = {
      node: (path) => doc.templateNode(path),
      children: (path, from, to) => doc.templateChildren(path, from, to),
    };
  }

  private get state(): ListingState {
    return { open: this.open, closed: this.closed, shown: this.shown, bytes: new Set() };
  }

  /** The rows of a structure, or null when they have not been worked out. */
  planOf(key: string): FieldPlan | null {
    return this.kept.get(key)?.plan ?? null;
  }
  stampOf(key: string): number {
    return this.kept.get(key)?.stamp ?? 0;
  }

  /** Whether a structure's rows are known and are as the file is now. */
  isFresh(key: string, zone: Stretch, bpr: number): boolean {
    const k = this.kept.get(key);
    return k !== undefined && k.fresh && !k.pending && k.bpr === bpr && k.zone.from === zone.from && k.zone.to === zone.to;
  }

  /** Whether a structure's rows are known for the bytes it has now, and there
   *  are so many that reading them again takes long enough to notice. */
  isLarge(key: string, zone: Stretch, bpr: number): boolean {
    const k = this.kept.get(key);
    return k !== undefined && k.plan.rows.length > LATER_ROWS && k.bpr === bpr && k.zone.from === zone.from && k.zone.to === zone.to;
  }
  get anyLarge(): boolean {
    for (const k of this.kept.values()) if (k.plan.rows.length > LATER_ROWS) return true;
    return false;
  }

  get size(): number {
    return this.kept.size;
  }
  keys(): string[] {
    return [...this.kept.keys()];
  }

  /** The items whose offset counts the bytes a compressed run unpacks to,
   *  and not bytes of the file. */
  private readonly unpacked = new WeakSet<Item>();

  /**
   * Work out the rows of a structure, or work them out again. `zone` is its
   * bytes, cut at the end of the file. True when the structure has new rows:
   * the headings of the view hold the rows they were built with, so they have
   * to be built again even when the new rows are as many and as tall, or the
   * view goes on drawing the old values.
   */
  learn(head: HexHeading, zone: Stretch, bpr: number): boolean {
    const was = this.kept.get(head.key);
    if (was !== undefined) this.items -= was.plan.rows.length;
    const flat = partItems(this.src, this.state, this.opts(), { key: head.key, path: head.path, level: head.level }, this.items);
    // Rows that are still being read are not put in place of rows already
    // drawn, unless those are for other bytes than the structure has now.
    const moved = was !== undefined && (was.bpr !== bpr || was.zone.from !== zone.from || was.zone.to !== zone.to);
    if (was !== undefined && !moved && flat.pending && flat.items.every((i) => i.kind === "pending")) {
      this.items += was.plan.rows.length;
      was.pending = true;
      return false;
    }
    const plan = planFields(flat.items, zone, bpr);
    // The structure is still being read, so it may have rows later. It is not
    // recorded as having none.
    if (plan.rows.length === 0 && flat.pending) {
      this.kept.delete(head.key);
      return was !== undefined;
    }
    for (const r of plan.rows) if (!r.file) this.unpacked.add(r.item);
    const shape = shapeOf(plan);
    // Still being read, with the same rows as last time and no edit since:
    // the rows that are drawn stay, so the view is not laid out again on
    // every draw while it waits.
    if (was !== undefined && !moved && was.fresh && was.pending && flat.pending && was.shape === shape) {
      this.items += was.plan.rows.length;
      return false;
    }
    this.items += plan.rows.length;
    this.kept.set(head.key, { plan, shape, stamp: ++this.stamps, fresh: true, pending: flat.pending, zone, bpr });
    return true;
  }

  /** The file has changed, so every row may say something else now. */
  stale(): void {
    for (const [key, k] of this.kept) {
      k.fresh = false;
      // A structure that had no rows may have some now. Forgetting it lets the
      // view ask again.
      if (k.plan.rows.length === 0) this.kept.delete(key);
    }
    this.verdicts.clear();
  }

  /** Forget the rows of one structure. */
  drop(key: string): void {
    const k = this.kept.get(key);
    if (k === undefined) return;
    this.items -= k.plan.rows.length;
    this.kept.delete(key);
  }

  /** Forget the rows of every structure. What the reader opened in them is
   *  kept, for when one is drawn as its fields again. */
  forget(): void {
    this.kept.clear();
    this.items = 0;
  }

  /** Forget every structure, and what the reader opened in them: the file
   *  is read with another template. */
  clear(): void {
    this.kept.clear();
    this.items = 0;
    this.open = new Set();
    this.closed = new Set();
    this.shown = new Map();
    this.verdicts.clear();
  }

  /** Open or shut the structure a row is, as a press on its fold marker does
   *  in the listing. False for a row that does not open. */
  fold(row: FieldRow): boolean {
    const item = row.item;
    if (item.kind !== "row" || !itemOpens(item.node)) return false;
    const key = pathKey(item.path);
    if (item.open) {
      this.open.delete(key);
      this.closed.add(key);
    } else {
      this.open.add(key);
      this.closed.delete(key);
    }
    return true;
  }

  /** Draw another page of a list that is partly drawn, from the end a row
   *  stands for. */
  more(row: FieldRow): boolean {
    const item = row.item;
    if (item.kind !== "more") return false;
    this.shown.set(pathKey(item.path), item.side === "later" ? { from: item.from, to: item.to + PAGE } : { from: Math.max(0, item.from - PAGE), to: item.to });
    return true;
  }

  // ----- drawing -----

  /** What `drawItem` needs. Nothing a row of the hex view draws has a strip,
   *  a dump or a card under it. */
  private context(): DrawContext {
    return {
      doc: this.doc,
      segments: [],
      selected: null,
      nearest: null,
      bytes: new Set(),
      dumps: new Set(),
      dumpTops: new Map(),
      cards: new Set(),
      toggleCard: () => {},
      toggleSwitch: () => {},
      toggleBytes: () => {},
      toggleDump: () => {},
      verdict: (item) => {
        const known = this.verdicts.get(item.key);
        if (known !== undefined) return known;
        // A gap in what a compressed run unpacks to is not at its offset in
        // the file, so the file is not read there. The row is drawn with no
        // word about what the gap holds.
        if (this.unpacked.has(item)) return "too-large";
        const found = checkGap(this.doc, item.offsetBits, item.sizeBits);
        if (found !== "unread") this.verdicts.set(item.key, found);
        return found;
      },
      streams: new Set(),
      shown: true,
    };
  }

  /** Give a block its heading's rows and its height. The rows themselves are
   *  put in by `fill`, once the block is where it will be drawn. */
  place(body: HTMLElement, h: HexHeading | undefined): void {
    const b = body as BodyEl;
    const fields = h?.fields;
    if (b.hidden !== (fields === undefined)) b.hidden = fields === undefined;
    b._fields = fields;
    if (fields === undefined) return;
    b._key = h?.key ?? "";
    const height = `${fields.px}px`;
    if (b.style.height !== height) b.style.height = height;
    const two = fields.rowPx > FIELD_LINE_PX;
    if (b.classList.contains("hv-fields-two") !== two) b.classList.toggle("hv-fields-two", two);
  }

  /** The row of a field drawn across a height on screen: the key of the
   *  heading its block is under, the row, and where its top edge is. Null
   *  when no row of a field is drawn there. */
  rowAcross(root: HTMLElement, y: number): { readonly key: string; readonly row: FieldRow; readonly top: number } | null {
    for (const b of root.querySelectorAll<BodyEl>(".hv-fields")) {
      const fields = b._fields;
      if (fields === undefined || b.hidden || !b.isConnected) continue;
      const r = b.getBoundingClientRect();
      if (r.height === 0 || y < r.top || y >= r.bottom) continue;
      const block = fields.plan.blocks[fields.block];
      const i = Math.floor((y - r.top) / fields.rowPx);
      const row = block === undefined ? undefined : fields.plan.rows[block.from + i];
      if (row !== undefined) return { key: b._key ?? "", row, top: r.top + i * fields.rowPx };
    }
    return null;
  }

  /**
   * Put the rows that are on screen into every block that is drawn, and write
   * the cursor, the selection and the bytes into them.
   *
   * `top` and `bottom` are the edges of the screen. `keep` is true while a
   * finger is down, when no row is taken out.
   */
  fill(root: HTMLElement, f: FieldsFrame, top: number, bottom: number, keep: boolean): void {
    const bodies = root.querySelectorAll<BodyEl>(".hv-fields");
    if (bodies.length === 0) return;
    const context = this.context();
    const bpr = String(f.bpr);
    if (root.style.getPropertyValue("--hv-bpr") !== bpr) root.style.setProperty("--hv-bpr", bpr);
    // Every block is measured before any is written to, so the browser lays
    // the page out once.
    const live: { b: BodyEl; fields: HeadingFields; y: number }[] = [];
    for (const b of bodies) {
      const fields = b._fields;
      if (fields === undefined || b.hidden || !b.isConnected) {
        if (!keep && b._rows !== undefined && b._rows.size > 0) this.empty(b);
        continue;
      }
      live.push({ b, fields, y: b.getBoundingClientRect().top });
    }
    for (const { b, fields, y } of live) {
      const block = fields.plan.blocks[fields.block];
      if (block === undefined) continue;
      const owner = `${fields.stamp}#${fields.block}|${fields.rowPx}|${f.addrWidth}`;
      const rows = (b._rows ??= new Map());
      if (b._owner !== owner) {
        // Rows of another structure, or of this one as it was. Out of sight at
        // once, and out of the page when no finger is on it.
        for (const r of rows.values()) {
          if (keep) r.hidden = true;
          else r.remove();
        }
        rows.clear();
        if (!keep) for (const stale of [...b.children]) if ((stale as HTMLElement).hidden) stale.remove();
        b._owner = owner;
      }
      const count = block.to - block.from;
      const first = Math.max(0, Math.floor((top - y) / fields.rowPx) - OVERSCAN);
      const last = Math.min(count, Math.ceil((bottom - y) / fields.rowPx) + OVERSCAN);
      for (let i = first; i < last; i++) {
        let r = rows.get(i);
        const row = fields.plan.rows[block.from + i] as FieldRow;
        if (r === undefined) {
          r = this.build(context, row, block.from + i);
          r.style.top = `${i * fields.rowPx}px`;
          rows.set(i, r);
          b.append(r);
        } else settleValue(this.doc, r, row.item);
        this.paint(r, row, f);
      }
      if (keep) continue;
      for (const [i, r] of rows) {
        if (i >= first && i < last) continue;
        r.remove();
        rows.delete(i);
      }
    }
  }

  /** Take every row out of a block that is not drawn. */
  private empty(b: BodyEl): void {
    b.textContent = "";
    b._rows?.clear();
    delete b._owner;
  }

  /** Take out the rows that were left in while a finger was down. */
  sweep(root: HTMLElement): void {
    for (const stale of root.querySelectorAll<HTMLElement>(".hv-fields > [hidden]")) stale.remove();
  }

  /** One row: its address, its bytes, and what the listing draws for it. */
  private build(c: DrawContext, row: FieldRow, index: number): RowEl {
    const r = el("div", "hv-frow") as unknown as RowEl;
    r._row = index;
    r._item = row.item;
    r.dataset["row"] = String(index);
    const addr = el("span", "hv-addr");
    r._addr = addr;
    const hex = el("span", "hv-hex hv-fbytes");
    r._cells = [];
    if (row.shown !== null) {
      for (let off = row.shown.from; off < row.shown.to; off++) {
        const cell = document.createElement("span");
        cell.setAttribute("data-off", String(off));
        cell.setAttribute("data-pane", "hex");
        r._cells.push(cell);
        hex.append(cell);
      }
    } else if (row.below !== null) {
      hex.classList.add("hv-fbytes-below");
      hex.title = HEXLANES.bytesBelow;
    }
    else if (row.cut) {
      hex.classList.add("hv-fbytes-cut");
      hex.textContent = "…";
    }
    const item = drawItem(c, row.item, this.doc.lengthBits);
    setLevel(item, row.level);
    // A gap in what a compressed run unpacks to: the listing reads the file
    // at the gap's offset to say what is in it, and those are other bytes.
    if (!row.file && row.item.kind === "gap") for (const v of item.querySelectorAll(".rp-value")) v.textContent = "";
    // There is less room than in the listing, so a long name or value is cut
    // short. Its tooltip has all of it.
    for (const part of item.querySelectorAll<HTMLElement>(".rp-tree .rp-field, .rp-value")) if (part.title === "") part.title = part.textContent ?? "";
    r.append(addr, hex, item);
    return r;
  }

  /** Write what changes from one draw to the next: the bytes, and the marks
   *  of the cursor and the selection on them. */
  private paint(r: RowEl, row: FieldRow, f: FieldsFrame): void {
    const shown = row.shown;
    const from = shown?.from ?? row.below?.from ?? null;
    setText(r._addr, from === null ? " ".repeat(f.addrWidth) : gutterText(from, f.addrWidth));
    const on = shown !== null && f.cursor >= shown.from && f.cursor < shown.to;
    if (r.classList.contains("hv-frow-cur") !== on) r.classList.toggle("hv-frow-cur", on);
    if (shown === null) return;
    const read = this.doc.read(shown.from, shown.to - shown.from);
    const lost = read.unreadables ?? (read.unreadable ? [read.unreadable] : []);
    const kind = f.fields && row.item.kind === "row" ? row.item.node.kind : null;
    for (const [i, cell] of r._cells.entries()) {
      const off = shown.from + i;
      const unreadable = lost.some((u) => off >= u.at && off < u.at + u.len);
      const draw = cellDraw({
        off,
        len: f.len,
        binary: false,
        complete: read.complete || lost.length > 0,
        unreadable,
        byte: read.bytes[i] ?? 0,
        span: kind === null ? null : { kind, startsHere: i === 0 },
        hl: f.selection === null ? highlightBits(f.highlight, off) : [],
        sel: f.selection === null ? null : selectionBits(f.selection, off),
        link: f.linked,
        cursor: f.cursor,
        glyphs: f.glyphs,
        pane: "hex",
        nibble: f.nibble,
        insertMode: f.insertMode,
      });
      if (cell.style.backgroundImage !== draw.bits) cell.style.backgroundImage = draw.bits;
      if (draw.hexText !== null) setText(cell, draw.hexText);
      if (cell.className !== draw.hex) cell.className = draw.hex;
    }
  }

  /** The cell a byte is drawn in on a field row, or undefined. `within` is the
   *  row to look in, for a byte that two rows draw. */
  cellOf(root: HTMLElement, byte: number, within: HTMLElement | null = null): HTMLElement | undefined {
    for (const cell of (within ?? root).querySelectorAll<HTMLElement>(`.hv-fbytes > [data-off="${byte}"]`)) {
      if (cell.closest<HTMLElement>(".hv-frow")?.hidden !== true && cell.closest<HTMLElement>(".hv-fields")?.hidden !== true) return cell;
    }
    return undefined;
  }

  /** The row element for a row of a block that is drawn, or null. */
  rowEl(root: HTMLElement, fields: HeadingFields, index: number): HTMLElement | null {
    const block = fields.plan.blocks[fields.block];
    if (block === undefined) return null;
    for (const b of root.querySelectorAll<BodyEl>(".hv-fields")) {
      if (b.hidden || b._fields?.plan !== fields.plan || b._fields.block !== fields.block) continue;
      return b._rows?.get(index - block.from) ?? null;
    }
    return null;
  }

  /** The line of a row its bytes are on. */
  bytesOf(rowEl: HTMLElement): HTMLElement {
    return rowEl.querySelector<HTMLElement>(".hv-fbytes") ?? rowEl;
  }

  /** How far that line is below the top of the row: the name and the value are
   *  over the bytes in a row of two lines. */
  get bytesTop(): number {
    return this.rowPx - FIELD_LINE_PX;
  }

  /** What a press at an element of a field row is on, with the key of the
   *  heading its block is under. Null when the element is in no field row. */
  pressAt(at: Element): { readonly body: HTMLElement; readonly key: string; readonly fields: HeadingFields; readonly index: number; readonly row: FieldRow; readonly rowEl: HTMLElement } | null {
    const r = at.closest<RowEl>(".hv-frow");
    const b = r?.parentElement as BodyEl | null | undefined;
    const fields = b?._fields;
    if (r == null || b == null || fields === undefined) return null;
    const row = fields.plan.rows[r._row];
    return row === undefined || row.item !== r._item ? null : { body: b, key: b._key ?? "", fields, index: r._row, row, rowEl: r };
  }
}

/** What a plan comes to: how many rows it has, where they are cut into blocks
 *  and which bytes keep their address rows. Two plans that agree here take the
 *  same room and put every row at the same height. */
function shapeOf(plan: FieldPlan): string {
  return `${plan.rows.length};${plan.blocks.map((b) => `${b.at}:${b.to}`).join(",")};${plan.listed.map((l) => `${l.from}-${l.to}`).join(",")}`;
}
