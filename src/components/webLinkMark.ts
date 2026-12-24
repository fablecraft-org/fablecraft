import Link from "@tiptap/extension-link";
import { Plugin, PluginKey } from "@tiptap/pm/state";
import type { EditorView } from "@tiptap/pm/view";
import { requestPreview, showPreview } from "../lib/linkPreview";
import { openWebLink, webLinkHref } from "../lib/webLinks";

const pending = new PluginKey<boolean>("standaloneUrlPaste");

export function confirmWebPreview(view: EditorView, event: KeyboardEvent) {
  if (event.key !== "Enter" || event.shiftKey || event.altKey || event.ctrlKey || event.metaKey ||
    event.isComposing || event.keyCode === 229 || view.composing || !view.editable || !pending.getState(view.state)) return false;
  const { selection, tr, schema } = view.state;
  const { parent, parentOffset } = selection.$from;
  const href = webLinkHref(parent.textContent);
  if (!selection.empty || parentOffset !== parent.content.size || !href) return false;
  const from = selection.from - parentOffset;
  const link = schema.marks.link.create({ href, preview: requestPreview(href) });
  tr.addMark(from, selection.from, link).split(selection.from);
  view.dispatch(tr.setStoredMarks([]).scrollIntoView());
  event.preventDefault();
  return true;
}

export const WebLink = Link.extend({
  inclusive: false,
  addAttributes() {
    return { ...this.parent?.(), preview: { default: null, rendered: false } };
  },
  addMarkView() {
    return ({ mark }) => {
      const dom = document.createElement("a");
      const href = webLinkHref(mark.attrs.href);
      dom.className = "fc-web-link";
      if (href) dom.href = href;
      dom.target = "_blank";
      dom.rel = "noopener noreferrer";
      if (mark.attrs.title) dom.title = mark.attrs.title;
      if (href && mark.attrs.preview) {
        dom.dataset.preview = mark.attrs.preview;
        const contentDOM = dom.appendChild(document.createElement("span"));
        showPreview(dom, mark.attrs.preview);
        return { dom, contentDOM };
      }
      return { dom };
    };
  },
  addProseMirrorPlugins() {
    return [
      new Plugin<boolean>({
        key: pending,
        state: {
          init: () => false,
          apply(tr, previous) {
            return tr.getMeta(pending) ?? (previous && !tr.docChanged && !tr.selectionSet);
          },
        },
        props: {
          handlePaste(view, event) {
            const value = event.clipboardData?.getData("text/plain").trim();
            const href = webLinkHref(value);
            const { selection, schema, tr } = view.state;
            const { parent } = selection.$from;
            if (!view.editable || !value || !href || !parent.type.allowsMarkType(schema.marks.link)) return false;
            const link = schema.marks.link.create({ href });
            if (selection.empty) {
              tr.insertText(value).addMark(selection.from, selection.from + value.length, link);
              tr.setMeta(pending, parent.type.name === "paragraph" && !parent.content.size);
            } else {
              tr.addMark(selection.from, selection.to, link);
            }
            view.dispatch(tr.setMeta("uiEvent", "paste").scrollIntoView());
            return true;
          },
          handleDOMEvents: {
            click(_view, event) {
              const anchor = event.target instanceof Element && event.target.closest("a.fc-web-link");
              if (!anchor) return false;
              event.preventDefault();
              event.stopPropagation();
              const href = webLinkHref(anchor.getAttribute("href"));
              if (href) openWebLink(href);
              return true;
            },
          },
        },
      }),
      ...this.parent?.() ?? [],
    ];
  },
}).configure({
  linkOnPaste: false,
  openOnClick: false,
  HTMLAttributes: { class: "fc-web-link" },
});
