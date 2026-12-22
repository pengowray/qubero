// Where the decoded pane sits in a document's workspace: whether there is
// room for it, how wide it is, the handle that changes that, the bar it folds
// to, and the band that joins the selection on
// the two sides. The pane itself is `decodedpane.ts`. See "The decoded pane"
// in docs/DESIGN.md.

import { cardKind } from "./contentcard.ts";
import { CHOICE_WAIT, chooseDecoded, type Choice, type ChoiceSource } from "./decodedchoice.ts";
import { GUTTER, OFFER_MIN, PANE_MIN, paneLayout, type DecodedPane } from "./decodedpane.ts";
import type { Doc } from "./doc.ts";
import { tagged as el } from "./dom.ts";
import type { HexView } from "./hexview.ts";
import { isRecordList } from "./records.ts";
import { fileBit, type FileRange } from "./spacemap.ts";
import { rememberChoice, storedText } from "./stored.ts";
import { DECODEDPANE } from "./strings.ts";

const OPEN_KEY = "qubero.decoded.open";
const WIDTH_KEY = "qubero.decoded.width";
/** What sixteen bytes a row is taken to need until a row has been drawn to
 *  measure: the width it comes to in the default font. */
const HEX_NEED = 700;
/** How wide the folded pane's bar is. */
const FOLDED = 24;
/** How far one arrow key moves the pane's edge. */
const KEY_STEP = 16;
/** The most of the At cursor panel's value block the band ends on. The block
 *  can run to hundreds of pixels of steps, and a band that tall says nothing
 *  about where to look. */
const ANCHOR_MAX = 96;

type Span = { readonly top: number; readonly bottom: number };

/** The band across one gutter, `w` wide: from `a` on its left edge to `b` on
 *  its right, both in pixels from the gutter's top. */
export function bandPath(w: number, a: Span, b: Span): string {
  const m = w / 2;
  return `M0,${a.top}C${m},${a.top} ${m},${b.top} ${w},${b.top}L${w},${b.bottom}C${m},${b.bottom} ${m},${a.bottom} 0,${a.bottom}Z`;
}

export type DockParts = {
  readonly doc: Doc;
  readonly pane: DecodedPane;
  /** The file's own hex view: the stored side. */
  readonly view: HexView;
  /** The rail and the At cursor panel, whose widths the pane's room is what
   *  is left of. */
  readonly rail: HTMLElement;
  readonly panel: HTMLElement;
  /** The At cursor panel's own content, which the band passes through. */
  readonly inspector: HTMLElement;
  /** Whether the pane can be shown at all now: the Hex view is up and the
   *  file has a template. */
  readonly offered: () => boolean;
  /** How many bytes a row the hex view is to have room for: sixteen, or what
   *  the reader picked in the settings. */
  readonly rowBytes: () => number;
  /** The pane was shown or hidden, or changed width. */
  readonly changed: () => void;
  /** Mark the field at the cursor over the stored bytes again: an edit was
   *  made while they had the mark of a pick in the pane. */
  readonly markField: () => void;
};

export class DecodedDock {
  /** The folded pane: a bar with its name at the right of the window, and the
   *  button in it that opens the pane. */
  readonly folded: HTMLElement;
  readonly button: HTMLButtonElement;
  /** The gutter between the stored bytes and the At cursor panel. */
  readonly before: HTMLElement;
  /** The gutter between the At cursor panel and the pane, which is also the
   *  handle that changes the pane's width. */
  readonly handle: HTMLElement;
  private readonly bandA: SVGPathElement;
  private readonly bandB: SVGPathElement;
  /** Whether the reader wants the pane: open until they close it. */
  private wanted = storedText(OPEN_KEY) !== "0";
  /** The width the reader dragged to, or null for the default share. */
  private kept: number | null;
  private hexNeed = HEX_NEED;
  /** Whether `hexNeed` was measured from a drawn row. */
  private measured = false;
  private width = 0;
  private bandQueued = false;
  private followQueued = false;
  /** The cursor or the selection moved in the stored bytes and the pane has
   *  not been told yet, as it has not been of where the cursor starts. */
  private hasMoved = true;
  /** The last answer of `choose`, which walks up from the field at the cursor
   *  asking about every structure on the way. */
  private chosen: { readonly key: string; readonly choice: Choice | null } | null = null;
  private readonly watching: { disconnect(): void }[] = [];

