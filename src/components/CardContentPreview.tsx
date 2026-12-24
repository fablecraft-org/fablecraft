import { showPreview } from "../lib/linkPreview";
import { Fragment, type ReactNode } from "react";
import { contentText } from "../domain/document/content";
import { openWebLink, webLinkHref } from "../lib/webLinks";
import { historyAddedClass, type HistoryTextRange } from "./historyAdditions";

interface AnchorPresentation {
  cardLabels?: Record<string, string>;
  onOpenCardLink?: (cardId: string) => void;
  activeAnchoredChildId?: string;
  onOpenAnchoredChild?: (childId: string) => void;
  historyAdditions?: readonly HistoryTextRange[];
  noteAnchor?: HistoryTextRange;
}

interface PreviewMark {
  attrs?: Record<string, unknown>;
  type?: string;
}

interface PreviewNode {
  attrs?: Record<string, unknown>;
  content?: PreviewNode[];
  marks?: PreviewMark[];
  text?: string;
  type?: string;
}

function parsePreviewDocument(contentJson: string) {
  try {
    return JSON.parse(contentJson) as PreviewNode;
  } catch {
    return null;
  }
}

function applyMarks(content: ReactNode, marks: PreviewMark[], anchors: AnchorPresentation) {
  return marks.reduce<ReactNode>((wrappedContent, mark, index) => {
    if (mark.type === "passageAnchor" && typeof mark.attrs?.childCardId === "string") {
      const childId = mark.attrs.childCardId;
      const open = () => anchors.onOpenAnchoredChild?.(childId);
      return (
        <span
          className={`fc-passage-anchor${anchors.activeAnchoredChildId === childId ? " fc-passage-anchor-active" : ""}`}
          data-fc-child-id={childId}
          key={`anchor-${index}`}
          role="link"
          tabIndex={anchors.onOpenAnchoredChild ? 0 : undefined}
          aria-label="Open associated child card"
          onClick={(event) => { event.stopPropagation(); open(); }}
          onKeyDown={(event) => {
            if (event.key === "Enter" || event.key === " ") {
              event.preventDefault();
              event.stopPropagation();
              open();
            }
          }}
        >{wrappedContent}</span>
      );
    }

    if (mark.type === "bold") {
      return <strong key={`bold-${index}`}>{wrappedContent}</strong>;
    }

    if (mark.type === "italic") {
      return <em key={`italic-${index}`}>{wrappedContent}</em>;
    }

    if (mark.type === "strike") {
      return <s key={`strike-${index}`}>{wrappedContent}</s>;
    }

    if (mark.type === "code") {
      return (
        <code
          className="rounded-[8px] bg-[var(--fc-color-surface-strong)] px-1 py-[1px]"
          key={`code-${index}`}
        >
          {wrappedContent}
        </code>
      );
    }

    if (mark.type === "link") {
      const href = webLinkHref(mark.attrs?.href);
      if (href) {
        const preview = typeof mark.attrs?.preview === "string" ? mark.attrs.preview : undefined;
        return <a data-preview={preview} key={preview ?? `link-${index}`}
          ref={(anchor) => { if (anchor && preview) showPreview(anchor, preview); }}
          className="fc-web-link" href={href}
          target="_blank" rel="noopener noreferrer"
          onClick={(event) => {
            event.preventDefault();
            event.stopPropagation();
            openWebLink(href);
          }}
          onDoubleClick={(event) => event.stopPropagation()}>
          {preview ? <span>{wrappedContent}</span> : wrappedContent}
        </a>;
      }
    }

    return wrappedContent;
  }, content);
}

function nodeSize(node: PreviewNode): number {
  if (node.type === "text") return node.text?.length ?? 0;
  if (node.type === "cardLink" || node.type === "hardBreak" || node.type === "horizontalRule") return 1;
  return 2 + (node.content ?? []).reduce((size, child) => size + nodeSize(child), 0);
}

function renderChildren(nodes: PreviewNode[], keyPrefix: string, anchors: AnchorPresentation, position: number) {
  return nodes.map((node, index) => {
    const content = renderNode(node, `${keyPrefix}-${index}`, anchors, position);
    if (anchors.historyAdditions || anchors.noteAnchor) position += nodeSize(node);
    return content;
  });
}

function renderAddedText(text: string, position: number, ranges: readonly HistoryTextRange[] = [], className = historyAddedClass): ReactNode {
  const parts: ReactNode[] = [];
  let offset = 0;
  for (const { from, to } of ranges) {
    const start = Math.max(offset, from - position);
    const end = Math.min(text.length, to - position);
    if (start >= end) continue;
    parts.push(text.slice(offset, start), <span className={className} key={start}>{text.slice(start, end)}</span>);
    offset = end;
  }
  return parts.length ? [...parts, text.slice(offset)] : text;
}

