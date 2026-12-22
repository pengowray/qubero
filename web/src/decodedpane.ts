// The decoded pane: what the bytes at the cursor decode to, beside the hex
// view on a wide window. See "The decoded pane" in docs/DESIGN.md.
//
// It shows one thing at a time, chosen by `decodedchoice.ts`: the unpacked
// bytes of a run as text, hex rows or a picture; a record list as a table; or
// the picture the file is. Each is one of the app's existing views
// (`TextView`, `HexView`, `TableView`, the content card), made new here over
// the right document. The file's own views in `main.ts` are never reused: their
// handlers take a number as an offset in the file, and an offset in an
// unpacked stream is not one.
//
// The pane never writes to the file. A stream's document refuses every edit
// (`Doc.refusesEdit`), and a table and a picture take no typing.
//
// Selection is linked both ways through `spacemap.ts`, which is the only
// place a decoded offset becomes file bits or the reverse.

import "./decodedpane.css";
import { cardKind, cardRead, drawCard, releaseCard, watchCard } from "./contentcard.ts";
import { CHOICE_WAIT, SNIFF_BYTES, choiceKey, textEncodingOf, type Choice } from "./decodedchoice.ts";
import { RESIDENT_BYTES, formatBytes, formatLimit, percentText, type Doc, type TemplateNode, type Unpacking } from "./doc.ts";
import { tagged as el } from "./dom.ts";
import type { Item } from "./flatten.ts";
import { HexView } from "./hexview.ts";
import { waitToOpen, type OpenStep } from "./openwait.ts";
import { countsLowBitFirst, decodedByte, fileBit, sameDecodedRanges, sameFileRanges, storedStart, streamsAlong, toDecoded, toStored, type DecodedRange, type FileBit, type FileRange, type SpaceChain, type SpaceLevel } from "./spacemap.ts";
import { DECODEDPANE, codecWords, refusedText } from "./strings.ts";
import { docPlaces } from "./tableplace.ts";
import { tablePlan, type TablePlan } from "./tableplan.ts";
import { TableView } from "./tableview.ts";
import { TextView } from "./textview.ts";
import { linkedFor } from "./viz/linked.ts";
import { goToField, type PickRoute } from "./viz/pick.ts";
import { litBox, readLayers } from "./viz/pixelgrid.ts";
import { pixelPlaces, type PixelPlaces } from "./viz/pixelgridmath.ts";
import { WAIT } from "./report/section.ts";

export { CHOICE_WAIT };

/** The narrowest the pane is drawn. Under this a table shows one column and
 *  text wraps every few words. */
export const PANE_MIN = 300;
/** The gutter on each side of the At cursor panel while the pane is open:
 *  where the band is drawn, and the handle that changes the pane's width.
 *  24 px so the handle is a target a pointer can hit. */
export const GUTTER = 24;
/** The share of the room the stored bytes and the pane have between them
 *  that the pane takes until the reader drags it. */
export const PANE_SHARE = 0.4;
/** Under this window width the pane is not offered at all: sixteen bytes a
 *  row and the narrowest pane do not fit beside even folded side panels. */
export const OFFER_MIN = 1000;

/**
 * Where the pane goes in a workspace. `room` is the width the stored bytes
 * and the pane share: the workspace less the rail, the At cursor panel and
 * the two gutters. `hexNeed` is what the hex view needs for sixteen bytes a
 * row. `kept` is the width the reader last dragged to, or null.
 */
export function paneLayout(room: number, hexNeed: number, kept: number | null): { readonly fits: boolean; readonly width: number } {
  const most = Math.floor(room - hexNeed);
  if (most < PANE_MIN) return { fits: false, width: 0 };
  const want = kept ?? Math.round(room * PANE_SHARE);
  return { fits: true, width: Math.max(PANE_MIN, Math.min(most, want)) };
}

/** Which side the link was last set from, and what it joins. Read by the
 *  tests, and by `main.ts` to draw the band. */
export type PaneLink = {
  /** The side the reader last picked or moved on. */
  readonly origin: "stored" | "decoded";
  readonly stored: readonly FileRange[];
  /** Bytes of the unpacked stream, or of a PNG's pixels. Empty for a table. */
  readonly decoded: readonly DecodedRange[];
  /** The table row, where the pane shows a table. */
  readonly row: number | null;
};

export type PaneHooks = {
  /** A pick in the pane: put the file's cursor on the bit `at` and mark all
   *  of `ranges`. `field` is a field of an unpacked stream for the At cursor
   *  panel to show, where the pick was of one. */
  readonly pickStored: (at: FileBit, ranges: readonly FileRange[], field: readonly number[] | null) => void;
  /** Open what the pane shows as a tab of its own. */
  readonly openStream: (path: readonly number[]) => void;
  readonly openTable: (path: readonly number[]) => void;
  /** The status line, for an edit the pane refused. */
  readonly say: (text: string) => void;
  /** Bytes of the shown stream arrived. */
  readonly arrived: () => void;
  /** The mark on either side may have moved: draw the band again. */
  readonly marked: () => void;
  readonly close: () => void;
};

type Shown = {
  /** Mark what these bits of the file made, and scroll to it when `reveal`.
   *  Returns the decoded bytes marked and the table row, for the link. */
  mark(ranges: readonly FileRange[], reveal: boolean): { decoded: readonly DecodedRange[]; row: number | null };
  /** Where the mark is on screen, or null when it is out of view. */
  markBox(): DOMRect | null;
  /** The file was edited: read again, in place. `node` is the field as it is
   *  now. Answers once what is on screen is of the file as it is then, or
   *  false when the content has to be built from the start. */
  refresh(node: TemplateNode | null): boolean | Promise<boolean>;
  relayout(): void;
  destroy(): void;
};

