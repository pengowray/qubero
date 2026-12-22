// The lines that name the parts of the file, drawn between the bytes of the
// grid: how a block of them is written. Which rows they fall on and where along
// a row each one cuts it is in `rowpieces.ts`.
import { formatBytes } from "./doc.ts";
import type { HexHeading } from "./computedfields.ts";
import { REPORT } from "./strings.ts";
import { fillNote, type ChipPick, type RestChip } from "./hexchips.ts";
import { rangeText, shareText } from "./listingdraw.ts";
import { setText } from "./hexcell.ts";
import { computedHeight } from "./rowpieces.ts";

/** A heading line, with the part it names kept on it. */
export type HeadEl = HTMLButtonElement & { _head?: HexHeading | undefined };

/** What a heading calls a part with no name of its own: the listing's word
 *  for a run of fields at the front, the back or the middle of the file. */
export function headingName(h: HexHeading, fileBits: number): string {
  if (h.name !== "") return h.name;
  const where = h.offsetBits === 0 ? "start" : fileBits > 0 && h.offsetBits + h.sizeBits >= fileBits ? "end" : "middle";
  return REPORT.unnamedPart(where);
}

/** The space either side of the chips under a heading. The space above and
 *  below them is in `rowpieces.ts`. */
export const COMPUTED_INSET = 18 + 8;

/** What pressing the heading of a part with no bytes does. */
const COMPUTED_TIP = (at: string): string => `Move the cursor to ${at}`;

/** What pressing a heading does, for a reader who cannot guess. */
export const HEADING_TIP = (name: string): string => `Move the cursor to the first byte of ${name}`;

/** An empty heading line. Like a chip, it keeps its click handler and the
 *  part it names, so drawing it again does not mean making it again. */
export function newHeading(onPress: (h: HexHeading) => void): HeadEl {
  const b = document.createElement("button") as HeadEl;
  b.type = "button";
  const swatch = document.createElement("span");
  swatch.className = "hv-swatch";
  const nameEl = document.createElement("b");
  nameEl.className = "hv-heading-name";
  const range = document.createElement("span");
  range.className = "hv-heading-range";
  const size = document.createElement("span");
  size.className = "hv-heading-size";
  b.append(swatch, nameEl, range, size);
  b.addEventListener("click", (e) => {
    e.stopPropagation();
    const h = b._head;
    if (h === undefined) return;
    onPress(h);
  });
  return b;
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

/**
 * Fill a block with the heading lines for the parts that start at one place:
 * for each, its colour, name, address range, size and share of the file, as
 * the listing gives them. Pressing one goes to the part's first byte. `at` is
 * the byte the block sits before, which is what a drag across it reads as.
 *
 * Each heading is followed by the block for its part's values, hidden for a part
 * that has bytes.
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
  onPress: (h: HexHeading) => void,
  draw: ComputedDraw,
): void {
  const off = String(at);
  if (block.dataset["segOff"] !== off) block.dataset["segOff"] = off;
  // The block stays in the row whether or not a part starts here; with
  // nothing in it, it is not a gap above the row.
  if (block.hidden !== (heads.length === 0)) block.hidden = heads.length === 0;
  while (block.childElementCount < heads.length * 2) {
    const values = document.createElement("span");
    values.className = "hv-computed";
    block.append(newHeading(onPress), values);
  }
  // Hidden rather than taken away, for the same reason the chips are.
  for (let i = 0; i < block.childElementCount; i += 2) {
    const b = block.children[i] as HTMLElement;
    if (b.hidden !== i >= heads.length * 2) b.hidden = i >= heads.length * 2;
    fillComputed(block.children[i + 1] as HTMLElement, heads[i / 2], draw);
  }
  for (const [i, h] of heads.entries()) {
    const b = block.children[i * 2] as HeadEl;
    b._head = h;
    // Every heading has space above it but the one for the part that starts at
    // the front of the file, which has nothing above it to be divided from.
    const closed = draw.closed(h);
    // The class says which, so a row's height never depends on where the row
    // falls on screen.
    const cls = `hv-heading hv-heading-${h.level}${h.offsetBits === 0 ? " hv-heading-first" : ""}${closed?.cursor === true ? " hv-heading-cur" : ""}${closed?.selected === true ? " hv-heading-sel" : ""}`;
    if (b.className !== cls) b.className = cls;
    if (b.hasAttribute("aria-expanded") !== (closed !== null)) {
      if (closed === null) b.removeAttribute("aria-expanded");
      else b.setAttribute("aria-expanded", "false");
    }
    const swatch = b.firstElementChild as HTMLElement;
    const color = draw.color(h);
    if (swatch.hidden !== (color === null)) swatch.hidden = color === null;
    if (color !== null && swatch.dataset["color"] !== color) {
      swatch.dataset["color"] = color;
      swatch.style.background = color;
    }
    const name = headingName(h, fileBits);
    setText(b.children[1] as HTMLElement, name);
    // A part made of worked-out values is at no address and has no size.
    const worked = h.computed !== undefined;
    setText(b.children[2] as HTMLElement, worked ? REPORT.computedPart : rangeText(h.offsetBits, h.sizeBits));
    const share = shareText(h.sizeBits, fileBits);
    setText(b.children[3] as HTMLElement, worked ? "" : `${formatBytes(h.sizeBits / 8)}${share === "" ? "" : ` · ${share}`}`);
    const tip = worked ? COMPUTED_TIP(rangeText(h.offsetBits, 0)) : HEADING_TIP(name);
    if (b.title !== tip) b.title = tip;
  }
}
