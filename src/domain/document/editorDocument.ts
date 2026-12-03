export const EMPTY_EDITOR_DOCUMENT_JSON = JSON.stringify({
  content: [{ type: "paragraph" }],
  type: "doc",
});

export const NEW_CARD_EDITOR_DOCUMENT_JSON = EMPTY_EDITOR_DOCUMENT_JSON;

export interface EditorNode {
  attrs?: Record<string, unknown>;
  content?: EditorNode[];
  marks?: unknown[];
  text?: string;
  type?: string;
}

export function parseContent(contentJson: string): EditorNode | null {
  try {
    return JSON.parse(contentJson) as EditorNode;
  } catch {
    return null;
  }
}

export function isEmptyNoteContent(contentJson: string) {
  function hasProse(node: EditorNode | null): boolean {
    return !!node && (node.type === "cardLink" || (typeof node.text === "string" && Boolean(node.text.trim())) ||
      (Array.isArray(node.content) && node.content.some(hasProse)));
  }

  const document = parseContent(contentJson);
  return document?.type === "doc" && !hasProse(document);
}
