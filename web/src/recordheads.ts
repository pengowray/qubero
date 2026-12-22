// The headings of an archive's records, read as the hex view gets near them.
//
// The listing gives the headings of the parts of a file, and of a long list it
// gives the first two hundred. That is what a list of rows can use. The hex
// view shows the bytes of any place in the file, and in an archive each file's
// record there wants its heading and its lane, whether it is the third or the
// thirty thousandth.
//
// So the view asks here for the records around what it is about to draw. They
// are read in blocks and kept, up to a limit, and those furthest from the view
// go first. A record that has not been read has no heading, which leaves the
// rows it is on shorter than they will be. That does not move anything on
// screen: the view's place in the file is a row and not a distance from the
// top, and the records on screen are read before the rows are drawn.

import type { TemplateNode, TemplateReply } from "./doc.ts";
import { pathKey } from "./flatten.ts";
import type { HexHeading } from "./computedfields.ts";

/** What this needs of a document. */
export type RecordSource = {
  readonly isZip: boolean;
  readonly template: string | null;
  templateNode(path: readonly number[]): TemplateReply<TemplateNode>;
  templateChildren(path: readonly number[], from: number, to: number): TemplateReply<TemplateNode[]>;
  locate(bitOffset: number): TemplateReply<number[]>;
};

/** The formats that are one list of archived files, by template. ZIP is asked
 *  for apart, since it goes by several names. */
const ARCHIVES: ReadonlySet<string> = new Set(["tar", "ar", "cpio"]);

/** Whether a file is one list of archived files. */
export function isArchive(doc: Pick<RecordSource, "isZip" | "template">): boolean {
  return doc.isZip || ARCHIVES.has(doc.template ?? "");
}

/** Whether a node is the list of an archive's records. */
export function isArchiveList(doc: Pick<RecordSource, "isZip" | "template">, n: TemplateNode): boolean {
  if (!n.list || n.space !== 0) return false;
  return doc.isZip ? n.type === "ZipRecord[]" : ARCHIVES.has(doc.template ?? "");
}

/** Records are read this many at a time. */
export const BLOCK = 32;
/** The most blocks kept. */
export const KEPT_BLOCKS = 128;

type Block = { readonly heads: readonly HexHeading[]; readonly from: number; readonly to: number };

/** The list the records are in. */
type List = { readonly head: HexHeading; readonly count: number; readonly from: number; readonly to: number };

export class RecordHeads {
  private readonly doc: RecordSource;
  private list: List | null = null;
  /** The blocks read, by number. */
  private blocks = new Map<number, Block>();

  constructor(doc: RecordSource) {
    this.doc = doc;
  }

  /** Whether the file has a list of records that the listing does not name in
   *  full. */
  get active(): boolean {
    return this.list !== null;
  }

  /** Whether a heading is the one over the list of records. */
  isList(h: HexHeading): boolean {
    return this.list?.head.key === h.key;
  }

  /** How many records have headings now. */
  get size(): number {
    let n = 0;
    for (const b of this.blocks.values()) n += b.heads.length;
    return n;
  }

  /** Whether the last round of asking stopped at an answer that is still being
   *  worked out or whose bytes have not come. Asking for more then would only
   *  take a turn at the same work, which in a large archive that has just been
   *  edited is a sixth of a second each time. */
  private waiting = false;
  get waits(): boolean {
    return this.waiting;
  }

  /** Forget the list and what was read of it. */
  clear(): void {
    this.list = null;
    this.blocks = new Map();
  }

  /** Take the headings the listing gives. What has been read is kept while the
   *  list is the same one, unless `fresh` says the file has changed. False when
   *  the list has to be asked for again, and then nothing has changed. */
  adopt(headings: readonly HexHeading[], fresh: boolean): boolean {
    const was = this.list;
    this.waiting = false;
    const list = this.listIn(headings);
    if (this.waiting) return false;
    this.list = list;
    const same = was !== null && this.list !== null && was.head.key === this.list.head.key && was.count === this.list.count && was.from === this.list.from && was.to === this.list.to;
    if (fresh || !same) this.blocks = new Map();
    return true;
  }

