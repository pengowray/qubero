// The lines that name the parts of the file, drawn between the bytes of the
// grid: how a block of them is written. Which rows they fall on and where along
// a row each one cuts it is in `rowpieces.ts`.
import { formatBytes } from "./doc.ts";
import type { HexHeading } from "./computedfields.ts";
import { HEXLANES, REPORT } from "./strings.ts";
import { fillNote, type ChipPick, type RestChip } from "./hexchips.ts";
import { rangeText, shareText } from "./listingdraw.ts";
import { setText } from "./hexcell.ts";
import { computedHeight } from "./rowpieces.ts";

/** A heading line, with the part it names kept on it. It holds three buttons:
 *  the triangle that hides and shows what is under the heading, the name and
 *  the rest of the line, which goes to the part, and at the right the one that
 *  switches the part between its bytes and one row per field. */
export type HeadEl = HTMLDivElement & { _head?: HexHeading | undefined };

/** What a heading calls a part with no name of its own: the listing's word
 *  for a run of fields at the front, the back or the middle of the file. */
export function headingName(h: HexHeading, fileBits: number): string {
  if (h.name !== "") return h.name;
  const where = h.offsetBits === 0 ? "start" : fileBits > 0 && h.offsetBits + h.sizeBits >= fileBits ? "end" : "middle";
  return REPORT.unnamedPart(where);
}

/** The space either side of the chips under a heading, which start under its
 *  name. The space above and below them is in `rowpieces.ts`. */
export const COMPUTED_INSET = 42 + 8;

/** What pressing the heading of a part with no bytes does. */
const COMPUTED_TIP = (at: string): string => `Move the cursor to ${at}`;

/** What pressing a heading does, for a reader who cannot guess. */
export const HEADING_TIP = (name: string): string => `Move the cursor to the first byte of ${name}`;

/** What a press on a heading line does. `at` is where the pointer was, or null
 *  for a press from the keyboard. */
export type HeadPress = {
  /** On the name and the rest of the line. */
  readonly go: (h: HexHeading, at: PointerAt | null) => void;
  /** On the triangle at the left of it. */
  readonly fold: (h: HexHeading, at: PointerAt | null) => void;
  /** On the button at the right of it, which shows the part as one row per
   *  field or as its bytes again. */
  readonly list: (h: HexHeading, at: PointerAt | null) => void;
};
export type PointerAt = { readonly x: number; readonly y: number };

/** An empty heading line. Like a chip, it keeps its click handlers and the
 *  part it names, so drawing it again does not mean making it again. */
function newHeading(on: HeadPress): HeadEl {
  const line = document.createElement("div") as HeadEl;
  const button = (className: string, press: HeadPress["go"]): HTMLButtonElement => {
    const b = document.createElement("button");
    b.type = "button";
    b.className = className;
    b.addEventListener("click", (e) => {
      e.stopPropagation();
      if (line._head !== undefined) press(line._head, e.detail === 0 ? null : { x: e.clientX, y: e.clientY });
    });
    line.append(b);
    return b;
  };
  button("hv-twist", on.fold);
  const b = button("hv-heading-go", on.go);
  const swatch = document.createElement("span");
  swatch.className = "hv-swatch";
  const nameEl = document.createElement("b");
  nameEl.className = "hv-heading-name";
  const range = document.createElement("span");
  range.className = "hv-heading-range";
  const size = document.createElement("span");
  size.className = "hv-heading-size";
  b.append(swatch, nameEl, range, size);
  const list = button("hv-heading-list", on.list);
  list.textContent = HEXLANES.fields;
  return line;
}

/** What a press on a chip under a heading does, and what its tooltip says. */
export type ComputedDraw = {
  readonly chipLine: number;
  readonly onPick: ChipPick;
  readonly originNote: (path: readonly number[]) => string | null;
  /** How a heading that is all there is on screen of its structure is marked,
   *  or null for one with its bytes under it. */
  readonly closed: (h: HexHeading) => ClosedMark | null;
  /** The colour of the square on a heading, which is the colour of its lane.
   *  Null for one that has no square: a structure inside a part, with no colour
   *  but the part's. */
  readonly color: (h: HexHeading) => string | null;
  /** Whether a heading has bytes under it to hide. */
  readonly folds: (h: HexHeading) => boolean;
  /** Whether a part is shown as one row per field. Null for a part that has
   *  no fields to list, which has no button for it. */
  readonly listed: (h: HexHeading) => boolean | null;
  /** Give the block under a heading the rows of its part's fields. */
  readonly fields: (body: HTMLElement, h: HexHeading | undefined) => void;
};

/** Whether the cursor or the selection is in the bytes a heading stands for,
 *  which then have no cells to show it on. */
export type ClosedMark = { readonly cursor: boolean; readonly selected: boolean };

/** Write one part's values under its heading, as they were laid out. */
function fillComputed(el: HTMLElement, h: HexHeading | undefined, draw: ComputedDraw): void {
  const laid = h?.laid;
  if (el.hidden !== (laid === undefined)) el.hidden = laid === undefined;
  if (h === undefined || laid === undefined) return;
  const height = `${computedHeight(h, draw.chipLine)}px`;
  if (el.style.height !== height) el.style.height = height;
  while (el.childElementCount < laid.runs.length) {
    const line = document.createElement("span");
    line.className = "hv-computed-run";
    el.append(line);
  }
  const past = h.computed?.beyond ?? null;
  // One more than is known of is enough to have the last chip drawn.
  const counted: RestChip = { beyond: past ?? 1, say: (left, named) => (past === null ? REPORT.uncountedComputed : REPORT.moreComputed(left, named)) };
  for (let i = 0; i < el.childElementCount; i++) {
    const line = el.children[i] as HTMLElement;
    const run = laid.runs[i];
    if (line.hidden !== (run === undefined)) line.hidden = run === undefined;
    if (run === undefined) continue;
    const rest = i === laid.runs.length - 1 ? counted : undefined;
    fillNote(line, { entries: [...run.entries], texts: [...run.texts], shown: run.shown }, false, false, draw.onPick, undefined, draw.originNote, rest);
  }
}