/** A state of the file as this pane reads it: after this many edits, by the
 *  template it was given this many templates in. */
type Reading = { readonly edits: number; readonly templates: number };

const sameReading = (a: Reading, b: Reading): boolean => a.edits === b.edits && a.templates === b.templates;

/** Whether two choices with the same key can be drawn by the same view: the
 *  field is still packed the same way and has the same name. */
function sameKind(a: Choice | null, b: Choice | null): boolean {
  if (a === null || b === null || a.kind === "picture" || b.kind === "picture") return a?.kind === b?.kind;
  const [m, n] = [a.node, b.node];
  return m.type === n.type && m.codec_kind === n.codec_kind && m.refused === n.refused && m.name === n.name && m.held?.name === n.held?.name;
}

/** The type of a run its archive stored as it is. The core names a run's type
 *  by its codec, and this codec changes nothing. Not told by `codec_kind`,
 *  which is `stored` for the sectors of an OLE stream too, in whatever order
 *  the file keeps them. */
const STORED_AS_IS = "stored";

const hasMark = (link: PaneLink): boolean => link.decoded.length > 0 || link.row !== null;

const NO_MARK = { decoded: [] as readonly DecodedRange[], row: null };

/** An unpacked stream longer than this is read again only once the typing has
 *  stopped for `REREAD_MS`: every edit has it unpacked again from the start. */
const REREAD_SOON_BYTES = 4 * 1024 * 1024;
const REREAD_MS = 400;
/** How long the bytes at the cursor may take before the pane says so. */
const WAIT_MS = 300;
/** How long the pane shows content from before an edit as if nothing were the
 *  matter. A picture is decoded again 300 ms after the last key, and one that
 *  went pale after every key would flicker. */
const LATE_MS = 1000;

/** A key that would change something in an editor. */
function editsWith(e: KeyboardEvent): boolean {
  if (e.ctrlKey || e.metaKey) return ["z", "y", "x", "v"].includes(e.key.toLowerCase());
  return !e.altKey && (e.key === "Delete" || e.key === "Backspace" || (e.key.length === 1 && e.key !== " "));
}

/** The part of `box` inside `frame`, or null when none of it is. */
function clipped(box: DOMRect, frame: DOMRect): DOMRect | null {
  const top = Math.max(box.top, frame.top);
  const bottom = Math.min(box.bottom, frame.bottom);
  const left = Math.max(box.left, frame.left);
  const right = Math.min(box.right, frame.right);
  return bottom > top && right > left ? new DOMRect(left, top, right - left, bottom - top) : null;
}

/** The box round every element of `list` that has one. */
function union(list: Iterable<Element>): DOMRect | null {
  let out: DOMRect | null = null;
  for (const e of list) {
    const r = e.getBoundingClientRect();
    if (r.width === 0 && r.height === 0) continue;
    if (out === null) out = r;
    else {
      const left = Math.min(out.left, r.left);
      const top = Math.min(out.top, r.top);
      out = new DOMRect(left, top, Math.max(out.right, r.right) - left, Math.max(out.bottom, r.bottom) - top);
    }
  }
  return out;
}

export class DecodedPane {
  /** The pane itself. `main.ts` puts it after the At cursor panel. */
  readonly el: HTMLElement;
  private readonly name: HTMLElement;
  private readonly note: HTMLElement;
  private readonly openButton: HTMLButtonElement;
  private readonly body: HTMLElement;

  private key = "none";
  private choice: Choice | null = null;
  private shown: Shown | null = null;
  /** Counts the contents built, so a stream that opens after the cursor has
   *  left its structure is dropped. */
  private made = 0;
  /** The reading of the file the choice was made in. */
  private wanted: Reading;
  /** The reading of the file that what is on screen was read from, or null
   *  while there is nothing up yet. Set by `finished` and nowhere else. */
  private drawn: Reading | null = null;
  /** The content, by `made`, that is being read again, or 0. */
  private rereading = 0;
  /** Asked to read again while that was going on. */
  private rereadAfter = false;
  private rereadTimer = 0;
  private lateTimer = 0;
  /** The cursor was moved on the stored side, and what it leads to has not
   *  been scrolled to yet. */
  private toReveal = false;
  /** The last move was a pick in the pane. See `holdsPick`. */
  private held = false;
  /** True while a pick in the pane is moving the file's cursor, so the move
   *  is not taken for the reader moving on the stored side. */
  private picking = false;
  /** What the stored side last asked to be marked, kept so that content
   *  which arrives later can be marked with it. */
  private asked: readonly FileRange[] = [];
  private current: PaneLink | null = null;
  /** The pick whose stored bits the map did not have yet, to be asked again
   *  when more of the file has loaded. */
  private unmapped: (() => void) | null = null;
  /** For a PNG's picture: the pixel the stored cursor leads to, as the field
   *  the pixel grid lights. See `selectionOverride`. */
  private pixel: { readonly path: readonly number[]; readonly startBit: number; readonly endBit: number } | null = null;

