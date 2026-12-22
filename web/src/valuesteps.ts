// How a field's value comes out of its bytes, as an ordered list: the bytes,
// the bits of them the field uses, the number those make, and what the format
// calls that number. The At cursor panel draws the list (`stepsview.ts`); this
// file only says what the steps are, with no text for the screen and no DOM.
//
// The list is put together here from the calls the core already answers. A
// step the core gives no answer for is left out rather than guessed: the byte
// order of an enum or a flags word, what a pointer is counted from, how a date
// is split into bits, and which text encoding was used. The plan is for one
// call into the core to return the same list, which would replace `valueSteps`
// and nothing else.
//
// `import type` only from doc.ts: it loads the wasm, and the tests of this
// file run without it.

import type { BitRoles, DecodedStep, Doc, EnumInfo, MapStep, Origin, Relation, Span, TemplateNode } from "./doc.ts";
import { enumNumber } from "./enumeditor.ts";
import { isComputed } from "./flatten.ts";
import { bytesOf, checkedGather, fieldValueBits, leadingInteger, numberOfBits, readAs, type Gather, type GatherOrder, type Reading } from "./viz/bitlayout.ts";

/** What the steps are read from. A `Doc` is one. */
export type StepSource = Pick<Doc, "space" | "joined" | "read" | "spans" | "fieldBytes" | "templateNode" | "typeInfo" | "relations" | "origins" | "checkOf">;

/**
 * One code of a compressed block, taken apart: the step it was, where the
 * bytes it wrote landed, and which stream it belongs to.
 *
 * The stream's path is kept with it because the answers point back into the
 * file through it: the table row that set a code's width is a child of the
 * stream's block, and `[...stream, 1, block, entry_child]` is the way there.
 * Child 1 of a stream is always its blocks; child 0 is what came out.
 */
export type CodeAt = {
  readonly step: DecodedStep;
  /** Which bytes of the unpacked stream the step wrote, or null where the map
   *  could not say. The end mark wrote none. */
  readonly out: MapStep | null;
  readonly stream: readonly number[];
};

/** A variable-length number's bits, and how they join. `gather` is null when
 *  no way of joining them gives the value the core read. */
export type VarintBits = {
  readonly roles: BitRoles;
  readonly gather: Gather | null;
  readonly order: GatherOrder | null;
  readonly reading: Reading;
};

export type ValueStep =
  /** The bytes the field touches, in file order. `from` is where they are: in
   *  the file, or in a stream that was unpacked or joined from parts of it. */
  | { readonly kind: "bytes"; readonly bytes: readonly number[]; readonly from: "file" | "unpacked" | "joined" }
  /** Which bits of those bytes are the field's. `rows` has the digits of each
   *  byte, high bit first, and is null while the bytes are on their way. `addressed`
   *  is whether the bytes have addresses in this document. */
  | { readonly kind: "bits"; readonly offsetBits: number; readonly widthBits: number; readonly lsbFirst: boolean; readonly addressed: boolean; readonly rows: readonly (readonly BitDigit[])[] | null }
  | ({ readonly kind: "gather" } & VarintBits)
  | { readonly kind: "number"; readonly text: string }
  /** The number after its sign is worked out, for a signed or zigzag one. */
  | { readonly kind: "signed"; readonly how: "signed" | "zigzag"; readonly text: string }
  /** The value, where the core does not say how the bits come to it. */
  | { readonly kind: "value"; readonly text: string }
  | { readonly kind: "named"; readonly name: string }
  /** A value worked out from other fields: which, and by what formula. */
  | { readonly kind: "expr"; readonly reads: readonly Origin[]; readonly relation: Relation }
  | ({ readonly kind: "code" } & CodeAt)
  /** The field is a checksum. Comparing it can read a lot of the file, so the
   *  view decides when; see `integrityWidget` in `inspector.ts`. */
  | { readonly kind: "check" };

export type BitDigit = { readonly digit: 0 | 1; readonly used: boolean };

/** The type names the core gives variable-length numbers (`template.rs`,
 *  `Ty::name`). A field of one of these shows its bits even when they cannot be
 *  matched to its value; any other field with a varint's bits, such as a SQLite
 *  serial type, only when they can. */
const VARINT_TYPES: ReadonlySet<string> = new Set(["leb128", "sleb128", "zigzag", "vlq", "varint", "sqlite varint", "EBML ID", "EBML size", "7z number"]);
/** Longest varint the core splits (`MAX_BYTES` in `varintbits.rs`) plus one
 *  for a LEB128 of 64 bits, which can run to ten bytes. */
const MAX_VARINT_BYTES = 10;
/** The widest value whose bits are listed: a machine word. */
const MAX_BITS = 64;
/** The most bytes listed for one number. */
const MAX_BYTES = 16;
/** How far into a structure of a stream to read for the bytes of a field
 *  smaller than a byte. See `touchedBytes`. */