  constructor(private readonly parts: DockParts) {
    const kept = Number(storedText(WIDTH_KEY));
    this.kept = Number.isFinite(kept) && kept >= PANE_MIN ? kept : null;
    // Drawn as the folded Overview and At cursor bars are, since it is the
    // same kind of thing: a panel that is folded.
    this.button = el("button", "panel-toggle");
    this.button.type = "button";
    this.button.setAttribute("aria-expanded", "false");
    this.button.append(el("span", "panel-chevron", "\u25c2"), el("span", "panel-name", DECODEDPANE.name));
    this.button.addEventListener("click", () => this.setOpen(true));
    const bar = el("header", "panel-bar");
    bar.append(this.button);
    this.folded = el("section", "panel panel-right is-collapsed dp-folded");
    this.folded.append(bar);
    this.folded.hidden = true;
    const gutter = (cls: string): [HTMLElement, SVGPathElement] => {
      const g = el("div", `dp-gutter ${cls}`);
      const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
      svg.setAttribute("class", "dp-band");
      svg.setAttribute("aria-hidden", "true");
      const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
      svg.append(path);
      g.append(svg);
      g.hidden = true;
      return [g, path];
    };
    [this.before, this.bandA] = gutter("dp-gutter-before");
    [this.handle, this.bandB] = gutter("dp-gutter-handle");
    this.handle.tabIndex = 0;
    this.handle.setAttribute("role", "separator");
    this.handle.setAttribute("aria-orientation", "vertical");
    this.handle.setAttribute("aria-label", DECODEDPANE.resize);
    this.handle.title = DECODEDPANE.resize;
    this.handle.append(el("span", "dp-grip"));
    this.handle.addEventListener("pointerdown", (e) => this.startDrag(e));
    this.handle.addEventListener("keydown", (e) => {
      if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
      e.preventDefault();
      this.setWidth(this.width + (e.key === "ArrowLeft" ? KEY_STEP : -KEY_STEP));
    });
    // The band follows whatever moves either end: a scroll of the pane or of
    // the panel, and the panel drawing a different field.
    parts.pane.el.addEventListener("scroll", () => this.drawBandSoon(), { capture: true, passive: true });
    parts.panel.addEventListener("scroll", () => this.drawBandSoon(), { capture: true, passive: true });
    const drawn = new MutationObserver(() => {
      if (this.shown) this.drawBandSoon();
    });
    drawn.observe(parts.inspector, { childList: true, subtree: true });
    this.watching.push(drawn);
  }

  /** The parts are in the page: follow every change of the room there is. */
  start(): void {
    const { pane, rail, panel } = this.parts;
    const watch = new ResizeObserver(() => this.layout());
    for (const e of [pane.el.parentElement, rail, panel]) if (e !== null) watch.observe(e);
    this.watching.push(watch);
  }

  /** The tab closed. */
  destroy(): void {
    for (const w of this.watching) w.disconnect();
    this.parts.pane.destroy();
  }

  // ---- following the stored bytes ----

  /** The cursor or the selection moved in the stored bytes. */
  moved(): void {
    if (this.parts.pane.isPicking) return;
    this.hasMoved = true;
    this.followSoon();
  }

  /** The file changed under the pane: an edit, bytes arriving, a template. */
  changed(): void {
    this.followSoon();
  }

  /** At most once a frame, however many keys and arriving chunks there were. */
  private followSoon(): void {
    if (!this.shown || this.followQueued) return;
    this.followQueued = true;
    requestAnimationFrame(() => {
      this.followQueued = false;
      this.follow();
    });
  }

  private follow(): void {
    const { doc, pane, view, markField } = this.parts;
    // In a tab that is behind another the views measure nothing.
    if (!this.shown || pane.el.offsetParent === null) return;
    if (!this.measured) this.layout();
    const moved = this.hasMoved;
    // Whether the file has changed since the pane was last told what to show.
    // Only `setChoice` answers that change, so while the choice has to wait
    // for bytes this stays true and it is made when they arrive.
    const changed = !pane.isChosen;
    const stays = !moved && pane.holdsPick;
    if (stays && !changed) return void pane.arrived();
    const choice = stays ? this.sameAgain() : this.choose(view.cursorState.bitOffset);
    if (choice === CHOICE_WAIT) return pane.waiting();
    this.hasMoved = false;
    // The stored bytes have the mark of a pick made before the change.
    if (!moved && changed && pane.marksPick) markField();
    pane.setChoice(choice);
    if (moved || changed) pane.fileMoved(this.ranges(), moved);
    else pane.arrived();
  }

