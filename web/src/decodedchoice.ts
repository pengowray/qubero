// What the decoded pane shows for the field at the cursor (`decodedpane.ts`):
// the unpacked bytes of a compressed run, the table of a record list, or the
// picture the file is. See "The decoded pane" in docs/DESIGN.md.
//
// Kept apart from the pane so the choice can be tested without a page.

import type { CodecKind, TemplateNode, TemplateReply } from "./doc.ts";
import type { UnicodeEncoding } from "./encodings.ts";

/** What fills the pane. `path` is a field of the file's own template. */
export type Choice =
  /** The bytes a run unpacks to. `refused` is the core's tag when the run
   *  would not unpack. */
  | { readonly kind: "stream"; readonly path: readonly number[]; readonly node: TemplateNode }
  /** A record list as a table. */
  | { readonly kind: "table"; readonly path: readonly number[]; readonly node: TemplateNode }
  /** The picture the whole file is. */
  | { readonly kind: "picture" };

/** As much of a document as the choice reads. */
export type ChoiceSource = {
  templateNode(path: readonly number[]): TemplateReply<TemplateNode>;
  templateChildren(path: readonly number[], from: number, count: number): TemplateReply<TemplateNode[]>;
  /** Whether a format names this list's columns (`records.ts`). */
  isRecordList(node: TemplateNode): boolean;
  /** Whether the file is a picture the browser draws (`contentcard.ts`). */
  readonly picture: boolean;
};

/** The answer is not known yet: a field on the way is still being read. */
export const CHOICE_WAIT = "wait";

/** The most fields of one structure that are looked through for its run. A
 *  structure with more is a list in all but name. */
const FIELDS_LIMIT = 64;

/** The codecs whose output is what was put in: unpacking gives back the text,
 *  picture or file that was stored. A PNG row filter and a JPEG scan are steps
 *  inside one picture and are left to the picture. */
const UNPACKS: readonly (CodecKind | null | undefined)[] = ["compression", "encoding", "scrambling", "stored"];

/** The type of a JPEG's scan. The core counts its codes as compression, which
 *  they are, but what they unpack to is lists of coefficients. */
const JPEG_SCAN = "jpeg scan";

/** Whether this field is a run the pane shows the unpacked bytes of. */
export function isRun(node: TemplateNode): boolean {
  return node.decoded && UNPACKS.includes(node.codec_kind) && node.type !== JPEG_SCAN;
}

/** The one run among a structure's fields, looking also inside a field that
 *  is only the structure's contents (a ZIP record's `body`). Null when there
 *  is none or more than one; `CHOICE_WAIT` while the fields are being read. */
function onlyRunIn(doc: ChoiceSource, node: TemplateNode, depth = 0): TemplateNode | null | typeof CHOICE_WAIT {
  if (node.list || node.child_count === 0 || node.child_count > FIELDS_LIMIT) return null;
  const kids = doc.templateChildren(node.path, 0, node.child_count);
  if (kids.status === "pending" || kids.status === "working") return CHOICE_WAIT;
  if (kids.status !== "ok") return null;
  let found: TemplateNode | null = null;
  for (const kid of kids.node) {
    if (kid.space !== node.space) continue;
    let run: TemplateNode | null = null;
    if (isRun(kid)) run = kid;
    else if (kid.contents && depth === 0) {
      const inner = onlyRunIn(doc, kid, 1);
      if (inner === CHOICE_WAIT) return CHOICE_WAIT;
      run = inner;
    } else if (kid.child_count === 1) {
      // bzip2, xz and zstd keep what the file unpacks to in a list with one
      // item, beside the blocks it was read from.
      const item = doc.templateNode([...kid.path, 0]);
      if (item.status === "pending" || item.status === "working") return CHOICE_WAIT;
      if (item.status === "ok" && item.node.space === node.space && isRun(item.node)) run = item.node;
    }
    if (run === null) continue;
    if (found !== null) return null;
    found = run;
  }
  return found;
}

/**
 * What the pane shows for the field at `path`, a field of the file. The
 * nearest structure round the cursor that has something wins: a run, then a
 * structure holding exactly one run, then a record list. A picture file shows
 * its picture where nothing nearer applies.
 */
export function chooseDecoded(doc: ChoiceSource, path: readonly number[]): Choice | null | typeof CHOICE_WAIT {
  for (let k = path.length; k >= 0; k--) {
    const at = path.slice(0, k);
    const reply = doc.templateNode(at);
    if (reply.status === "pending" || reply.status === "working") return CHOICE_WAIT;
    if (reply.status !== "ok") continue;
    const node = reply.node;
    // A field read inside a stream counts its offset in that stream. The
    // cursor is in the file, so such a field is not where the cursor is.
    if (node.space !== 0) continue;
    if (isRun(node)) return { kind: "stream", path: at, node };
    const run = onlyRunIn(doc, node);
    if (run === CHOICE_WAIT) return CHOICE_WAIT;
    if (run !== null) return { kind: "stream", path: run.path, node: run };
    if (doc.isRecordList(node)) return { kind: "table", path: at, node };
  }
  return doc.picture ? { kind: "picture" } : null;
}

/** The key the pane keeps its content by: two cursor positions with the same
 *  key show the same thing, and nothing is built again. */
export function choiceKey(choice: Choice | null): string {
  if (choice === null) return "none";
  return choice.kind === "picture" ? "picture" : `${choice.kind}:${choice.path.join(".")}`;
}

/** How many bytes from the front of a stream decide whether it is text. */
export const SNIFF_BYTES = 4096;

/**
 * The encoding to read unpacked bytes as text in, or null when they are not
 * text. `whole` is false when `bytes` is only the front of a longer stream,
 * so a character cut off at the end is not held against it.
 *
 * UTF-16 only behind a byte order mark. Anything else has to be valid UTF-8
 * with no control characters but tab, line feed, form feed, carriage return
 * and escape. The names are the core's (`encodings.ts`), since the text view
 * hands the answer to it.
 */
export function textEncodingOf(bytes: Uint8Array, whole: boolean): UnicodeEncoding | null {
  if (bytes.length === 0) return null;
  if (bytes.length >= 2 && bytes.length % 2 === 0 && ((bytes[0] === 0xff && bytes[1] === 0xfe) || (bytes[0] === 0xfe && bytes[1] === 0xff))) {
    return bytes[0] === 0xff ? "UTF-16 LE" : "UTF-16 BE";
  }
  let end = bytes.length;
  if (!whole) {
    // Step back over a character the cut left unfinished: up to three
    // continuation bytes and the byte that leads them.
    let back = 0;
    while (back < 3 && end - back > 0 && ((bytes[end - back - 1] ?? 0) & 0xc0) === 0x80) back++;
    const lead = bytes[end - back - 1] ?? 0;
    if (lead >= 0xc0) end -= back + 1;
  }
  let text: string;
  try {
    text = new TextDecoder("utf-8", { fatal: true }).decode(bytes.subarray(0, end));
  } catch {
    return null;
  }
  // eslint-disable-next-line no-control-regex
  return /[\u0000-\u0008\u000b\u000e-\u001a\u001c-\u001f\u007f]/.test(text) ? null : "UTF-8";
}
