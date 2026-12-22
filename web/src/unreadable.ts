// Bytes of a tab that cannot be made: a part of a joined stream that will not
// unpack, which reads as zeroes. The views that draw bytes mark these rather
// than drawing the zeroes, and the ones that read a value from them say why
// instead. Kept apart from the views so the arithmetic can be tested without
// a document. See `Unreadable` in `doc.ts`.

import type { Unreadable, UnreadBits, UnreadState } from "./doc.ts";
import { bitSizeText, UNREAD } from "./strings.ts";

/** What a row says of a field that has no value because its bytes cannot be
 *  read, such as `6 bytes unknown`. Null for a field that has its value. */
export function unreadText(n: { readonly unread?: UnreadBits }): string | null {
  const u = n.unread;
  if (u === undefined) return null;
  return u.bits === 0 ? UNREAD.workedOut(u.state) : UNREAD.bytes(u.bits, u.of, u.state);
}

/** What a view that shows a field's value shows: the value, or what there is
 *  to say of one whose bytes cannot be read. */
export function shownValue(n: { readonly value: string; readonly unread?: UnreadBits }): string {
  return n.value !== "" ? n.value : (unreadText(n) ?? "");
}

/** A row's size. What a structure holding a length in unreadable bytes has is
 *  the room left for it, so that one is the most it can be. */
export function rowSizeText(n: { readonly size_bits: number; readonly composite: boolean; readonly unread?: UnreadBits }): string {
  return n.unread !== undefined && n.composite ? UNREAD.upTo(bitSizeText(n.size_bits)) : bitSizeText(n.size_bits);
}

/** What `unreadText` says, with the reason after it, for a hover. */
export function unreadTitle(n: { readonly unread?: UnreadBits }): string | null {
  return n.unread === undefined ? null : `${unreadText(n)}\n${n.unread.why}`;
}

/** Whether `u` covers any of bytes `at..at + len`. False for no stretch. */
export function reaches(u: { readonly at: number; readonly len: number } | null | undefined, at: number, len: number): boolean {
  return u != null && len > 0 && at < u.at + u.len && at + len > u.at;
}

/** The first of `list` that covers any of bytes `at..at + len`. */
export function stretchAt(list: readonly Unreadable[], at: number, len: number): Unreadable | undefined {
  return list.find((u) => reaches(u, at, len));
}

/** The kinds of reason in `list`, in the order they come, each with its
 *  different reasons, one to a line. */
export function unreadKinds(list: readonly Unreadable[]): readonly { readonly state: UnreadState; readonly why: string }[] {
  const kinds = new Map<UnreadState, Set<string>>();
  for (const u of list) {
    const state = u.state ?? "packed";
    kinds.set(state, (kinds.get(state) ?? new Set()).add(u.why));
  }
  return [...kinds].map(([state, whys]) => ({ state, why: [...whys].join("\n") }));
}

/** The bytes of a stream that cannot be read for one kind of reason, out of all
 *  `of` its bytes. `stream` is the stream's field in a view of the file it is
 *  in, and null in a view of the stream. */
export type UnreadTotal = { readonly state: UnreadState; readonly bytes: number; readonly of: number; readonly stream: StreamField | null };

/** The field a stream is opened from. Two streams can have one name, so it is
 *  the path that says which. */
export type StreamField = { readonly name: string; readonly path: readonly number[] };

/** How many of a stream's `of` bytes are in `holes`, for each kind of reason,
 *  in the order the kinds first come. */
export function unreadTotals(holes: readonly Unreadable[], of: number, stream: StreamField | null = null): UnreadTotal[] {
  const bytes = new Map<UnreadState, number>();
  for (const h of holes) {
    const state = h.state ?? "packed";
    bytes.set(state, (bytes.get(state) ?? 0) + h.len);
  }
  return [...bytes].map(([state, n]) => ({ state, bytes: n, of, stream }));
}

/** `bytes`, read from byte `at`, with every byte inside `u` set to `fill`:
 *  what a view that writes bytes as text writes in their place. */
export function masked(bytes: Uint8Array, at: number, u: { readonly at: number; readonly len: number } | null | undefined, fill: number): Uint8Array {
  if (u == null) return bytes;
  return bytes.map((b, i) => (reaches(u, at + i, 1) ? fill : b));
}

/** How a view that writes bytes as hex writes byte `at` of `read`, a read
 *  that started at byte `from`: its two digits, `??` inside a stretch that
 *  cannot be made, or `··` while the read is still waiting for the file. The
 *  bytes of a read with a stretch that cannot be made are real outside it. */
export function byteHex(
  read: { readonly bytes: Uint8Array; readonly complete: boolean; readonly unreadable?: Unreadable | null; readonly unreadables?: readonly Unreadable[] },
  from: number,
  at: number,
): string {
  if (reaches(read.unreadable, at, 1) || (read.unreadables !== undefined && stretchAt(read.unreadables, at, 1) !== undefined)) return "??";
  if (!read.complete && read.unreadable == null) return "··";
  return (read.bytes[at - from] ?? 0).toString(16).padStart(2, "0");
}

/** Whether `read` is as read as it will get: complete, or short only for
 *  bytes that cannot be made, which no wait brings. */
export function settled(read: { readonly complete: boolean; readonly unreadable?: Unreadable | null }): boolean {
  return read.complete || read.unreadable != null;
}

/** The error opening a run as a file of its own gives for a read whose bytes
 *  cannot be made, or null for one that read. `why` names the part:
 *  `blocks[2].compressed unpacks to 65280 bytes, not the 65281 the file
 *  says`. */
export function unreadableError(read: { readonly unreadable?: Unreadable | null }): Error | null {
  return read.unreadable == null ? null : new Error(`Couldn't open these bytes: some are unreadable (${read.unreadable.why}).`);
}