const REACH = 4096;

const NUMBERS: ReadonlySet<TemplateNode["kind"]> = new Set(["uint", "int", "float", "enum", "flags", "unset"]);

function enumOf(doc: StepSource, n: TemplateNode): EnumInfo | null {
  if (n.kind !== "enum") return null;
  const reply = doc.typeInfo(n.path);
  return reply.status === "ok" && reply.node.kind === "enum" ? reply.node : null;
}

/** Whether a field could be a variable-length number, from its node alone. */
export function maybeVarint(n: TemplateNode): boolean {
  return !n.composite && n.space === 0 && (n.kind === "uint" || n.kind === "int" || n.kind === "enum") && n.size_bits > 0 && n.size_bits <= MAX_VARINT_BYTES * 8 && n.size_bits % 8 === 0;
}

/** The bits of a variable-length number, or null for any other field and while
 *  they are being read. */
export function varintBits(doc: StepSource, n: TemplateNode): VarintBits | null {
  if (!maybeVarint(n)) return null;
  const reply = doc.spans(n.offset_bits, n.offset_bits + n.size_bits, 8);
  if (reply.status !== "ok") return null;
  const roles = reply.node.find((x: Span) => x.offset_bits === n.offset_bits && x.size_bits === n.size_bits && x.bits !== null)?.bits ?? null;
  if (roles === null) return null;
  // An enum's text is a name with the number after it, so its number is asked for.
  const info = enumOf(doc, n);
  const checked = checkedGather(roles.groups, n.type, roles.rule, info === null ? n.value : String(info.current));
  if (checked === null && !VARINT_TYPES.has(n.type)) return null;
  return { roles, gather: checked?.gather ?? null, order: checked?.order ?? null, reading: checked?.reading ?? "unsigned" };
}

/**
 * The bytes a field touches, and the address of the first. Null while they are
 * being read, when they cannot be read, and when there are too many to list.
 *
 * `read` only reaches the document's own bytes. A field of a stream inside it
 * is read by path, and the core gives no bytes for a field smaller than a
 * byte, so those come from the nearest structure around it that is whole bytes.
 */
function touchedBytes(doc: StepSource, n: TemplateNode): { first: number; bytes: readonly number[] } | null {
  const [first, count] = bytesOf(fieldValueBits(n.offset_bits, n.size_bits, n.lsb_first));
  if (count === 0 || count > MAX_BYTES) return null;
  if (n.space === 0) {
    const r = doc.read(first, count);
    return r.complete && r.unreadable == null ? { first, bytes: [...r.bytes] } : null;
  }
  for (let i = n.path.length; i >= 0; i--) {
    const at = i === n.path.length ? { status: "ok" as const, node: n } : doc.templateNode(n.path.slice(0, i));
    if (at.status !== "ok" || at.node.space !== n.space) return null;
    const up = at.node;
    if (up.offset_bits % 8 !== 0 || up.size_bits % 8 !== 0) continue;
    const skip = first - up.offset_bits / 8;
    if (skip < 0 || skip + count > REACH) return null;
    const r = doc.fieldBytes(up.path, skip + count);
    if (r.status !== "ok" || r.node.bytes.length < skip + count) return null;
    return { first, bytes: r.node.bytes.slice(skip, skip + count) };
  }
  return null;
}

/** Every bit of the touched bytes, a byte to a row, with the field's marked. */
function digitRows(first: number, bytes: readonly number[], bits: readonly number[]): BitDigit[][] {
  const used = new Set(bits);
  return bytes.map((b, i) => Array.from({ length: 8 }, (_, k) => ({ digit: ((b >> (7 - k)) & 1) as 0 | 1, used: used.has((first + i) * 8 + k) })));
}

/**
 * What the bits of a field smaller than a byte come to: the number they make,
 * and then the value where that is something else, for a signed or a real number.
 *
 * A step of a deflate block's head is a number the decoder worked out and not
 * the one its bits make: HLIT is stored 257 short, and a code length is itself
 * written as a Huffman code. The core does not say which, so only the value is
 * given, even where the two are the same.
 */
function numberSteps(n: TemplateNode, info: EnumInfo | null, number: bigint): ValueStep[] {
  if (info !== null) {
    if (BigInt(Math.trunc(info.current)) === number) return [{ kind: "number", text: enumNumber(info.current, info.hex) }];
    return [{ kind: "value", text: enumNumber(info.current, info.hex) }];
  }
  if (n.kind === "float" || isComputed(n)) return [{ kind: "value", text: n.value }];
  const plain: ValueStep = { kind: "number", text: number.toString() };
  // A flags word is that number, and the panel lists its flags. A slot nobody
  // filled in has a word for its value.
  if (n.kind === "flags" || leadingInteger(n.value) === number) return [plain];
  const signed = readAs(number, n.size_bits, "signed");
  return [plain, leadingInteger(n.value) === signed ? { kind: "signed", how: "signed", text: signed.toString() } : { kind: "value", text: n.value }];
}

