import { getSchema } from "@tiptap/core";
import StarterKit from "@tiptap/starter-kit";
import { StepMap, Transform } from "@tiptap/pm/transform";
import { CardLinkNode } from "../../components/cardLinkNode";
import { PassageAnchorMark } from "../../components/passageAnchorMark";
import { PASSAGE_ANCHOR_MARK } from "./passageAnchors";
import { CARD_LINK_NODE, cardLinkFallbackText } from "./cardLinks";

import type { Transaction } from "@tiptap/pm/state";
import { mapManuscriptPassages } from "./manuscript";
import { referencedCardIds } from "./references";
import type { CardNote, DocumentSnapshot } from "./types";

export function mapNoteAnchors(notes: CardNote[] | undefined, ownerId: string, transaction: Transaction) {
  return notes?.map((note) => {
    if (note.ownerId !== ownerId || !note.anchor) return note;
    const [range] = mapManuscriptPassages([{ id: note.id, ...note.anchor, targetCardIds: [ownerId] }], transaction);
    return { ...note, anchor: range ? { from: range.from, to: range.to } : null };
  });
}

export function canDemoteCard(snapshot: DocumentSnapshot, id: string) {
  return Boolean(snapshot.cards.find((card) => card.id === id)?.parentId)
    && !snapshot.cards.some((card) => card.parentId === id)
    && !snapshot.notes?.some((note) => note.ownerId === id)
    && ![...snapshot.contents, ...(snapshot.notes ?? [])].some((entry) => referencedCardIds(entry.contentJson).includes(id))
    && !snapshot.manuscript?.passages.some((passage) => passage.targetCardIds.includes(id));
}

export function insertNote(notes: CardNote[], note: CardNote, adjacent?: { id: string; direction: -1 | 1 }) {
  const index = adjacent ? notes.findIndex((entry) => entry.id === adjacent.id && entry.ownerId === note.ownerId) : -1;
  if (index < 0) return [...notes, note];
  const position = index + (adjacent?.direction === 1 ? 1 : 0);
  return [...notes.slice(0, position), note, ...notes.slice(position)];
}

let schema: ReturnType<typeof getSchema> | undefined;
function noteCardSchema() {
  return schema ??= getSchema([StarterKit, CardLinkNode, PassageAnchorMark]);
}

export function cardLinkReplacementMap(contentJson: string, mapId: (id: string) => string | null) {
  if (!contentJson.includes(`"${CARD_LINK_NODE}"`)) return StepMap.empty;
  const document = noteCardSchema().nodeFromJSON(JSON.parse(contentJson));
  const replacements: number[] = [];
  document.descendants((node, pos) => {
    if (node.type.name !== CARD_LINK_NODE) return;
    const { targetCardId, label } = node.attrs;
    if (typeof targetCardId === "string" && mapId(targetCardId)) return;
    replacements.push(pos, node.nodeSize, cardLinkFallbackText(label).length);
  });
  return new StepMap(replacements);
}

export function childPassageRange(contentJson: string, childId: string) {
  const doc = noteCardSchema().nodeFromJSON(JSON.parse(contentJson));
  let range: CardNote["anchor"] = null;
  doc.descendants((node, pos) => {
    if (!node.isText || !node.marks.some((mark) =>
      mark.type.name === PASSAGE_ANCHOR_MARK && mark.attrs.childCardId === childId)) return;
    range = { from: range?.from ?? pos, to: pos + node.nodeSize };
  });
  return range;
}

export function addChildPassage(contentJson: string, childId: string, anchor: NonNullable<CardNote["anchor"]>) {
  const doc = noteCardSchema().nodeFromJSON(JSON.parse(contentJson));
  if (anchor.from < 1 || anchor.to > doc.content.size || anchor.to <= anchor.from) return null;
  const type = noteCardSchema().marks[PASSAGE_ANCHOR_MARK]!;
  let eligible = Boolean(doc.textBetween(anchor.from, anchor.to).trim());
  doc.nodesBetween(anchor.from, anchor.to, (node, _pos, parent) => {
    if (node.isText && (!parent?.type.allowsMarkType(type) ||
      node.marks.some((mark) => mark.type === type || mark.type.excludes(type)))) eligible = false;
  });
  return eligible ? JSON.stringify(new Transform(doc).addMark(anchor.from, anchor.to, type.create({ childCardId: childId })).doc.toJSON()) : null;
}

export function splitNoteAnchors(snapshot: DocumentSnapshot, ownerId: string, newId: string,
  split: { before: string; after: string; divide?: { from: number; to: number; afterOffset: number } }) {
  if (!split.divide) return snapshot;
  const { from, to, afterOffset } = split.divide;
  const beforeSize = noteDocumentSize(split.before);
  return { ...snapshot, notes: snapshot.notes?.map((note) => {
    if (note.ownerId !== ownerId || !note.anchor) return note;
    const { anchor } = note;
    if (anchor.from >= to) return { ...note, ownerId: newId,
      anchor: { from: anchor.from - afterOffset, to: anchor.to - afterOffset } };
    const end = Math.min(anchor.to, from, beforeSize);
    return { ...note, anchor: anchor.from < end ? { from: anchor.from, to: end } : null };
  }) };
}

export function noteDocumentSize(contentJson: string) {
  return noteCardSchema().nodeFromJSON(JSON.parse(contentJson)).content.size;
}