  /** The bits the stored side has selected, or the one bit at its cursor. One
   *  bit in every mode, and the same one the At cursor panel and the mark on
   *  the value chips go by: a byte can hold parts of three codes, and the
   *  three places have to name the same one. */
  private ranges(): FileRange[] {
    const { doc, view } = this.parts;
    const sel = view.selectionRange;
    if (sel !== null) return [{ startBit: fileBit(sel.startBit), endBit: fileBit(sel.endBit) }];
    const c = view.cursorState;
    if (c.offset >= doc.lengthBytes) return [];
    return [{ startBit: fileBit(c.bitOffset), endBit: fileBit(c.bitOffset + 1) }];
  }

  private choose(bit: number): Choice | null | typeof CHOICE_WAIT {
    const { doc } = this.parts;
    const at = doc.locate(bit);
    if (at.status === "pending" || at.status === "working") return CHOICE_WAIT;
    return this.chooseFor(at.status === "ok" ? at.node : []);
  }

  /** What the pane shows already, found again after an edit. */
  private sameAgain(): Choice | null | typeof CHOICE_WAIT {
    const { doc, pane } = this.parts;
    return pane.showing === "picture" && cardKind(doc.template) !== null ? { kind: "picture" } : this.chooseFor(pane.path);
  }

  private chooseFor(path: readonly number[]): Choice | null | typeof CHOICE_WAIT {
    const { doc } = this.parts;
    const key = `${doc.editCount}.${doc.templateCount}/${path.join(".")}`;
    if (this.chosen?.key === key) return this.chosen.choice;
    const source: ChoiceSource = {
      templateNode: (p) => doc.templateNode(p),
      templateChildren: (p, from, count) => doc.templateChildren(p, from, count),
      isRecordList: (n) => isRecordList(doc, n),
      picture: cardKind(doc.template) !== null,
    };
    const choice = chooseDecoded(source, path);
    if (choice !== CHOICE_WAIT) this.chosen = { key, choice };
    return choice;
  }

  // ---- open, closed, width ----

  /** True while the pane is on screen. */
  get shown(): boolean {
    return !this.parts.pane.el.hidden;
  }

  /** Open or close the pane, and remember which. */
  setOpen(open: boolean): void {
    this.wanted = open;
    rememberChoice(OPEN_KEY, open ? "1" : "0");
    this.layout();
    // The button pressed may have gone with the pane. Opening leaves the
    // keyboard where it was.
    if (!open) this.parts.view.el.focus();
  }

  private setWidth(width: number): void {
    this.kept = Math.max(PANE_MIN, Math.round(width));
    this.layout();
    // What was asked for may not have fitted; keep what the pane came to.
    this.kept = this.width;
    rememberChoice(WIDTH_KEY, String(this.width));
  }

  private startDrag(e: PointerEvent): void {
    if (e.button !== 0) return;
    e.preventDefault();
    const from = e.clientX;
    const width = this.width;
    this.handle.setPointerCapture(e.pointerId);
    this.handle.classList.add("is-dragging");
    const move = (m: PointerEvent): void => this.setWidth(width - (m.clientX - from));
    const stop = (): void => {
      this.handle.classList.remove("is-dragging");
      this.handle.removeEventListener("pointermove", move);
      this.handle.removeEventListener("pointerup", stop);
      this.handle.removeEventListener("pointercancel", stop);
    };
    this.handle.addEventListener("pointermove", move);
    this.handle.addEventListener("pointerup", stop);
    this.handle.addEventListener("pointercancel", stop);
  }

  /**
   * Work out whether the pane is shown and how wide, and put it there. Run
   * whenever the window, a side panel, the view or the template changes.
   */
  layout(): void {
    const { pane, view, rail, panel } = this.parts;
    const workspace = pane.el.parentElement;
    // A tab behind another has no size to go by.
    if (workspace === null || workspace.clientWidth === 0) return;
    const offered = window.innerWidth >= OFFER_MIN && this.parts.offered();
    let fits = false;
    let width = 0;
    let most = 0;
    let bar = false;
    if (offered) {
      const need = view.widthFor(this.parts.rowBytes());
      this.measured = need !== null;
      this.hexNeed = need ?? this.hexNeed;
      const left = workspace.getBoundingClientRect().width - rail.getBoundingClientRect().width - panel.getBoundingClientRect().width;
      const room = left - 2 * GUTTER;
      ({ fits, width } = paneLayout(room, this.hexNeed, this.kept));
      most = Math.max(PANE_MIN, Math.floor(room - this.hexNeed));
      // The bar must not take the sixteenth byte off the rows either.
      bar = left - FOLDED >= this.hexNeed;
    }
    this.button.disabled = !fits;
    this.button.title = fits ? DECODEDPANE.openTitle : DECODEDPANE.noRoom;
    const show = offered && fits && this.wanted;
    this.folded.hidden = show || !bar;
    const opened = show && !this.shown;
    if (show === this.shown && width === this.width) return;
    this.width = show ? width : this.width;
    pane.el.hidden = !show;
    this.before.hidden = !show;
    this.handle.hidden = !show;
    workspace.classList.toggle("has-decoded", show);
    if (show) {
      pane.el.style.width = `${width}px`;
      this.handle.setAttribute("aria-valuemin", String(PANE_MIN));
      this.handle.setAttribute("aria-valuemax", String(most));
      this.handle.setAttribute("aria-valuenow", String(width));
      // Another width changes nothing about what is picked on either side.
      if (opened) this.followSoon();
    }
    this.parts.changed();
    this.drawBandSoon();
  }