  constructor(
    private readonly doc: Doc,
    private readonly hooks: PaneHooks,
  ) {
    this.wanted = this.now();
    this.name = el("b", "dp-name", DECODEDPANE.name);
    this.note = el("span", "dp-note");
    this.openButton = el("button", "dp-open", DECODEDPANE.openTab);
    this.openButton.type = "button";
    this.openButton.hidden = true;
    this.openButton.addEventListener("click", () => {
      const c = this.choice;
      if (c === null || c.kind === "picture") return;
      if (c.kind === "stream") this.hooks.openStream(c.path);
      else this.hooks.openTable(c.path);
    });
    const close = el("button", "panel-toggle");
    close.type = "button";
    close.title = DECODEDPANE.close;
    close.setAttribute("aria-label", DECODEDPANE.close);
    close.setAttribute("aria-expanded", "true");
    close.append(el("span", "panel-chevron", "\u25be"));
    close.addEventListener("click", () => this.hooks.close());
    const bar = el("header", "dp-bar");
    bar.append(close, this.name, this.note, this.openButton);
    this.body = el("div", "dp-body");
    this.el = el("section", "decoded");
    this.el.setAttribute("aria-label", DECODEDPANE.name);
    // So that a press anywhere in the pane takes the keyboard from the stored
    // bytes, where the next key would be an edit.
    this.el.tabIndex = -1;
    this.el.append(bar, this.body);
    this.el.hidden = true;
    // The text and hex views refuse their own edit keys. This is for the
    // rest: undo and paste over any content, and typing over a table or a
    // picture.
    this.el.addEventListener("keydown", (e) => {
      if (e.defaultPrevented || !editsWith(e) || (e.target instanceof HTMLElement && e.target.matches("input, select, textarea"))) return;
      e.preventDefault();
      this.hooks.say(DECODEDPANE.readOnly);
    });
    this.say(DECODEDPANE.nothing, "dp-empty");
  }

  private now(): Reading {
    return { edits: this.doc.editCount, templates: this.doc.templateCount };
  }

  /**
   * Whether what is on screen is of the file as it is now, read by the
   * template it has now. This is the only thing that decides it. Until it is
   * true nothing is marked and no pick is taken, since the offsets on screen
   * are of the bytes before the change.
   */
  get isCurrent(): boolean {
    return this.drawn !== null && sameReading(this.drawn, this.now());
  }

  /** Whether the choice of what to show was made for the file as it is now.
   *  False once there has been an edit or another template, until `setChoice`
   *  is called: a choice that has to wait for bytes is still to be made. */
  get isChosen(): boolean {
    return sameReading(this.wanted, this.now());
  }

  /** Whether the reader's last move was a pick in the pane. What it shows then
   *  stays, whatever structure the pick sent the file's cursor into, through
   *  edits and undos too, until the cursor is moved on the stored side. The
   *  fields of another template are not the ones that were picked in. */
  get holdsPick(): boolean {
    return this.held && this.wanted.templates === this.doc.templateCount;
  }

  /** Whether the last mark made was of a pick in the pane, whether or not the
   *  file has changed since. */
  get marksPick(): boolean {
    return this.current?.origin === "decoded";
  }

  /** Whether what is up is from before a change made just now, and is about to
   *  be read again. */
  get isRereading(): boolean {
    return this.shown !== null && !this.isCurrent && !this.el.classList.contains("is-late");
  }

  /** What joins the two sides now, or null when nothing does. */
  get link(): PaneLink | null {
    return this.isCurrent ? this.current : null;
  }

  /** The key of what is shown: `stream:0.0.1.14`, `table:24.6`, `picture`,
   *  `none`. */
  get showing(): string {
    return this.key;
  }

  /** The field the pane's content is of. */
  get path(): readonly number[] {
    return this.choice === null || this.choice.kind === "picture" ? [] : this.choice.path;
  }

  /** True while a pick in the pane is moving the file's cursor. */
  get isPicking(): boolean {
    return this.picking;
  }

  /** Whether the pane has the keyboard. */
  get hasFocus(): boolean {
    return this.el.contains(document.activeElement);
  }

  /** A line of words in place of content. */
  private say(text: string, cls = "dp-state"): void {
    const was = this.body.firstElementChild;
    if (was?.className === cls && was.textContent === text) return;
    this.body.replaceChildren(el("p", cls, text));
  }

  private heading(name: string, note: string, canOpen: boolean): void {
    this.name.textContent = name;
    this.name.title = name;
    this.note.textContent = note;
    this.note.title = note;
    this.openButton.hidden = !canOpen;
  }

  /**
   * Show what `choice` names, found in the file as it is now. The same choice
   * as before changes nothing, so moving the cursor inside one structure
   * builds nothing and reads nothing. After an edit or an undo the same
   * content is read again in place. Another template names other fields by the
   * same paths, so after one the content is built from the start.
   */
  setChoice(choice: Choice | null): void {
    this.known();
    const now = this.now();
    const changed = !sameReading(this.wanted, now);
    if (this.wanted.templates !== now.templates) {
      this.held = false;
      return this.build(choice);
    }
    if (choiceKey(choice) !== this.key) return this.build(choice);
    if (!changed) {
      this.choice = choice;
      return;
    }
    // A stream that would not unpack may do so now.
    if (choice !== null && (this.shown === null || !sameKind(this.choice, choice))) return this.build(choice);
    this.choice = choice;
    this.wanted = now;
    if (choice === null) return this.finished(now);
    this.current = null;
    this.unmapped = null;
    this.behind();
    clearTimeout(this.rereadTimer);
    if (this.long) this.rereadTimer = window.setTimeout(() => void this.reread(), REREAD_MS);
    else void this.reread();
  }

  /** Read the content again in place, one reading at a time: an edit made
   *  meanwhile has it read once more after this one, so that content which
   *  takes longer to read than a key takes to press still changes. */
  private async reread(): Promise<void> {
    const made = this.made;
    if (this.rereading === made) {
      this.rereadAfter = true;
      return;
    }
    this.rereading = made;
    do {
      this.rereadAfter = false;
      const of = this.wanted;
      const { choice, shown } = this;
      if (choice === null || shown === null) break;
      const same = await Promise.resolve(shown.refresh(choice.kind === "picture" ? null : choice.node)).catch(() => false);
      if (this.made !== made) return;
      if (same) this.finished(of);
      else {
        // The new content starts where the old one was scrolled to, where it
        // is a table still.
        const top = this.body.querySelector(".tbl-scroll")?.scrollTop ?? 0;
        this.build(this.choice);
        const next = this.body.querySelector(".tbl-scroll");
        if (next !== null) next.scrollTop = top;
        return;
      }
    } while (this.rereadAfter);
    this.rereading = 0;
  }