  private listIn(headings: readonly HexHeading[]): List | null {
    if (!isArchive(this.doc)) return null;
    for (const h of headings) {
      if (h.level !== 0 || h.path.length === 0) continue;
      const n = this.doc.templateNode(h.path);
      if (n.status !== "ok" && n.status !== "error") {
        this.waiting = true;
        return null;
      }
      if (n.status !== "ok" || !isArchiveList(this.doc, n.node)) continue;
      const named = headings.reduce((sum, x) => sum + (this.isRecordOf(h, x) ? 1 : 0), 0);
      if (named >= n.node.child_count) return null;
      return { head: h, count: n.node.child_count, from: Math.floor(n.node.offset_bits / 8), to: Math.ceil((n.node.offset_bits + n.node.size_bits) / 8) };
    }
    return null;
  }

  private isRecordOf(list: HexHeading, h: HexHeading): boolean {
    return h.level === 1 && h.path.length === list.path.length + 1 && list.path.every((n, i) => h.path[i] === n);
  }

  /** The listing's headings with the records read so far in place of the ones
   *  it has, in order of offset. */
  merged(headings: readonly HexHeading[]): readonly HexHeading[] {
    const list = this.list?.head;
    if (list === undefined) return headings;
    const mine = [...this.blocks.entries()].sort((a, b) => a[0] - b[0]).flatMap(([, b]) => b.heads);
    const out: HexHeading[] = [];
    let i = 0;
    for (const h of headings) {
      if (this.isRecordOf(list, h)) continue;
      for (; i < mine.length && (mine[i] as HexHeading).offsetBits < h.offsetBits; i++) out.push(mine[i] as HexHeading);
      out.push(h);
    }
    for (; i < mine.length; i++) out.push(mine[i] as HexHeading);
    return out;
  }

  /**
   * Read the records that reach into bytes `[from, to)`, where they have not
   * been read. True when there are any new ones.
   *
   * A record whose bytes have not come yet is left out. Asking for it is what
   * sends for them, and the view draws again when they are here.
   */
  need(from: number, to: number): boolean {
    const list = this.list;
    if (list === null) return false;
    let found = false;
    this.waiting = false;
    const end = Math.min(to, list.to);
    for (let at = Math.max(from, list.from); at < end; ) {
      const had = this.blockAt(at);
      if (had !== null) {
        at = had.to;
        continue;
      }
      const path = this.doc.locate(at * 8);
      const depth = list.head.path.length;
      const index = path.status === "ok" && list.head.path.every((n, i) => path.node[i] === n) ? path.node[depth] : undefined;
      if (index === undefined) {
        this.waiting = path.status !== "ok" && path.status !== "error";
        break;
      }
      const n = Math.floor(index / BLOCK);
      const block = this.blocks.has(n) ? null : this.read(list, n);
      if (block === null || block.to <= at) break;
      this.blocks.set(n, block);
      found = true;
      at = block.to;
    }
    return found;
  }

  private read(list: List, n: number): Block | null {
    const r = this.doc.templateChildren(list.head.path, n * BLOCK, Math.min(list.count, (n + 1) * BLOCK));
    this.waiting = r.status !== "ok" && r.status !== "error";
    if (r.status !== "ok" || r.node.length === 0) return null;
    const first = r.node[0] as TemplateNode;
    const last = r.node.at(-1) as TemplateNode;
    return {
      from: Math.floor(first.offset_bits / 8),
      to: Math.ceil((last.offset_bits + last.size_bits) / 8),
      // What has no fields, such as the empty blocks at the end of a tar, has
      // no heading, as in the listing.
      heads: r.node.filter((k) => k.composite && k.size_bits > 0).map((k) => ({
        key: `h:${pathKey(k.path)}`,
        section: list.head.section,
        level: 1,
        path: k.path,
        name: k.name,
        offsetBits: k.offset_bits,
        sizeBits: k.size_bits,
        color: list.head.color,
      })),
    };
  }

  private blockAt(byte: number): Block | null {
    for (const b of this.blocks.values()) if (b.from <= byte && byte < b.to) return b;
    return null;
  }

  /** Let go of the blocks furthest from a byte, down to the limit. */
  trim(byte: number): void {
    if (this.blocks.size <= KEPT_BLOCKS) return;
    const away = ([, b]: readonly [number, Block]): number => Math.max(b.from - byte, byte - b.to, 0);
    this.blocks = new Map([...this.blocks.entries()].sort((a, b) => away(a) - away(b)).slice(0, KEPT_BLOCKS));
  }
}
