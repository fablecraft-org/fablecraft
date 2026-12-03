import type { CardNote } from "./types";
import { randomId } from "../../lib/randomId";
import { mapCardLinks } from "./cardLinks";
import { cardLinkReplacementMap } from "./notes";
import { EMPTY_EDITOR_DOCUMENT_JSON } from "./editorDocument";
import { cardContent, isContentEffectivelyEmpty, replaceCardContent } from "./content";
import { normalizeDocumentSnapshot } from "./serialization";
import { mapPassageAnchors } from "./passageAnchors";
import { createSiblingAfter, deleteCardSubtree } from "./tree";
import type { CardRecord, DocumentSnapshot } from "./types";

export const CARD_CLIPBOARD_MIME_TYPE = "application/x-fablecraft-card+json";
export const CARD_CLIPBOARD_TEXT_PREFIX = "FABLECRAFT_CARD_CLIPBOARD_V1:";

interface CardClipboardSource {
  documentId: string;
  documentName: string;
  documentPath: string;
  rootCardId: string;
}

export interface CardClipboardDescendantRecord {
  contentJson: string;
  id: string;
  orderIndex: number;
  parentId: string;
  type: "card";
}

interface BaseCardClipboardPayload {
  format: "fablecraft.card";
  operation: "copy" | "cut";
  rootContentJson: string;
  source: CardClipboardSource;
  version: 1;
}

export interface CardContentClipboardPayload extends BaseCardClipboardPayload {
  kind: "content";
}

export interface CardSubtreeClipboardPayload extends BaseCardClipboardPayload {
  descendants: CardClipboardDescendantRecord[];
  notes?: CardNote[];
  kind: "subtree";
}

export type CardClipboardPayload =
  | CardContentClipboardPayload
  | CardSubtreeClipboardPayload;

export interface PasteCardClipboardResult {
  pastedRootCardId: string;
  snapshot: DocumentSnapshot;
}

export function encodeCardClipboardPayload(payload: CardClipboardPayload) {
  return `${CARD_CLIPBOARD_TEXT_PREFIX}${JSON.stringify(payload)}`;
}

export function decodeCardClipboardPayload(value: string) {
  const payloadJson = value.startsWith(CARD_CLIPBOARD_TEXT_PREFIX)
    ? value.slice(CARD_CLIPBOARD_TEXT_PREFIX.length)
    : value;

  try {
    return parseCardClipboardPayload(JSON.parse(payloadJson));
  } catch {
    return null;
  }
}

function sourceForCard(snapshot: DocumentSnapshot, cardId: string): CardClipboardSource {
  return {
    documentId: snapshot.summary.documentId,
    documentName: snapshot.summary.name,
    documentPath: snapshot.summary.path,
    rootCardId: cardId,
  };
}

function cardById(snapshot: DocumentSnapshot, cardId: string) {
  return snapshot.cards.find((card) => card.id === cardId) ?? null;
}

function orderedChildren(cards: CardRecord[], parentId: string) {
  return cards
    .filter((card) => card.parentId === parentId)
    .sort((left, right) => left.orderIndex - right.orderIndex || left.id.localeCompare(right.id));
}

function orderedDescendantCards(cards: CardRecord[], cardId: string) {
  const descendants: CardRecord[] = [];
  const queue = orderedChildren(cards, cardId);

  while (queue.length > 0) {
    const nextCard = queue.shift()!;

    descendants.push(nextCard);
    queue.unshift(...orderedChildren(cards, nextCard.id));
  }

  return descendants;
}

export function createCardCopyPayload(
  snapshot: DocumentSnapshot,
  cardId: string,
): CardContentClipboardPayload {
  if (!cardById(snapshot, cardId)) {
    throw new Error(`Unable to copy missing card ${cardId}.`);
  }

  return {
    format: "fablecraft.card",
    kind: "content",
    operation: "copy",
    rootContentJson: cardContent(snapshot, cardId),
    source: sourceForCard(snapshot, cardId),
    version: 1,
  };
}

function createCardSubtreePayload(
  snapshot: DocumentSnapshot,
  cardId: string,
  operation: "copy" | "cut",
): CardSubtreeClipboardPayload {
  if (!cardById(snapshot, cardId)) {
    throw new Error(`Unable to copy missing card ${cardId}.`);
  }

  const descendants = orderedDescendantCards(snapshot.cards, cardId);
  const owners = new Set([cardId, ...descendants.map((card) => card.id)]);
  const notes = snapshot.notes?.filter((note) => owners.has(note.ownerId));
  return {
    ...(notes?.length ? { notes } : {}),
    descendants: descendants.map((card) => ({
      contentJson: cardContent(snapshot, card.id),
      id: card.id,
      orderIndex: card.orderIndex,
      parentId: card.parentId ?? "",
      type: "card",
    })),
    format: "fablecraft.card",
    kind: "subtree",
    operation,
    rootContentJson: cardContent(snapshot, cardId),
    source: sourceForCard(snapshot, cardId),
    version: 1,
  };
}