  /** What is on screen was read from this reading of the file. Called when the
   *  content is up, or the words that say why there is none, and never when
   *  the reading of it has only begun. */
  private finished(of: Reading): void {
    this.drawn = of;
    if (!this.isCurrent) return;
    clearTimeout(this.lateTimer);
    this.lateTimer = 0;
    this.el.classList.remove("is-late");
    this.markFrom(this.asked);
    this.hooks.marked();
  }

  /** The content is from before a change. It stays up, and goes pale if it is
   *  still up a while later. */
  private behind(): void {
    if (this.lateTimer !== 0 || this.shown === null) return;
    this.lateTimer = window.setTimeout(() => {
      this.lateTimer = 0;
      if (this.isCurrent) return;
      this.el.classList.add("is-late");
      this.hooks.marked();
    }, LATE_MS);
  }

  /** What the cursor is on is not known yet, since its bytes are being read.
   *  Content that is up stays. With none up, the pane says after a moment that
   *  it is loading, and not that there is nothing. */
  waiting(): void {
    if (!this.isChosen) this.behind();
    if (this.key !== "none" || this.waitTimer !== 0) return;
    this.waitTimer = window.setTimeout(() => this.say(DECODEDPANE.loadingCursor), WAIT_MS);
  }

  private waitTimer = 0;

  private known(): void {
    if (this.waitTimer === 0) return;
    clearTimeout(this.waitTimer);
    this.waitTimer = 0;
    this.say(DECODEDPANE.nothing, "dp-empty");
  }

  /** Whether what is shown is too long to unpack again for every key. */
  private long = false;

  private build(choice: Choice | null): void {
    clearTimeout(this.rereadTimer);
    clearTimeout(this.lateTimer);
    this.lateTimer = 0;
    this.el.classList.remove("is-late");
    const focused = this.hasFocus;
    this.shown?.destroy();
    this.shown = null;
    this.rereadAfter = false;
    this.long = false;
    this.key = choiceKey(choice);
    this.choice = choice;
    this.wanted = this.now();
    this.drawn = null;
    this.current = null;
    this.toReveal = true;
    this.pixel = null;
    this.unmapped = null;
    const made = ++this.made;
    if (choice === null) this.showNothing();
    else if (choice.kind === "table") this.showTable(choice.path, choice.node);
    else if (choice.kind === "picture") this.showPicture();
    else this.showStream(choice.path, choice.node, made);
    // The element that had the keyboard may have gone with the old content.
    // The keyboard stays in the pane, where a key edits nothing.
    if (focused && !this.hasFocus) this.el.focus();
    this.hooks.marked();
  }

  private showNothing(): void {
    this.heading(DECODEDPANE.name, "", false);
    this.say(DECODEDPANE.nothing, "dp-empty");
    this.finished(this.wanted);
  }

  /** Mark what these bits of the file made. `moved` is true for a move of the
   *  cursor on the stored side, which is also scrolled to; an edit or an
   *  arriving byte only marks. */
  fileMoved(ranges: readonly FileRange[], moved: boolean): void {
    if (this.picking) return;
    this.asked = ranges;
    this.unmapped = null;
    if (moved) {
      this.toReveal = true;
      this.held = false;
    }
    this.markFrom(ranges);
  }

  /** More of the file loaded with no move on either side: finish what waited
   *  for it. */
  arrived(): void {
    if (!this.isCurrent) return;
    if (this.unmapped !== null) this.unmapped();
    else if (this.current?.origin !== "decoded") this.markFrom(this.asked);
  }

  /** Mark what these bits made, and scroll to it when a move is still owed
   *  that: the content may have been read again since, or the record of which
   *  bits made what may have been loading. */
  private markFrom(ranges: readonly FileRange[]): void {
    if (!this.isCurrent) return;
    const got = this.shown?.mark(ranges, this.toReveal) ?? NO_MARK;
    const next: PaneLink = { origin: "stored", stored: ranges, decoded: got.decoded, row: got.row };
    const was = this.current;
    this.current = next;
    if (hasMark(next)) this.toReveal = false;
    this.el.classList.toggle("is-unmarked", !hasMark(next));
    if (was === null || was.origin !== "stored" || was.row !== next.row || !sameFileRanges(was.stored, next.stored) || !sameDecodedRanges(was.decoded, next.decoded)) this.hooks.marked();
  }

  /** A pick in the pane: move the file's cursor to the bits that made it. */
  private picked(stored: readonly FileRange[], decoded: readonly DecodedRange[], row: number | null, start: FileBit | null = null, field: readonly number[] | null = null): void {
    const at = start ?? stored[0]?.startBit;
    if (!this.isCurrent || at === undefined) return;
    this.current = { origin: "decoded", stored, decoded, row };
    this.held = true;
    this.toReveal = false;
    this.el.classList.remove("is-unmarked");
    this.asked = stored;
    this.picking = true;
    try {
      this.hooks.pickStored(at, stored, field);
    } finally {
      this.picking = false;
    }
    this.hooks.marked();
  }

  /** Where the decoded mark is on screen, for the band. */
  markBox(): DOMRect | null {
    // The text view draws its own caret with or without a mark, and a band to
    // that would join bytes to text they did not make. A picture's lit pixel
    // is its own mark: a JPEG's is not in the link.
    if (this.current === null || (this.choice?.kind === "stream" && !hasMark(this.current))) return null;
    const box = this.shown?.markBox() ?? null;
    return box === null ? null : clipped(box, this.body.getBoundingClientRect());
  }