function renderNode(node: PreviewNode, key: string, anchors: AnchorPresentation, position: number): ReactNode {
  if (node.type === "cardLink") {
    const id = String(node.attrs?.targetCardId ?? "");
    const label = anchors.cardLabels?.[id];
    const open = () => { if (label) anchors.onOpenCardLink?.(id); };
    return <span key={key} className={`fc-card-link${label ? "" : " fc-card-link-missing"}`}
      role="link" tabIndex={0} aria-disabled={!label}
      aria-label={label ? `Open card ${label}` : "Missing card"}
      data-fc-card-link={id}
      onClick={(event) => { event.stopPropagation(); open(); }}
      onKeyDown={(event) => {
        if (event.key === "Enter" || event.key === " ") {
          event.preventDefault(); event.stopPropagation(); open();
        }
      }}
    >{label ?? String(node.attrs?.label ?? "Missing card")}</span>;
  }
  if (node.type === "text") {
    return (
      <Fragment key={key}>
        {applyMarks(renderAddedText(node.text ?? "", position, anchors.noteAnchor ? [anchors.noteAnchor] : anchors.historyAdditions,
          anchors.noteAnchor ? "fc-note-anchor" : historyAddedClass), node.marks ?? [], anchors)}
      </Fragment>
    );
  }

  if (node.type === "hardBreak") {
    return <br key={key} />;
  }

  const children = renderChildren(node.content ?? [], key, anchors, position + Number(node.type !== "doc"));

  if (node.type === "doc") {
    return <Fragment key={key}>{children}</Fragment>;
  }

  if (node.type === "paragraph") {
    return (
      <p className="m-0 whitespace-pre-wrap" key={key}>
        {children.length > 0 ? children : <br />}
      </p>
    );
  }

  if (node.type === "heading") {
    const requestedLevel = Number(node.attrs?.level ?? 1);
    const level = Math.min(3, Math.max(1, requestedLevel));

    if (level === 1) {
      return (
        <h1 className="m-0 whitespace-pre-wrap" key={key}>
          {children.length > 0 ? children : <br />}
        </h1>
      );
    }

    if (level === 2) {
      return (
        <h2 className="m-0 whitespace-pre-wrap" key={key}>
          {children.length > 0 ? children : <br />}
        </h2>
      );
    }

    return (
      <h3 className="m-0 whitespace-pre-wrap" key={key}>
        {children.length > 0 ? children : <br />}
      </h3>
    );
  }

  if (node.type === "bulletList") {
    return <ul key={key}>{children}</ul>;
  }

  if (node.type === "orderedList") {
    return <ol key={key}>{children}</ol>;
  }

  if (node.type === "listItem") {
    return <li key={key}>{children.length > 0 ? children : <br />}</li>;
  }

  if (node.type === "blockquote") {
    return (
      <blockquote
        className="border-l-2 border-[var(--fc-color-border)] pl-4 italic"
        key={key}
      >
        {children.length > 0 ? children : <br />}
      </blockquote>
    );
  }

  if (node.type === "codeBlock") {
    return (
      <pre
        className="m-0 whitespace-pre-wrap rounded-[14px] bg-[var(--fc-color-surface-strong)] px-4 py-3 text-[0.95em]"
        key={key}
      >
        <code>{children.length > 0 ? children : node.text ?? ""}</code>
      </pre>
    );
  }

  return <Fragment key={key}>{children}</Fragment>;
}

interface CardContentPreviewProps extends AnchorPresentation {
  contentJson: string;
  placeholder?: string;
}

export function CardContentPreview({
  contentJson,
  cardLabels, onOpenCardLink,
  placeholder = "",
  activeAnchoredChildId,
  onOpenAnchoredChild,
  historyAdditions,
  noteAnchor,
}: CardContentPreviewProps) {
  const fallbackText = contentText(contentJson);

  if (placeholder && fallbackText.trim().length === 0) {
    return (
      <div className="fc-editor fc-preview text-[length:var(--fc-content-size)] leading-[var(--fc-content-line-height)] text-[var(--fc-color-muted)]">
        <p className="m-0 whitespace-pre-wrap italic">{placeholder}</p>
      </div>
    );
  }

  const previewDocument = parsePreviewDocument(contentJson);

  if (!previewDocument) {
    return (
      <div className="fc-editor fc-preview text-[length:var(--fc-content-size)] leading-[var(--fc-content-line-height)] text-[var(--fc-color-text)]">
        <p className="m-0 whitespace-pre-wrap">{fallbackText}</p>
      </div>
    );
  }

  return (
    <div className="fc-editor fc-preview text-[length:var(--fc-content-size)] leading-[var(--fc-content-line-height)] text-[var(--fc-color-text)]">
      {renderNode(previewDocument, "root", { activeAnchoredChildId, onOpenAnchoredChild, cardLabels, onOpenCardLink, historyAdditions, noteAnchor }, 0)}
    </div>
  );
}