export function createCardCutPayload(snapshot: DocumentSnapshot, cardId: string) {
  return createCardSubtreePayload(snapshot, cardId, "cut");
}

export function createCardSubtreeCopyPayload(snapshot: DocumentSnapshot, cardId: string) {
  return createCardSubtreePayload(snapshot, cardId, "copy");
}

export function removeCutSubtree(
  snapshot: DocumentSnapshot,
  cardId: string,
) {
  const card = cardById(snapshot, cardId);

  if (!card) {
    throw new Error(`Unable to remove missing card ${cardId}.`);
  }

  const rootCards = snapshot.cards.filter((candidate) => candidate.parentId === null);
  const isOnlyRootCard = card.parentId === null && rootCards.length === 1;

  if (!isOnlyRootCard) {
    return deleteCardSubtree(snapshot, cardId);
  }

  const removedDescendantIds = new Set(
    orderedDescendantCards(snapshot.cards, cardId).map((descendant) => descendant.id),
  );

  return normalizeDocumentSnapshot(
    replaceCardContent(
      {
        ...snapshot,
        cards: snapshot.cards.filter((candidate) => !removedDescendantIds.has(candidate.id)),
        contents: snapshot.contents.filter((content) => !removedDescendantIds.has(content.cardId)),
        notes: snapshot.notes?.filter((note) => note.ownerId !== cardId && !removedDescendantIds.has(note.ownerId)),
      },
      {
        cardId,
        contentJson: EMPTY_EDITOR_DOCUMENT_JSON,
      },
    ),
  );
}

export function pasteCardClipboardPayload(
  snapshot: DocumentSnapshot,
  targetCardId: string,
  payload: CardClipboardPayload,
  createCardId: () => string,
) {
  return pasteCardClipboardPayloadWithResult(
    snapshot,
    targetCardId,
    payload,
    createCardId,
  ).snapshot;
}

export function pasteCardClipboardPayloadWithResult(
  snapshot: DocumentSnapshot,
  targetCardId: string,
  payload: CardClipboardPayload,
  createCardId: () => string,
): PasteCardClipboardResult {
  const targetHasContent = !isContentEffectivelyEmpty(cardContent(snapshot, targetCardId));
  const targetHasChildren = snapshot.cards.some((card) => card.parentId === targetCardId);
  const copiedSubtree = payload.kind === "subtree" && payload.operation === "copy";
  const shouldReplaceTarget = !copiedSubtree && !targetHasContent && !targetHasChildren;
  const pastedRootCardId = shouldReplaceTarget ? targetCardId : createCardId();
  const pasteTargetSnapshot = shouldReplaceTarget
    ? snapshot
    : createSiblingAfter(snapshot, targetCardId, pastedRootCardId);

  return {
    pastedRootCardId,
    snapshot: pasteCardClipboardPayloadIntoRoot(
      pasteTargetSnapshot,
      pastedRootCardId,
      payload,
      createCardId,
    ),
  };
}

