// The colour of each part of the file, for every view that shows one as a
// square or a bar: the headings and lanes of the hex view, Contents and the bar
// above it, the headings and file maps of the listing, and "Position in the
// file".

import type { Doc, TemplateNode } from "./doc.ts";
import { sectionColor, UNMAPPED_COLOR } from "./fieldstyle.ts";
import { pathKey } from "./flatten.ts";
import type { OutlineHeading } from "./outline.ts";
import { isArchive, isArchiveList } from "./recordheads.ts";

/** What this needs of a document. */
type Source = Pick<Doc, "isZip" | "template" | "templateNode" | "templateChildren" | "locate" | "checkOf">;

/** A heading, as far as its colour goes. `color` is the colour a part has when
 *  the file is not an archive. */
export type ColoredPart = Pick<OutlineHeading, "key" | "section" | "level" | "path" | "color">;

/** What asking the core for something comes back as while it is on its way. */
type Wait = "wait";

/** The most fields a record of an archive has, and more. */
const FIELDS = 40;

/**
 * What colour a part of the file has.
 *
 * A top-level part has its section's colour, except in an archive. There the
 * colour says which archived file the bytes belong to, so in a ZIP a file's own
 * record, the data descriptor after it and its entry in the directory have one
 * colour between them. A record that belongs to no one file, such as the end
 * of the directory, is grey, and so is the list of all the records.
 *
 * A file's colour comes from the place of its record in the archive, so it is
 * the same in every view. It is worked out only for the records that a view
 * shows, so a long archive is not read through for its colours.
 *
 * Which file a record belongs to is the core's to say. A directory entry reads
 * its file's header a second time and gives the address it read. A data
 * descriptor holds the checksum of its file, and the core says which bytes
 * that is a checksum of. It does not say so where the file is encrypted, and
 * the descriptor is then grey as well.
 */
export class PartColors {
  private readonly doc: Source;
  private kept = new Map<string, string | null>();
  /** The colours from before the file last changed, shown while the new ones
   *  are on their way. */
  private before: ReadonlyMap<string, string | null> = new Map();
  /** By the path of a list: whether it is the records of an archive. */
  private readonly lists = new Map<string, boolean>();
  /** The one file of an archive that does not have the colour its place gives,
   *  by the path of the list. See `seamOf`. */
  private readonly seams = new Map<string, Seam>();
  /** By the path of a list whose records are top-level parts: the section of
   *  its first record. Null until the parts of the file are known. */
  private firsts: ReadonlyMap<string, number> | null = null;

  constructor(doc: Source) {
    this.doc = doc;
  }

  /** Whether an answer since the last `begin` is still on its way. The rest are
   *  not asked for until the next: each would take a turn at the same work, and
   *  in a large archive that has just been edited every turn is long. */
  private waits = false;
  get waiting(): boolean {
    return isArchive(this.doc) && (this.waits || this.firsts === null);
  }

  /** For the start of a draw. */
  begin(): void {
    this.waits = false;
  }

  /** The top-level parts of the file, for `ofPath`. */
  learn(parts: readonly Pick<ColoredPart, "path" | "section">[]): void {
    const firsts = new Map<string, number>();
    for (const p of parts) {
      const at = p.path.at(-1);
      if (at !== undefined) firsts.set(pathKey(p.path.slice(0, -1)), p.section - at);
    }
    this.firsts = firsts;
  }

  /** For when the file or its headings have changed. */
  forget(): void {
    if (this.kept.size > 0) this.before = this.kept;
    this.kept = new Map();
    this.lists.clear();
    this.seams.clear();
  }

  /** The colour of what a heading names, or null for a structure inside a part
   *  that has no colour but the part's. */
  of(h: ColoredPart): string | null {
    const had = this.kept.get(h.key);
    if (had !== undefined) return had;
    const own = h.level === 0 ? h.color : null;
    if (!isArchive(this.doc)) return own;
    const color = this.waits ? "wait" : this.inArchive(h, own);
    // Asked again on the next draw, which the bytes arriving will bring.
    if (color === "wait") {
      this.waits = true;
      const was = this.before.get(h.key);
      return was === undefined ? UNMAPPED_COLOR : was;
    }
    this.kept.set(h.key, color);
    return color;
  }

  /** Whether the structure at a path is the list of an archive's records. */
  isList(path: readonly number[]): boolean {
    return isArchive(this.doc) && this.isRecords(path) === true;
  }

  /** The colour of a record of an archive or of the list of them, for a view
   *  that has its path and not its heading. Null for anything else. */
  ofPath(path: readonly number[]): string | null {
    const at = path.at(-1);
    if (at === undefined || !isArchive(this.doc)) return null;
    const list = path.slice(0, -1);
    const isRecord = this.isRecords(list);
    const isList = isRecord === false && this.isRecords(path);
    if (isRecord === "wait" || isList === "wait") {
      this.waits = true;
      return UNMAPPED_COLOR;
    }
    if (!isRecord) return isList ? UNMAPPED_COLOR : null;
    const key = `h:${pathKey(path)}`;
    const first = this.firsts?.get(pathKey(list));
    if (first === undefined) return this.of({ key, section: 0, level: 1, path, color: "" });
    return this.of({ key, section: first + at, level: 0, path, color: sectionColor(first + at) });
  }

  private inArchive(h: ColoredPart, own: string | null): string | null | Wait {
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
    if (!this.doc.isZip) return sectionColor(h.level === 0 ? h.section : at);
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
    const key = pathKey(path);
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
    const key = pathKey(list);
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

/** The colours of each document, for the views that take the parts of the file
 *  from the listing. The hex view keeps its own, since it goes on showing the
 *  parts as they were while the reader is typing. */
const shared = new WeakMap<object, PartColors>();

export function partColorsFor(doc: Source): PartColors {
  let colors = shared.get(doc);
  if (colors === undefined) shared.set(doc, (colors = new PartColors(doc)));
  return colors;
}
