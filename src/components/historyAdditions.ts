import { Extension, type Editor } from "@tiptap/core";
import { Plugin, PluginKey } from "@tiptap/pm/state";
import { Decoration, DecorationSet } from "@tiptap/pm/view";

export type HistoryTextRange = { from: number; to: number };
export const historyAddedClass = "fc-history-text-added";

const key = new PluginKey<DecorationSet>("historyAdditions");

export const HistoryAdditions = Extension.create({
  name: "historyAdditions",
  addProseMirrorPlugins() {
    return [new Plugin<DecorationSet>({
      key,
      state: {
        init: () => DecorationSet.empty,
        apply(transaction, current) {
          const highlights = transaction.getMeta(key) as {
            ranges: readonly HistoryTextRange[]; noteAnchor?: HistoryTextRange;
          } | undefined;
          if (!highlights) return transaction.docChanged ? DecorationSet.empty : current;
          const decorations = highlights.ranges
            .filter(({ from, to }) => from < to && to <= transaction.doc.content.size)
            .map(({ from, to }) => Decoration.inline(from, to, { class: historyAddedClass }));
          const note = highlights.noteAnchor;
          if (note && note.from < note.to && note.to <= transaction.doc.content.size) {
            decorations.push(Decoration.inline(note.from, note.to, { class: "fc-note-anchor" }));
          }
          return DecorationSet.create(transaction.doc, decorations);
        },
      },
      props: { decorations: (state) => key.getState(state) },
    })];
  },
});

export function showHistoryAdditions(editor: Editor, ranges: readonly HistoryTextRange[], noteAnchor?: HistoryTextRange) {
  editor.view.dispatch(editor.state.tr.setMeta(key, { ranges, noteAnchor }).setMeta("addToHistory", false));
}