  /** Draw the band again on the next frame. */
  drawBandSoon(): void {
    if (this.bandQueued || !this.shown) return;
    this.bandQueued = true;
    requestAnimationFrame(() => {
      this.bandQueued = false;
      this.drawBand();
    });
  }

  /** The rows of the stored mark, in page pixels, or null when none of them
   *  is on screen. */
  private storedSpan(): Span | null {
    const link = this.parts.pane.link;
    const first = link?.stored[0];
    const last = link?.stored[link.stored.length - 1];
    const rows = this.parts.view.el.querySelector(".hv-rows");
    if (first === undefined || last === undefined || rows === null) return null;
    const frame = rows.getBoundingClientRect();
    const from = Math.floor(first.startBit / 8);
    const to = Math.max(from, Math.ceil(last.endBit / 8) - 1);
    const a = this.parts.view.byteBox(from);
    const b = this.parts.view.byteBox(to);
    if (a === null && b === null) return null;
    const top = Math.max(frame.top, a === null ? frame.top : frame.top + a.y);
    const bottom = Math.min(frame.bottom, b === null ? frame.bottom : frame.top + b.y + b.h);
    return bottom > top ? { top, bottom } : null;
  }

  /** Where the band meets the At cursor panel: the top of its value block.
   *  Null while the panel is folded or shows its other tab. */
  private anchorSpan(): Span | null {
    const frame = this.parts.panel.getBoundingClientRect();
    for (const sel of [".insp-fieldrow", ".insp-detail"]) {
      for (const e of this.parts.inspector.querySelectorAll(sel)) {
        const r = e.getBoundingClientRect();
        if (r.height === 0 || r.width === 0) continue;
        const top = Math.max(r.top, frame.top);
        const bottom = Math.min(r.bottom, r.top + ANCHOR_MAX, frame.bottom);
        if (bottom > top) return { top, bottom };
      }
    }
    return null;
  }

  /**
   * The band, for the linked selection only, in the two gutters: nothing is
   * drawn over the bytes, the panel or the pane. Left out when either end is
   * off screen.
   */
  private drawBand(): void {
    const clear = (): void => {
      this.bandA.removeAttribute("d");
      this.bandB.removeAttribute("d");
    };
    if (!this.shown) return clear();
    // Content that is being read again after an edit is marked in a moment,
    // and the band stays until then unless that takes long.
    if (this.parts.pane.isRereading) return;
    const stored = this.storedSpan();
    const box = this.parts.pane.markBox();
    if (stored === null || box === null) return clear();
    const decoded: Span = { top: box.top, bottom: box.bottom };
    const a = this.before.getBoundingClientRect();
    const b = this.handle.getBoundingClientRect();
    // Through the panel's value block where it shows one. Folded, the band
    // carries straight on behind the panel's bar.
    const across = b.right - a.left;
    const at = (x: number): Span => {
      const t = across <= 0 ? 0 : (x - a.left) / across;
      return { top: stored.top + (decoded.top - stored.top) * t, bottom: stored.bottom + (decoded.bottom - stored.bottom) * t };
    };
    const anchor = this.anchorSpan();
    const local = (s: Span, frame: DOMRect): Span => ({ top: Math.round(s.top - frame.top), bottom: Math.round(s.bottom - frame.top) });
    this.bandA.setAttribute("d", bandPath(a.width, local(stored, a), local(anchor ?? at(a.right), a)));
    this.bandB.setAttribute("d", bandPath(b.width, local(anchor ?? at(b.left), b), local(decoded, b)));
  }
}
