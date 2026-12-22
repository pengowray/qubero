// The lanes at the left of the hex view's rows: strips that say which
// structure the rows beside them are in. The first is the whole file, the
// second the top-level part, the third the structure inside that.
//
// The view works out which stretch of the screen each structure takes up, and
// this file draws it. The elements are kept and written over, like the rows,
// and stay where they are in the document.

import type { Zone } from "./hexzoom.ts";

/** What a lane is of at one place: the lane's number from the left, and the
 *  structure, which is null in the first lane since that is the whole file. */
export type LaneSpot = { readonly lane: 0 | 1 | 2; readonly zone: Zone | null };

/** A stretch of a lane on screen, in pixels from the top of the rows' box.
 *  `cut` is false where the structure really ends there and true where it goes
 *  on past the edge of the screen. */
export type LaneSpan = LaneSpot & {
  readonly top: number;
  readonly bottom: number;
  readonly color: string;
  readonly title: string;
  /** Whether it is a structure inside a part with a colour of its own. */
  readonly file: boolean;
};

type LaneEl = HTMLElement & { _spot?: LaneSpot };

const px = (v: number): string => `${v}px`;

export class HexLanes {
  /** Lies over the padding at the left of the rows. The headings do the same
   *  work for a reader who cannot see it. */
  readonly el: HTMLElement;
  private readonly spans: LaneEl[] = [];

  constructor() {
    this.el = document.createElement("div");
    this.el.className = "hv-lanes";
    this.el.setAttribute("aria-hidden", "true");
  }

  draw(spans: readonly LaneSpan[]): void {
    while (this.spans.length < spans.length) {
      const e: LaneEl = document.createElement("span");
      this.spans.push(e);
      this.el.append(e);
    }
    for (const [i, e] of this.spans.entries()) {
      const s = spans[i];
      if (e.hidden !== (s === undefined)) e.hidden = s === undefined;
      if (s === undefined) continue;
      e._spot = s;
      // A record of an archive is a file, and is drawn as strongly as a part.
      const cls = `hv-lane hv-lane-${s.lane}${s.file ? " hv-lane-file" : ""}`;
      if (e.className !== cls) e.className = cls;
      const top = px(s.top);
      const height = px(s.bottom - s.top);
      if (e.style.top !== top) e.style.top = top;
      if (e.style.height !== height) e.style.height = height;
      if (e.style.color !== s.color) e.style.color = s.color;
      if (e.title !== s.title) e.title = s.title;
    }
  }

  /** What the lane under a pointer is of. Null when it is not on one. */
  spotAt(x: number, y: number): LaneSpot | null {
    const e = document.elementFromPoint(x, y)?.closest<LaneEl>(".hv-lane") ?? null;
    return e !== null && this.el.contains(e) ? (e._spot ?? null) : null;
  }
}