/** The fields a computed value was worked out from, each once. The stream a
 *  field was unpacked out of is reported the same way and is not one of them:
 *  it is above the field, and a field a formula reads never is. */
function readsOf(doc: StepSource, path: readonly number[]): Origin[] {
  const reply = doc.origins(path);
  if (reply.status !== "ok") return [];
  const seen = new Set<string>();
  return reply.node.filter((o) => {
    if (o.role !== "value" || (o.path.length < path.length && o.path.every((s, i) => s === path[i]))) return false;
    const key = o.path.join("/");
    if (o.path.length > 0 && seen.has(key)) return false;
    seen.add(key);
    return true;
  });
}

/**
 * The steps from a field's bytes to its value, or none when there is nothing
 * between the two worth a list: a plain number, text, a run of bytes.
 *
 * `code` is given for a code of a compressed block: `at` is null while the
 * block is being read, and for a stream whose codes cannot be taken apart.
 */
export function valueSteps(doc: StepSource, n: TemplateNode, code: { readonly at: CodeAt | null } | null): ValueStep[] {
  const steps: ValueStep[] = [];
  // A structure, or a field that could not be read, has no number of its own.
  // It can still be worked out by a formula or be a checksum.
  const valued = !n.composite && n.unread === undefined;
  const info = valued ? enumOf(doc, n) : null;
  const numeric = valued && NUMBERS.has(n.kind);
  const partial = n.size_bits > 0 && n.size_bits <= MAX_BITS && (n.offset_bits % 8 !== 0 || n.size_bits % 8 !== 0) && (numeric || code !== null);
  const check = isCheck(doc, n.path);
  const said = doc.relations(n.path);
  const relations = said.status === "ok" ? said.node.filter((r) => r.role === "value") : [];
  const varint = valued ? varintBits(doc, n) : null;

  if (n.size_bits > 0 && (numeric || code !== null)) {
    const own = touchedBytes(doc, n);
    // A stream's own tab counts its bytes as space 0, so there the tab says what
    // they are.
    const from = n.space === 0 && doc.space === 0 ? "file" : (n.space === 0 ? doc.joined : n.joined) ? "joined" : "unpacked";
    if (own !== null) steps.push({ kind: "bytes", bytes: own.bytes, from });
    if (partial || code !== null) {
      const bits = fieldValueBits(n.offset_bits, n.size_bits, n.lsb_first);
      const rows = own === null ? null : digitRows(own.first, own.bytes, bits);
      steps.push({ kind: "bits", offsetBits: n.offset_bits, widthBits: n.size_bits, lsbFirst: n.lsb_first, addressed: n.space === 0, rows });
      if (code !== null) {
        if (code.at !== null) steps.push({ kind: "code", ...code.at });
      } else if (own !== null) {
        steps.push(...numberSteps(n, info, numberOfBits(own.bytes, own.first, bits)));
      }
    } else if (varint !== null) {
      steps.push({ kind: "gather", ...varint });
      const g = varint.gather;
      if (g !== null) {
        steps.push({ kind: "number", text: info === null ? g.value.toString() : enumNumber(info.current, info.hex) });
        if (varint.reading !== "unsigned") steps.push({ kind: "signed", how: varint.reading, text: readAs(g.value, g.width, varint.reading).toString() });
      }
    } else if (info !== null) steps.push({ kind: "number", text: enumNumber(info.current, info.hex) });
  }
  const reads = relations.length === 0 ? [] : readsOf(doc, n.path);
  relations.forEach((relation, i) => steps.push({ kind: "expr", reads: i === 0 ? reads : [], relation }));
  const name = info === null ? null : (info.cases.find((c) => c.value === info.current)?.name ?? (info.named === "" ? null : info.named));
  if (name !== null) steps.push({ kind: "named", name });
  if (check) steps.push({ kind: "check" });
  // Bytes and the number they make are what the value box shows already, and so
  // is the name of an enum with no bytes of its own.
  return steps.some((s) => s.kind !== "bytes" && s.kind !== "number" && (s.kind !== "named" || steps.length > 1)) ? steps : [];
}

/** Whether the field is a checksum of bytes the core can name. */
function isCheck(doc: StepSource, path: readonly number[]): boolean {
  const reply = doc.checkOf(path);
  return reply.status === "ok" && reply.node !== null && (reply.node.over ?? reply.node.unpacked_from) !== null;
}
