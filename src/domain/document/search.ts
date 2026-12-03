import { cardContent, contentPreview, contentText } from "./content";
import { buildCardNumberMap } from "./cardNumbers";
import type { DocumentSnapshot } from "./types";

export interface SearchResult {
  cardId: string;
  noteId?: string;
  cardLabel: string;
  excerpt: string;
  matchIndex: number;
}

export function searchDocument(
  snapshot: DocumentSnapshot,
  query: string,
): SearchResult[] {
  const normalizedQuery = query.trim().toLocaleLowerCase();

  if (!normalizedQuery) {
    return [];
  }

  const cardNumbers = buildCardNumberMap(snapshot);

  const entries = [
    ...snapshot.cards.map((card) => ({ cardId: card.id, contentJson: cardContent(snapshot, card.id) })),
    ...(snapshot.notes ?? []).map((note) => ({ cardId: note.ownerId, noteId: note.id, contentJson: note.contentJson })),
  ];
  return entries.map(({ cardId, contentJson, ...note }): SearchResult | null => {
      const plainText = contentText(contentJson);
      const matchIndex = plainText.toLocaleLowerCase().indexOf(normalizedQuery);

      if (matchIndex === -1) {
        return null;
      }

      return {
        cardId,
        ...note,
        cardLabel: cardNumbers[cardId] ?? cardId.toUpperCase(),
        excerpt: contentPreview(contentJson, 120),
        matchIndex,
      };
    })
    .filter((result): result is SearchResult => Boolean(result))
    .sort(
      (left, right) =>
        left.matchIndex - right.matchIndex ||
        left.cardLabel.localeCompare(right.cardLabel),
    );
}
