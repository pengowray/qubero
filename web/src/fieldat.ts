import type { Doc, Span, TemplateReply } from "./doc.ts";

/** What is at an address: the reply of `spans`, with `walk` saying whether a
 *  gap in it is certain ("whole"), may be a field found by asking again
 *  ("going"), or may be one that is not looked for ("stopped"). */
export type FieldAt = { readonly reply: TemplateReply<Span[]>; readonly walk: "going" | "whole" | "stopped" };

/** Ask for the field at `fromBit`. The walk for placed fields can end during
 *  the question that says there is a gap, so the question is then asked again
 *  with the walk behind it. */
export function fieldAt(doc: Pick<Doc, "spans" | "placedWalk">, fromBit: number, toBit: number): FieldAt {
  const walk = doc.placedWalk();
  const reply = doc.spans(fromBit, toBit, 1);
  if (walk !== "going" || reply.status !== "ok" || reply.node[0]?.gap === false) return { reply, walk };
  const now = doc.placedWalk();
  return now === "going" ? { reply, walk } : { reply: doc.spans(fromBit, toBit, 1), walk: now };
}
