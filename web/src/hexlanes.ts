// The lanes at the left of the hex view's rows: strips that say which
// structure the rows beside them are in. The first is the whole file, the
// second the top-level part, the third the structure inside that.
//
// The view works out which stretch of the screen each structure takes up, and
// this file draws it. The elements are kept and written over, like the rows,
// and stay where they are in the document.

import type { Doc, TemplateNode } from "./doc.ts";
import type { HexHeading } from "./computedfields.ts";
import { headingByte, type Zone } from "./hexzoom.ts";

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
      const cls = `hv-lane hv-lane-${s.lane}`;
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

/**
 * What colour a top-level part has in its lane.
 *
 * Its section's colour, except for an entry of a ZIP's directory. That is
 * about one archived file, and the core says which: it reads the entry's local
 * header a second time as a child of it, and gives the address it read. The
 * part that starts at that address is the file's header and data, and the
 * directory entry takes its colour.
 */
export class LaneColors {
  private readonly kept = new Map<string, string>();

  constructor(private readonly doc: Doc) {}

  /** For when the file or its headings have changed. */
  forget(): void {
    this.kept.clear();
  }

  of(part: Zone, partAt: (byte: number) => Zone | null): string {
    const had = this.kept.get(part.head.key);
    if (had !== undefined) return had;
    let color = part.head.color;
    const about = this.doc.isZip ? this.entryStart(part.head) : null;
    if (about === "wait") return color;
    const own = about === null ? null : partAt(about);
    if (own !== null && own !== part && headingByte(own.head) === about) color = own.head.color;
    this.kept.set(part.head.key, color);
    return color;
  }

  /** Where the entry a directory record describes starts, null for a part that
   *  is no such record, or "wait" while its fields are not read yet. */
  private entryStart(h: HexHeading): number | null | "wait" {
    const under = (path: readonly number[]): readonly TemplateNode[] | null => {
      const r = this.doc.templateChildren(path, 0, 40);
      return r.status === "ok" ? r.node : r.status === "error" ? [] : null;
    };
    const fields = under(h.path);
    if (fields === null) return "wait";
    for (const f of fields) {
      if (f.space !== 0 || f.child_count === 0) continue;
      const inner = under(f.path);
      if (inner === null) return "wait";
      const second = inner.find((c) => c.aside === true && c.space === 0 && c.read_at !== null);
      if (second?.read_at != null) return Math.floor(second.read_at / 8);
    }
    return null;
  }
}
