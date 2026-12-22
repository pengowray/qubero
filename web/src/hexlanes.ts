// The lanes at the left of the hex view's rows: strips that say which
// structure the rows beside them are in. The first is the whole file, the
// second the top-level part, the third the structure inside that.
//
// The view works out which stretch of the screen each structure takes up, and
// this file draws it. The elements are kept and written over, like the rows,
// and stay where they are in the document.

import type { Doc, TemplateNode } from "./doc.ts";
import type { HexHeading } from "./computedfields.ts";
import { sectionColor, UNMAPPED_COLOR } from "./fieldstyle.ts";
import type { Zone } from "./hexzoom.ts";
import { isArchiveList } from "./recordheads.ts";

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

/** What asking the core for something comes back as while it is on its way. */
type Wait = "wait";

/** The most fields a record of an archive has, and more. */
const FIELDS = 40;

/**
 * What colour a structure has in its lane, and the square on its heading.
 *
 * A top-level part has its section's colour, except in an archive. There the
 * colour says which archived file the bytes belong to, so in a ZIP a file's own
 * record, the data descriptor after it and its entry in the directory have one
 * colour between them. A record that belongs to no one file, such as the end
 * of the directory, is grey, and so is the list of all the records.
 *
 * A file's colour comes from the place of its record in the archive, which is
 * the same wherever the view is. Records that are parts of the file keep the
 * colour the rail and the listing have for them.
 *
 * Which file a record belongs to is the core's to say. A directory entry reads
 * its file's header a second time and gives the address it read. A data
 * descriptor holds the checksum of its file, and the core says which bytes
 * that is a checksum of. It does not say so where the file is encrypted, and
 * the descriptor is then grey as well.
 */
export class LaneColors {
  private readonly kept = new Map<string, string | null>();
  /** By the path of a list: whether it is the records of an archive. */
  private readonly lists = new Map<string, boolean>();
  /** The one file of an archive that does not have the colour its place gives,
   *  by the path of the list. See `seamOf`. */
  private readonly seams = new Map<string, Seam>();

  constructor(private readonly doc: Doc) {}

  /** Whether an answer in this draw is still on its way. The rest are not asked
   *  for until the next: each would take a turn at the same work, and in a
   *  large archive that has just been edited every turn is long. */
  private waits = false;

  /** For the start of a draw. */
  begin(): void {
    this.waits = false;
  }

  /** For when the file or its headings have changed. */
  forget(): void {
    this.kept.clear();
    this.lists.clear();
    this.seams.clear();
  }

  /** The colour of what a heading names, or null for a structure inside a part
   *  that has no colour but the part's. */
  of(h: HexHeading): string | null {
    const had = this.kept.get(h.key);
    if (had !== undefined) return had;
    const own = h.level === 0 ? h.color : null;
    const color = this.waits ? "wait" : this.inArchive(h, own);
    // Asked again on the next draw, which the bytes arriving will bring.
    if (color === "wait") {
      this.waits = true;
      return UNMAPPED_COLOR;
    }
    this.kept.set(h.key, color);
    return color;
  }

  private inArchive(h: HexHeading, own: string | null): string | null | Wait {
    const at = h.path.at(-1);
    if (at === undefined) return own;
    const list = h.path.slice(0, -1);
    const isRecord = this.isRecords(list);
    if (isRecord === "wait") return "wait";
    if (!isRecord) {
      // The list of every record is of no one file.
      const all = h.level === 0 ? this.isRecords(h.path) : false;
      return all === true ? UNMAPPED_COLOR : all === "wait" ? "wait" : own;
    }
    // In the other archives a record is a file, and the only one it has.
    if (!this.doc.isZip) return own ?? sectionColor(at);
    const file = this.fileOf(list, at);
    if (file === "wait") return "wait";
    if (file === null) return UNMAPPED_COLOR;
    // The number of the section a record is, or its place where all of them
    // are in one section. The sections of an archive's records count up by one.
    const base = h.level === 0 ? h.section - at : 0;
    const seam = this.seamOf(list);
    if (seam === "wait") return "wait";
    return sectionColor(base + (seam?.file === file ? seam.hue : file));
  }

  private node(path: readonly number[]): TemplateNode | null | Wait {
    const r = this.doc.templateNode(path);
    return r.status === "ok" ? r.node : r.status === "error" ? null : "wait";
  }

  private fields(path: readonly number[]): readonly TemplateNode[] | Wait {
    const r = this.doc.templateChildren(path, 0, FIELDS);
    return r.status === "ok" ? r.node : r.status === "error" ? [] : "wait";
  }