function pasteCardClipboardPayloadIntoRoot(
  snapshot: DocumentSnapshot,
  targetCardId: string,
  payload: CardClipboardPayload,
  createCardId: () => string,
) {
  const targetCard = cardById(snapshot, targetCardId);

  if (!targetCard) {
    throw new Error(`Unable to paste into missing card ${targetCardId}.`);
  }

  if (!isContentEffectivelyEmpty(cardContent(snapshot, targetCardId))) {
    throw new Error("Paste root must be an empty card.");
  }

  if (snapshot.cards.some((card) => card.parentId === targetCardId)) {
    throw new Error("Paste root must not already have children.");
  }

  if (payload.kind === "content") {
    return replaceCardContent(snapshot, {
      cardId: targetCardId,
      contentJson: mapCardLinks(mapPassageAnchors(payload.rootContentJson, () => null), (id) =>
        payload.source.documentId === snapshot.summary.documentId ? id : null),
    });
  }

  const idMap = new Map<string, string>([
    [payload.source.rootCardId, targetCardId],
  ]);
  const nextCards: CardRecord[] = [];
  const nextContents = payload.descendants.map((descendant) => {
    const nextCardId = createCardId();
    const nextParentId = idMap.get(descendant.parentId);

    if (!nextParentId) {
      throw new Error("Clipboard subtree is missing a pasted parent.");
    }

    idMap.set(descendant.id, nextCardId);
    nextCards.push({
      documentId: snapshot.summary.documentId,
      id: nextCardId,
      orderIndex: descendant.orderIndex,
      parentId: nextParentId,
      type: "card",
    });

    return {
      cardId: nextCardId,
      sourceId: descendant.id,
      contentJson: descendant.contentJson,
    };
  });

  const sameDocument = payload.source.documentId === snapshot.summary.documentId;
  const remapLink = (id: string) => idMap.get(id) ?? (sameDocument ? id : null);
  const anchoredOwners = new Set(payload.notes?.flatMap((note) => note.anchor ? [note.ownerId] : []));
  const anchorMaps = new Map<string, ReturnType<typeof cardLinkReplacementMap>>();
  const rewrittenContents = [{
    cardId: targetCardId, sourceId: payload.source.rootCardId, contentJson: payload.rootContentJson,
  }, ...nextContents].map(({ cardId, sourceId, contentJson }) => {
    if (!sameDocument && anchoredOwners.has(sourceId)) {
      anchorMaps.set(sourceId, cardLinkReplacementMap(contentJson, remapLink));
    }
    return {
      cardId,
      contentJson: mapCardLinks(mapPassageAnchors(contentJson, (id) => idMap.get(id) ?? null), remapLink),
    };
  });
  const movedNotes = (payload.notes ?? []).flatMap((note) => {
    const ownerId = idMap.get(note.ownerId);
    if (!ownerId) return [];
    const mapping = anchorMaps.get(note.ownerId);
    const from = note.anchor && (mapping?.map(note.anchor.from) ?? note.anchor.from);
    const to = note.anchor && (mapping?.map(note.anchor.to) ?? note.anchor.to);
    const anchor = from !== null && to !== null && from < to ? { from, to } : null;
    return [{ ...note, id: randomId("note"), ownerId, anchor, contentJson: mapCardLinks(note.contentJson, remapLink) }];
  });

  return normalizeDocumentSnapshot({
    ...snapshot,
    cards: snapshot.cards.concat(nextCards),
    notes: [...(snapshot.notes ?? []), ...movedNotes],
    contents: snapshot.contents.filter((content) => content.cardId !== targetCardId).concat(rewrittenContents),
  });
}

function parseCardClipboardPayload(value: unknown): CardClipboardPayload | null {
  if (!value || typeof value !== "object") {
    return null;
  }

  const payload = value as Record<string, unknown>;

  if (
    payload.format !== "fablecraft.card" ||
    payload.version !== 1 ||
    (payload.kind !== "content" && payload.kind !== "subtree") ||
    (payload.operation !== "copy" && payload.operation !== "cut") ||
    typeof payload.rootContentJson !== "string" ||
    !payload.source ||
    typeof payload.source !== "object"
  ) {
    return null;
  }

  const source = payload.source as Record<string, unknown>;

  if (
    typeof source.rootCardId !== "string" ||
    typeof source.documentId !== "string" ||
    typeof source.documentName !== "string" ||
    typeof source.documentPath !== "string"
  ) {
    return null;
  }

  if (payload.kind === "content") {
    return payload as unknown as CardContentClipboardPayload;
  }

  if (
    !Array.isArray(payload.descendants) ||
    payload.descendants.some(
      (descendant: unknown) =>
        !descendant ||
        typeof descendant !== "object" ||
        typeof (descendant as Record<string, unknown>).id !== "string" ||
        typeof (descendant as Record<string, unknown>).parentId !== "string" ||
        typeof (descendant as Record<string, unknown>).orderIndex !== "number" ||
        (descendant as Record<string, unknown>).type !== "card" ||
        typeof (descendant as Record<string, unknown>).contentJson !== "string",
    )
  ) {
    return null;
  }

  if (payload.notes !== undefined && (!Array.isArray(payload.notes) || payload.notes.some((note) =>
    !note || typeof note.id !== "string" || typeof note.ownerId !== "string" || typeof note.contentJson !== "string" ||
    (note.anchor !== null && (!Number.isSafeInteger(note.anchor?.from) || !Number.isSafeInteger(note.anchor?.to) ||
      note.anchor.from < 1 || note.anchor.from >= note.anchor.to))))) return null;

  return payload as unknown as CardSubtreeClipboardPayload;
}