  /** The pane changed size, or came back on screen. */
  relayout(): void {
    this.shown?.relayout();
  }

  /** The tab closed. */
  destroy(): void {
    clearTimeout(this.waitTimer);
    this.build(null);
    clearTimeout(this.lateTimer);
  }

  // ---- a table ----

  private showTable(path: readonly number[], node: TemplateNode): void {
    const plan: TablePlan | null = tablePlan(this.doc, node);
    if (plan === null) return this.showNothing();
    this.heading(node.name, DECODEDPANE.table, true);
    const view = new TableView(this.doc, plan, { title: node.name, places: docPlaces(this.doc, path) });
    this.body.replaceChildren(view.el);
    view.shown();
    const shape = (n: TemplateNode): string => [n.offset_bits, n.size_bits, n.child_count, n.type].join();
    // The rows are fields of the file, and `TableView` sends a pick only for
    // a row whose bytes are in the file's own space.
    view.onPick = ({ startBit, endBit }) => {
      this.picked([{ startBit: fileBit(startBit), endBit: fileBit(endBit) }], [], view.rowFor(startBit));
    };
    view.onFactPick = (at) => {
      const n = this.doc.templateNode(at);
      if (n.status !== "ok" || n.node.space !== 0) return;
      this.picked([{ startBit: fileBit(n.node.offset_bits), endBit: fileBit(n.node.offset_bits + n.node.size_bits) }], [], null);
    };
    this.shown = {
      mark: (ranges) => {
        const first = ranges[0];
        const row = first === undefined ? null : view.rowFor(first.startBit);
        if (first === undefined || row === null) view.clearSelection();
        else view.setBit(first.startBit);
        return { decoded: [], row };
      },
      markBox: () => {
        const scroller = view.el.querySelector(".tbl-scroll");
        const box = union(view.el.querySelectorAll(".tbl-row.is-on"));
        return box === null || scroller === null ? null : clipped(box, scroller.getBoundingClientRect());
      },
      // The table listens to the document itself, and reads its rows and its
      // headings again. An edit that moved the list or changed how many items
      // it has needs a new table, at the same place.
      refresh: (now) => now === null || shape(now) === shape(node),
      relayout: () => view.shown(),
      destroy: () => view.destroy(),
    };
    this.finished(this.wanted);
  }

  // ---- the picture the file is ----

  private showPicture(): void {
    this.heading(this.doc.name, DECODEDPANE.filePicture, false);
    const host = el("div", "dp-picture");
    host.tabIndex = 0;
    this.body.replaceChildren(host);
    const item: Extract<Item, { kind: "card" }> = { kind: "card", key: "card:image", section: -1, depth: 0, offsetBits: 0, sizeBits: 0, card: "image", path: [] };
    // A click on the picture is a pick in the pane, wherever the bits behind
    // it are. Sent through the file's own tab it would be taken for a move on
    // the stored side, and the pane would show what the cursor landed in.
    const route: PickRoute = {
      field: (pick) => {
        if (this.pickedField(pick)) return;
        const n = this.doc.templateNode(pick.path);
        if (n.status === "ok" && n.node.space === 0) this.pickedBits([pick], pick.path);
        else goToField(this.doc, pick);
      },
      bits: (ranges) => this.pickedBits(ranges, null),
    };
    const draw = (): void => host.replaceChildren(drawCard(this.doc, item, true, route));
    draw();
    const stop = watchCard(this.doc, (what) => {
      if (what === "state") draw();
      this.hooks.marked();
    });
    this.shown = {
      mark: (ranges) => this.markPixels(ranges),
      markBox: () => litBox(host),
      refresh: async () => {
        await cardRead(this.doc);
        return true;
      },
      relayout: () => {},
      destroy: stop,
    };
    this.finished(this.wanted);
  }

  /** A pick of bits of the file itself, from a picture whose data is in the
   *  file: a JPEG's scan. */
  private pickedBits(ranges: readonly { readonly startBit: number; readonly endBit: number }[], field: readonly number[] | null): void {
    this.picked(ranges.map((r) => ({ startBit: fileBit(r.startBit), endBit: fileBit(r.endBit) })), [], null, null, field);
  }

  /** A PNG's list of pixels, where each is in the unfiltered rows, and the
   *  spaces between those and the file. Null for any other picture, and while
   *  they are being read. */
  private pixels(): { readonly list: TemplateNode; readonly places: PixelPlaces; readonly chain: SpaceChain } | null {
    if (this.doc.template !== "png") return null;
    const layers = readLayers(this.doc);
    const png = layers === WAIT ? null : layers.png;
    const list = png?.pixels ?? null;
    if (png === null || list === null || list.child_count === 0) return null;
    const places = pixelPlaces(png.header);
    const chain = this.chainTo(list.path);
    return chain === null || places === null ? null : { list, places, chain };
  }

  /** Pixel `i` as a field of the unfiltered rows. */
  private pixelField(px: { readonly list: TemplateNode; readonly places: PixelPlaces }, i: number): typeof this.pixel {
    const at = px.places.bitsOf(i);
    return at === null ? null : { path: [...px.list.path, i], startBit: px.list.offset_bits + at.startBit, endBit: px.list.offset_bits + at.endBit };
  }

  private markPixels(ranges: readonly FileRange[]): { decoded: DecodedRange[]; row: number | null } {
    const px = this.pixels();
    const decoded = px === null ? [] : toDecoded(px.chain, ranges);
    const first = decoded[0];
    let pixel: typeof this.pixel = null;
    if (px !== null && first !== undefined) {
      const i = px.places.pixelAt(first.start * 8 - px.list.offset_bits);
      if (i !== null) pixel = this.pixelField(px, i);
    }
    this.pixel = pixel;
    // The grid lights the field the shared selection names. A JPEG's scan is
    // in the file, so `main.ts` publishes its fields as it always did.
    if (px !== null) linkedFor(this.doc).publish({ selection: pixel });
    return { decoded, row: null };
  }