  private isRecords(path: readonly number[]): boolean | Wait {
    const key = path.join(".");
    const had = this.lists.get(key);
    if (had !== undefined) return had;
    const n = this.node(path);
    if (n === "wait") return n;
    const is = n !== null && isArchiveList(this.doc, n);
    this.lists.set(key, is);
    return is;
  }

  /** Which record of `list` a bit of the file is in. */
  private recordAt(list: readonly number[], bit: number): number | null | Wait {
    const r = this.doc.locate(bit);
    if (r.status !== "ok") return r.status === "error" ? null : "wait";
    return list.every((n, i) => r.node[i] === n) ? (r.node[list.length] ?? null) : null;
  }

  /** Which record holds the file that record `at` belongs to: itself, the one
   *  it describes, or null when it belongs to no file or the core does not say
   *  which. */
  private fileOf(list: readonly number[], at: number): number | null | Wait {
    const body = this.fields([...list, at]);
    if (body === "wait") return body;
    const kind = body.find((f) => f.name === "body");
    if (kind === undefined) return null;
    if (kind.type === "LocalFile") return at;
    if (kind.type !== "CentralDirectoryFile" && !kind.type.endsWith("DataDescriptor")) return null;
    const inside = this.fields(kind.path);
    if (inside === "wait") return inside;
    if (kind.type === "CentralDirectoryFile") {
      const header = inside.find((f) => f.aside === true && f.space === 0 && f.read_at !== null)?.read_at ?? null;
      if (header === null) return null;
      const file = this.recordAt(list, header);
      if (file === null || file === "wait") return file;
      const n = this.node([...list, file]);
      return n === "wait" ? n : n?.offset_bits === header ? file : null;
    }
    const sum = inside.find((f) => f.name === "crc32");
    if (sum === undefined) return null;
    const check = this.doc.checkOf(sum.path);
    if (check.status !== "ok") return check.status === "error" ? null : "wait";
    const of = check.node?.unpacked_from ?? check.node?.over ?? null;
    // The bit before the data, which is the end of the file's header, since a
    // file can hold no data at all.
    return of === null || of[0] === 0 ? null : this.recordAt(list, of[0] * 8 - 1);
  }

  /**
   * The colour of the last file, where it needs another than its place gives.
   *
   * The last file's record is followed by the first directory entry, which is
   * usually the first file's. With seven files, or any number that comes round
   * to the same hue, those two would look like one file.
   */
  private seamOf(list: readonly number[]): Seam | Wait {
    const key = list.join(".");
    const had = this.seams.get(key);
    if (had !== undefined) return had;
    const seam = this.findSeam(list);
    if (seam !== "wait") this.seams.set(key, seam);
    return seam;
  }

  private findSeam(list: readonly number[]): Seam | Wait {
    const all = this.node(list);
    if (all === "wait") return all;
    const directory = all === null ? null : this.directoryOf(list, all.child_count);
    if (directory === null || directory === "wait" || directory === 0) return directory === "wait" ? directory : null;
    const first = this.fileOf(list, directory);
    const last = this.fileOf(list, directory - 1);
    if (first === "wait" || last === "wait") return "wait";
    if (first === null || last === null || first === last || sectionColor(first) !== sectionColor(last)) return null;
    const before = last === 0 ? null : this.fileOf(list, last - 1);
    if (before === "wait") return before;
    let hue = last + 1;
    while (sectionColor(hue) === sectionColor(last) || (before !== null && sectionColor(hue) === sectionColor(before))) hue++;
    return { file: last, hue };
  }

  /** Which record is the first of the directory, by the address in the record
   *  that ends the archive, or in the ZIP64 one before it. */
  private directoryOf(list: readonly number[], records: number): number | null | Wait {
    for (let i = records - 1; i >= Math.max(0, records - 3); i--) {
      const body = this.fields([...list, i, 1]);
      if (body === "wait") return body;
      const zip64 = body.find((f) => f.name === "record" && f.composite);
      const fields = zip64 === undefined ? body : this.fields(zip64.path);
      if (fields === "wait") return fields;
      if (!fields.some((f) => f.name === "directory_size")) continue;
      const at = Number(fields.find((f) => f.name === "directory_offset")?.value ?? NaN);
      if (Number.isSafeInteger(at) && at !== 0xffffffff) return this.recordAt(list, at * 8);
    }
    return null;
  }
}

/** A file and the number its colour is taken from in place of its own, or null
 *  for an archive with no such file. */
type Seam = { readonly file: number; readonly hue: number } | null;