/** How many elements of a block each heading has: its line, its values and
 *  the rows of its fields. */
const PER_HEAD = 3;

/**
 * Fill a block with the heading lines for the parts that start at one place:
 * for each, its colour, name, address range, size and share of the file, as
 * the listing gives them. Pressing one goes to the part's first byte, and the
 * triangle in front of it hides or shows the part's bytes. `at` is the byte the
 * block sits before, which is what a drag across it reads as.
 *
 * Each heading is followed by the block for its part's values, hidden for a part
 * that has bytes, and by the block for the rows of its fields, hidden unless the
 * part is shown as one row per field. A place where those rows go on after a
 * field that kept its address rows has the rows and no heading line.
 *
 * The block and its lines are written over rather than built again, so that a
 * scroll does not take an element out from under a finger resting on it,
 * which the browser reads as the touch being called off.
 */
export function fillHeadings(
  block: HTMLElement,
  heads: readonly HexHeading[],
  fileBits: number,
  at: number,
  on: HeadPress,
  draw: ComputedDraw,
): void {
  const off = String(at);
  if (block.dataset["segOff"] !== off) block.dataset["segOff"] = off;
  // The block stays in the row whether or not a part starts here; with
  // nothing in it, it is not a gap above the row.
  if (block.hidden !== (heads.length === 0)) block.hidden = heads.length === 0;
  while (block.childElementCount < heads.length * PER_HEAD) {
    const values = document.createElement("span");
    values.className = "hv-computed";
    const rows = document.createElement("div");
    rows.className = "hv-fields";
    block.append(newHeading(on), values, rows);
  }
  // Hidden rather than taken away, for the same reason the chips are.
  for (let i = 0; i < block.childElementCount; i += PER_HEAD) {
    const b = block.children[i] as HTMLElement;
    const h = heads[i / PER_HEAD];
    const off = h === undefined || h.bare === true;
    if (b.hidden !== off) b.hidden = off;
    fillComputed(block.children[i + 1] as HTMLElement, h?.bare === true ? undefined : h, draw);
    draw.fields(block.children[i + 2] as HTMLElement, h);
  }
  for (const [i, h] of heads.entries()) {
    const line = block.children[i * PER_HEAD] as HeadEl;
    line._head = h;
    if (h.bare === true) continue;
    // Every heading has space above it but the one for the part that starts at
    // the front of the file, which has nothing above it to be divided from.
    const closed = draw.closed(h);
    // The class says which, so a row's height never depends on where the row
    // falls on screen.
    const cls = `hv-heading hv-heading-${h.level}${h.offsetBits === 0 ? " hv-heading-first" : ""}${closed?.cursor === true ? " hv-heading-cur" : ""}${closed?.selected === true ? " hv-heading-sel" : ""}`;
    if (line.className !== cls) line.className = cls;
    const name = headingName(h, fileBits);
    const twist = line.firstElementChild as HTMLButtonElement;
    // Kept in its place, unseen, where there are no bytes to hide, so that the
    // names of all the parts line up.
    const folds = draw.folds(h);
    if (twist.classList.contains("is-none") === folds) twist.classList.toggle("is-none", !folds);
    setText(twist, closed === null ? "▾" : "▸");
    setAttr(twist, "aria-expanded", String(closed === null));
    setAttr(twist, "aria-label", HEXLANES.bytesOf(name));
    const listed = draw.listed(h);
    setAttr(twist, "title", closed !== null ? HEXLANES.show : listed === true ? HEXLANES.hideFields : HEXLANES.hide);
    const list = line.children[2] as HTMLButtonElement;
    if (list.hidden !== (listed === null)) list.hidden = listed === null;
    // Not offered on a heading that shows nothing under it: a column of them
    // down a list of closed structures says nothing. It keeps its room, so the
    // sizes beside it stay where they are when the structure opens.
    if (list.classList.contains("is-none") !== (closed !== null)) list.classList.toggle("is-none", closed !== null);
    if (listed !== null) {
      setAttr(list, "aria-pressed", String(listed));
      setAttr(list, "aria-label", HEXLANES.fieldsOf(name));
      setAttr(list, "title", listed ? HEXLANES.asBytes : HEXLANES.asFields);
    }
    const b = line.children[1] as HTMLButtonElement;
    const swatch = b.firstElementChild as HTMLElement;
    const color = draw.color(h);
    if (swatch.hidden !== (color === null)) swatch.hidden = color === null;
    if (color !== null && swatch.dataset["color"] !== color) {
      swatch.dataset["color"] = color;
      swatch.style.background = color;
    }
    setText(b.children[1] as HTMLElement, name);
    // A part made of worked-out values is at no address and has no size.
    const worked = h.computed !== undefined;
    setText(b.children[2] as HTMLElement, worked ? REPORT.computedPart : rangeText(h.offsetBits, h.sizeBits));
    const share = shareText(h.sizeBits, fileBits);
    setText(b.children[3] as HTMLElement, worked ? "" : `${formatBytes(h.sizeBits / 8)}${share === "" ? "" : ` · ${share}`}`);
    const tip = worked ? COMPUTED_TIP(rangeText(h.offsetBits, 0)) : HEADING_TIP(name);
    setAttr(b, "title", tip);
  }
}

function setAttr(el: HTMLElement, name: string, value: string): void {
  if (el.getAttribute(name) !== value) el.setAttribute(name, value);
}