  /**
   * The field the pixel grid should light in place of the field at the
   * cursor, or undefined to leave the cursor's field. A PNG pixel is a field
   * of the unfiltered rows, which the file's cursor is never in, so the pane
   * works out which pixel the cursor's bits made and names it here.
   */
  selectionOverride(): { readonly path: readonly number[]; readonly startBit: number; readonly endBit: number } | null | undefined {
    if (this.el.hidden || this.choice?.kind !== "picture" || this.doc.template !== "png") return undefined;
    return this.pixel;
  }

  /**
   * A click on a field of an unpacked stream, from the pixel grid: a PNG
   * pixel or one of its rows. True when the pane took it, having sent the
   * file's cursor to the bits that made it.
   */
  pickedField(pick: { readonly path: readonly number[]; readonly startBit: number; readonly endBit: number }): boolean {
    if (this.el.hidden || this.choice?.kind !== "picture") return false;
    const px = this.pixels();
    if (px === null) return false;
    const under = px.list.path.every((s, i) => pick.path[i] === s) && pick.path.length > px.list.path.length;
    // The same places the other direction goes by, so that a pixel picked here
    // is the one lit when the cursor is put on its bits.
    const pixel = under ? this.pixelField(px, pick.path[px.list.path.length] ?? 0) : null;
    const { startBit, endBit } = pixel ?? pick;
    // A row of the picture is a field of the filtered rows, one stream
    // further out than the pixels, so its bits go through that chain.
    const chain = under ? px.chain : this.chainTo(pick.path);
    if (chain === null || chain.levels.length === 0) return false;
    const at: DecodedRange[] = [{ start: decodedByte(Math.floor(startBit / 8)), end: decodedByte(Math.ceil(endBit / 8)) }];
    const stored = toStored(chain, at);
    if (stored.length === 0) return false;
    this.pixel = pixel ?? { path: pick.path, startBit, endBit };
    linkedFor(this.doc).publish({ selection: this.pixel });
    this.picked(stored, under ? at : toDecoded(px.chain, stored), null, storedStart(chain, at), pick.path);
    return true;
  }

  // ---- an unpacked stream ----

  private spaceOf(at: readonly number[]): number | null {
    const n = this.doc.templateNode(at);
    return n.status === "ok" ? n.node.space : null;
  }

  /** The spaces between the file and the field at `path`, or null while one
   *  of them is not open yet. */
  private chainTo(path: readonly number[]): SpaceChain | null {
    const streams = streamsAlong({ spaceOf: (at) => this.spaceOf(at) }, path);
    if (streams === null) return null;
    const levels: SpaceLevel[] = [];
    for (const at of streams) {
      const opened = this.doc.openSpace(at);
      if (opened === null || !("lengthBytes" in opened)) return null;
      const run = this.doc.templateNode(at);
      levels.push(levelOf(opened, run.status === "ok" ? run.node.type : ""));
    }
    const lowBitFirst = this.lowBitFirst(streams);
    return lowBitFirst === null ? null : { levels, lowBitFirst };
  }

  private lowBitFirst(streams: readonly (readonly number[])[]): boolean | null {
    const read = (at: readonly number[]): TemplateNode | null | "wait" => {
      const n = this.doc.templateNode(at);
      return n.status === "ok" ? n.node : n.status === "pending" || n.status === "working" ? "wait" : null;
    };
    return countsLowBitFirst(
      {
        lastField: (at) => {
          const run = read(at);
          return run === null || run === "wait" ? run : run.child_count === 0 ? null : read([...at, run.child_count - 1]);
        },
      },
      streams,
    );
  }

  private showStream(path: readonly number[], node: TemplateNode, made: number): void {
    const of = this.wanted;
    /** The words that stand in for content, with nothing more to come. */
    const instead = (text: string): void => {
      this.say(text);
      this.finished(of);
    };
    const name = node.held?.name ?? node.name;
    this.heading(name, "", false);
    const why = (tag: string): string => (tag === "failed" && node.type !== "" ? DECODEDPANE.damaged(name, node.type) : DECODEDPANE.refused(name, refusedText(tag)));
    if (node.refused !== null) {
      instead(why(node.refused));
      return;
    }
    this.say(DECODEDPANE.loading(name));
    const live = (): boolean => this.made === made;
    const ask = (): OpenStep<Doc | { readonly refused: string } | null> => {
      const r = this.doc.openSpace(path);
      if (r !== null && "working" in r) return { kind: "working", unpacking: r.unpacking };
      if (r !== null && "pending" in r) return { kind: "pending", chunks: r.pending, unpacking: r.unpacking };
      return { kind: "done", value: r };
    };
    let last: Unpacking | null = null;
    const progress = (u: Unpacking | null): void => {
      last = u ?? last;
      if (last === null) this.say(DECODEDPANE.loading(name));
      else this.say(DECODEDPANE.unpacking(name, percentText(last.read_bits, last.run_bits), last.unpacked_bytes > 0 ? formatBytes(last.unpacked_bytes) : null));
    };
    // The pane's own wait, apart from the one Open unpacked keeps, so neither
    // ends the other.
    waitToOpen(
      ask(),
      ask,
      (chunks) => this.doc.fileChunks(chunks),
      {
        live,
        working: progress,
        loading: progress,
        done: (opened) => {
          if (opened === null) instead(DECODEDPANE.failed(name, DECODEDPANE.notOpened));
          else if ("refused" in opened) instead(why(opened.refused));
          else void this.streamOpened(path, node, name, opened, made, of);
        },
        lost: () => instead(DECODEDPANE.failed(name, DECODEDPANE.tooMuchAtOnce(formatLimit(RESIDENT_BYTES)))),
        failed: (error) => instead(DECODEDPANE.failed(name, error instanceof Error ? error.message : String(error))),
      },
      { limit: this.doc.roundLimit() },
    );
  }

