// Runs of bytes the file holds as they are: a tar entry's data, or any plain
// run of bytes. Each gets a plan saying what the bytes are and how to load
// them, so the inspector can offer to open them as a document of their own.
// A compressed run is not one of these: it opens as a stream, from the
// listing, and the core unpacks it.
//
// What the bytes are called is the core's answer where the template says the
// field holds a whole file (`TemplateNode.held`): a tar entry's data is the
// file named in its header, and opened under that name it is recognised by
// its extension as a file from disk is.

import { formatBytes, formatOffset } from "./format.ts";
import type { Doc, TemplateNode } from "./doc.ts";
import { unreadableError } from "./unreadable.ts";

/** The most this will open into a tab. Everything opened this way is held in
 *  memory whole, unlike a file on disk, which is streamed. */
export const OPEN_LIMIT = 512 * 1024 * 1024;

export type OpenPlan = {
  /** What the opened document is called: the name of the file the field
   *  holds where the format records one, otherwise the field's name. */
  readonly name: string;
  /** One line about the bytes: `readme.txt · 1.2 KiB`. */
  readonly detail: string;
  /** Where the bytes came from, for the tab's tooltip: parent file, field
   *  and offset. */
  readonly origin: string;
  /** Null when the bytes can be described but not opened: a compression
   *  method nothing here unpacks, or a run over `OPEN_LIMIT`. The detail line
   *  says why. */
  readonly load: (() => Promise<Uint8Array>) | null;
};

/**
 * A plan for the field at `path`, or null when its bytes are not something to
 * open: a number, a structure, a stream, a bit-unaligned run.
 */
export function openPlan(doc: Doc, path: readonly number[], n: TemplateNode): OpenPlan | null {
  if (n.composite || n.kind !== "bytes") return null;
  if (n.offset_bits % 8 !== 0 || n.size_bits % 8 !== 0 || n.size_bits === 0) return null;
  // A field read out of a compressed stream is at an offset of that stream,
  // and everything below slices the file by that number. Opening one would
  // hand over the wrong bytes under the right name.
  if (n.space !== 0) return null;
  // With bytes that cannot be read there is nothing whole to open.
  if (n.unread !== undefined && n.unread.bits > 0) return null;
  const at = n.offset_bits / 8;
  const packed = n.size_bits / 8;
  const name = n.held?.name ?? n.name;
  const where = `${name} in ${doc.name}, ${formatBytes(packed)} at offset ${formatOffset(at * 8)}`;

  // A ZIP entry whose method unpacks is a stream and never gets here. One
  // packed with a method nothing here unpacks is still bytes, and opened as
  // they are they would be packed bytes under the entry's own name. An
  // entry's data has `compression` beside it; an extra field's `data` has
  // not, and opens as it is.
  const siblings = doc.isZip && n.name === "data" ? siblingNodes(doc, path) : [];
  if (siblings.some((x) => x.name === "compression")) {
    const method = numberField(siblings, "compression");
    const named = textField(doc, siblings, "compression");
    return {
      name,
      detail: `${name} · compressed with ${named ?? `method ${method ?? "?"}`}, which this can't decompress`,
      origin: where,
      load: null,
    };
  }

  // Any other run of bytes opens as it is. What it turns out to be is the new
  // tab's question: the usual template sniffing runs on it there, by name as
  // well as by bytes.
  return withLimit(packed, {
    name,
    detail: `${name} · ${formatBytes(packed)}`,
    origin: where,
    load: () => loadBytes(doc, at, packed),
  });
}

/** The same plan, with loading withheld past `OPEN_LIMIT`. */
function withLimit(largest: number, plan: OpenPlan): OpenPlan {
  if (largest <= OPEN_LIMIT) return plan;
  return { ...plan, detail: `${plan.detail} · too big to open here (over ${formatBytes(OPEN_LIMIT)})`, load: null };
}

function siblingNodes(doc: Doc, path: readonly number[]): readonly TemplateNode[] {
  if (path.length === 0) return [];
  const reply = doc.templateChildren(path.slice(0, -1), 0, 128);
  return reply.status === "ok" ? reply.node : [];
}

function numberField(siblings: readonly TemplateNode[], name: string): number | null {
  const f = siblings.find((x) => x.name === name);
  return f === undefined ? null : fieldNumber(f);
}

/** The field's numeric value, or null when there is none. */
export function fieldNumber(f: TemplateNode): number | null {
  const v = Number(f.edit_text);
  if (Number.isFinite(v) && f.edit_text !== "") return v;
  // An enum's edit text is the value's name; the number rides in its shown
  // value: `deflate (8)`.
  const m = /\((\d+)\)\s*$/.exec(f.value);
  return m === null ? null : Number(m[1]);
}

/** The whole text of a sibling text field, or null when there is none. */
function textField(doc: Doc, siblings: readonly TemplateNode[], name: string): string | null {
  const f = siblings.find((x) => x.name === name);
  if (f === undefined) return null;
  if (f.kind === "enum") return f.value === "" ? null : f.value;
  const r = doc.fieldText(f.path);
  if (r.status !== "ok" || r.node.text === "") return null;
  return r.node.text;
}

/** The run's bytes, read in pieces. A run can be up to `OPEN_LIMIT`, more
 *  than the store keeps. On a tab whose bytes were recognised, whose fields
 *  count from the stream's first byte, the run is bytes of the stream, and
 *  the file under them can be more than the store keeps as well. */
async function loadBytes(doc: Doc, at: number, len: number): Promise<Uint8Array> {
  const read = await doc.readLoaded(at, len);
  // Bytes of a joined stream that cannot be made read as zeroes, which are
  // not to be opened as if they were the run.
  const refused = unreadableError(read);
  if (refused !== null) throw refused;
  if (!read.complete) throw new Error("Some of these bytes could not be loaded from the file.");
  return read.bytes;
}