  private async streamOpened(path: readonly number[], node: TemplateNode, name: string, stream: Doc, made: number, of: Reading): Promise<void> {
    const out = codecWords(node.codec_kind).out;
    stream.onRefuseEdit = () => this.hooks.say(DECODEDPANE.readOnly);
    if (stream.lengthBytes === 0) {
      this.heading(name, "", true);
      this.say(DECODEDPANE.empty(name));
      return this.finished(of);
    }
    const picture = stream.recognised && cardKind(stream.template) !== null;
    let encoding: string | null = null;
    if (!picture) {
      encoding = await sniff(stream);
      if (this.made !== made) return;
    }
    // The spaces from the file down to this stream. A run inside another
    // stream is reached through that one.
    // Kept while the content is of the same reading of the file, since finding
    // them asks about every field on the way down.
    let known: { readonly of: Reading; readonly chain: SpaceChain } | null = null;
    const chain = (): SpaceChain | null => {
      if (known === null || !sameReading(known.of, this.now())) {
        const of = this.now();
        const outer = this.chainTo(path);
        const streams = streamsAlong({ spaceOf: (at) => this.spaceOf(at) }, path);
        if (outer === null || streams === null) return null;
        const lowBitFirst = this.lowBitFirst([...streams, path]);
        // Not kept while the order is unknown: it is asked again when more of
        // the file has loaded.
        if (lowBitFirst === null) return null;
        known = { of, chain: { levels: [...outer.levels, levelOf(stream, node.type)], lowBitFirst } };
      }
      return known.chain;
    };
    const decodedOf = (ranges: readonly FileRange[]): DecodedRange[] => {
      const c = chain();
      return c === null ? [] : toDecoded(c, ranges);
    };
    /** The whole run in the file: what a byte is linked to when its codec
     *  keeps no record of which bits made which bytes, and until that record
     *  has been read. */
    const run = (): FileRange[] => {
      const now = this.choice?.kind === "stream" ? this.choice.node : node;
      return [{ startBit: fileBit(now.offset_bits), endBit: fileBit(now.offset_bits + now.size_bits) }];
    };
    const pick = (start: number, end: number): void => {
      // A view also moves its cursor by itself, when an edit has left the
      // stream shorter. Only a move made with the keyboard or the pointer in
      // the pane may move the file's cursor.
      if (!this.isCurrent || !this.hasFocus) return;
      // Past the last character is the last byte.
      const from = Math.min(start, stream.lengthBytes - 1);
      const decoded: DecodedRange[] = [{ start: decodedByte(from), end: decodedByte(Math.min(stream.lengthBytes, Math.max(end, from + 1))) }];
      const storedNow = (): FileRange[] => {
        const c = chain();
        return c === null ? [] : toStored(c, decoded);
      };
      const startBit = (): FileBit | null => {
        const c = chain();
        return c === null ? null : storedStart(c, decoded);
      };
      const stored = storedNow();
      this.unmapped = null;
      this.picked(stored.length > 0 ? stored : run(), decoded, null, startBit());
      if (stored.length > 0) return;
      this.unmapped = () => {
        const late = storedNow();
        if (late.length === 0) return;
        this.unmapped = null;
        this.picked(late, decoded, null, startBit());
      };
    };
    /** After an edit: the stream's document is the same one, told to read
     *  again. False when the content has to be built from the start, because
     *  the run no longer unpacks at once or is now something else. */
    const reopened = (): boolean => {
      const again = this.doc.openSpace(path);
      if (again === null || !("lengthBytes" in again) || again.space !== stream.space || again.template !== stream.template || again.lengthBytes === 0) return false;
      stream.catchUp();
      return true;
    };
    const note = (word: (out: string, size: string) => string): void => this.heading(name, word(out, formatBytes(stream.lengthBytes)), true);
    this.long = stream.lengthBytes > REREAD_SOON_BYTES;
    const stopArriving = stream.onChange(() => this.hooks.arrived());

    if (picture) {
      note(DECODEDPANE.picture);
      const host = el("div", "dp-picture");
      host.tabIndex = 0;
      this.body.replaceChildren(host);
      const item: Extract<Item, { kind: "card" }> = { kind: "card", key: "card:image", section: -1, depth: 0, offsetBits: 0, sizeBits: 0, card: "image", path: [] };
      const draw = (): void => host.replaceChildren(drawCard(stream, item, true));
      draw();
      const stop = watchCard(stream, (what) => {
        if (what === "state") draw();
      });
      this.shown = {
        mark: () => NO_MARK,
        markBox: () => null,
        refresh: async () => {
          if (!reopened()) return false;
          note(DECODEDPANE.picture);
          await cardRead(stream);
          return true;
        },
        relayout: () => {},
        destroy: () => {
          stop();
          stopArriving();
          releaseCard(stream);
        },
      };
    } else if (encoding !== null) {
      note(DECODEDPANE.text);
      const view = new TextView(stream);
      view.el.classList.add("dp-text");
      const gone = (): void => {
        view.destroy();
        stopArriving();
      };
      view.onMessage = (text) => this.hooks.say(text);
      this.body.replaceChildren(view.el);
      await view.setEncoding(encoding);
      if (this.made !== made) return gone();
      await view.setWrap("word");
      if (this.made !== made) return gone();
      const pickAt = (at: number): void => {
        const c = view.charRange(at);
        pick(c.start, c.end);
      };
      view.onPick = pickAt;
      view.onSelect = (from, to) => {
        if (to > from) return pick(from, to);
        // A selection taken back to nothing leaves the caret. A press says
        // the same and then picks its character itself.
        queueMicrotask(() => {
          const at = this.current?.origin === "decoded" ? this.current.decoded[0] : undefined;
          if (this.made === made && at !== undefined && at.end - at.start > 1) pickAt(from);
        });
      };
      this.shown = {
        mark: (ranges, reveal) => {
          // The view has one selection. The codes of a run of bits are in the
          // order of the bytes they made, so there is one range but for a
          // stream inside another, where the first is shown.
          const decoded = decodedOf(ranges).slice(0, 1);
          const first = decoded[0];
          if (first === undefined) view.setSelection(null, 0);
          else {
            view.setSelection(first.start, first.end);
            if (reveal) void view.setByte(first.start).then(() => this.hooks.marked());
          }
          return { decoded, row: null };
        },
        markBox: () => {
          const scroller = view.el.querySelector(".tv-scroll");
          const box = union(view.el.querySelectorAll(".tv-rows .is-sel")) ?? union(view.el.querySelectorAll(".tv-rows .is-cursor, .tv-rows .tv-caret"));
          return box === null || scroller === null ? null : clipped(box, scroller.getBoundingClientRect());
        },
        refresh: async () => {
          if (!reopened()) return false;
          // The edit can have made it something else than text.
          if ((await sniff(stream)) !== encoding) return false;
          if (this.made !== made) return true;
          note(DECODEDPANE.text);
          await view.setEncoding(encoding);
          return true;
        },
        relayout: () => view.relayout(),
        destroy: gone,
      };
    } else {
      note(DECODEDPANE.bytes);
      const view = new HexView(stream);
      view.setRightColumn("text");
      this.body.replaceChildren(view.el);
      /** The bytes marked, for the band. */
      let marked: DecodedRange | null = null;
      const fit = (): void => {
        const fits = view.fitsBytesPerRow(16);
        if (fits !== null) view.setBytesPerRow(fits ? 16 : 8);
        // The mark is on another row now.
        this.hooks.marked();
      };
      view.onViewport = () => this.hooks.marked();
      const watch = new ResizeObserver(() => {
        view.relayout();
        requestAnimationFrame(fit);
      });
      watch.observe(view.el);
      view.relayout();
      const picks = (start: number, end: number): void => {
        if (!this.isCurrent || !this.hasFocus) return;
        view.setHighlight(null);
        marked = { start: decodedByte(start), end: decodedByte(end) };
        pick(start, end);
      };
      view.onCursorChange = (c) => {
        if (view.selectionRange === null) picks(c.offset, c.offset + 1);
      };
      view.onSelectionChange = (r) => {
        if (r !== null) return picks(Math.floor(r.startBit / 8), Math.ceil(r.endBit / 8));
        // Escape takes a selection back to the cursor. A press or an arrow key
        // does too, and then picks its byte itself.
        queueMicrotask(() => {
          const at = this.current?.origin === "decoded" ? this.current.decoded[0] : undefined;
          const c = view.cursorState.offset;
          if (this.made === made && view.selectionRange === null && at !== undefined && at.end - at.start > 1) picks(c, c + 1);
        });
      };
      this.shown = {
        mark: (ranges, reveal) => {
          const decoded = decodedOf(ranges);
          marked = decoded[0] ?? null;
          view.setHighlight(decoded.map((r) => ({ startBit: r.start * 8, endBit: r.end * 8 })));
          // Moving this view's cursor is how it scrolls to the mark. The pane
          // does not have the keyboard then, so it is not taken for a pick.
          if (reveal && marked !== null && !this.hasFocus) view.setCursor(marked.start);
          return { decoded, row: null };
        },
        markBox: () => {
          const rows = view.el.querySelector(".hv-rows");
          if (rows === null || marked === null) return null;
          const frame = rows.getBoundingClientRect();
          const a = view.byteBox(marked.start);
          const b = view.byteBox(Math.max(marked.start, marked.end - 1));
          if (a === null && b === null) return null;
          const top = a === null ? 0 : a.y;
          const bottom = b === null ? frame.height : b.y + b.h;
          return clipped(new DOMRect(frame.left, frame.top + top, frame.width, bottom - top), frame);
        },
        refresh: async () => {
          if (!reopened()) return false;
          if ((await sniff(stream)) !== null) return false;
          if (this.made === made) note(DECODEDPANE.bytes);
          return true;
        },
        relayout: () => view.relayout(),
        destroy: () => {
          watch.disconnect();
          stopArriving();
        },
      };
    }
    this.finished(of);
  }
}

/** An unpacked stream as the map between the two sides asks about it. `type`
 *  is the type of the run it came from. */
function levelOf(stream: Doc, type: string): SpaceLevel {
  return {
    get lengthBytes() {
      return stream.lengthBytes;
    },
    mapOutAny: (byte) => stream.mapOutAny(byte),
    mapIn: (bit) => stream.mapIn(bit),
    copies: type === STORED_AS_IS,
  };
}

/** The encoding of a stream that is text, or null. Only the front is read to
 *  decide, however long the stream is. */
async function sniff(stream: Doc): Promise<ReturnType<typeof textEncodingOf>> {
  const want = Math.min(SNIFF_BYTES, stream.lengthBytes);
  const front = await stream.readLoaded(0, want).catch(() => null);
  return front === null || !front.complete ? null : textEncodingOf(front.bytes, want === stream.lengthBytes);
}
