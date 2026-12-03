import { useLayoutEffect, useRef, type CSSProperties, type ReactNode } from "react";
import { CardContentPreview } from "./CardContentPreview";
import { contentTitlePreview } from "../domain/document/content";
import { CardIdentity } from "./CardIdentity";
import type { HistoryTextRange } from "./historyAdditions";

interface TreeCardButtonProps {
  manuscriptTarget?: string;
  manuscriptFooter?: ReactNode;
  documentTitle?: ReactNode;
  noteBadge?: ReactNode;
  cardLabels?: Record<string, string>;
  onOpenCardLink?: (cardId: string) => void;
  isReference?: boolean;
  appearanceId?: string;
  onEdit?: () => void;
  viewportTop?: number | null;
  borderColor: string;
  noteAnchor?: { from: number; to: number };
  cardLabel?: string;
  contentJson: string;
  historyAdditions?: readonly HistoryTextRange[];
  descendantCount?: number;
  activeAnchoredChildId?: string;
  onOpenAnchoredChild?: (childId: string) => void;
  placeholder?: string;
  isActive?: boolean;
  paneActive?: boolean;
  onMeasureHeight?: (height: number) => void;
  onClick: () => void;
  cardWidth?: number;
  minHeight?: number;
  scale?: number;
  titleOnly?: boolean;
  x: number;
  y: number;
}

export function TreeCardButton({
  cardLabels, onOpenCardLink, manuscriptTarget, manuscriptFooter, documentTitle, noteBadge,
  isReference = false, appearanceId, onEdit, viewportTop,
  noteAnchor,
  cardLabel,
  contentJson,
  historyAdditions,
  descendantCount = 0,
  activeAnchoredChildId,
  onOpenAnchoredChild,
  placeholder = "",
  isActive = false,
  paneActive = true,
  onMeasureHeight,
  onClick,
  cardWidth,
  minHeight,
  scale = 1,
  titleOnly = false,
  x,
  y,
}: TreeCardButtonProps) {
  const buttonRef = useRef<HTMLDivElement | null>(null);
  const horizontalPadding = titleOnly ? 20 : isActive ? 33 : 34;
  const topPadding = titleOnly ? (noteBadge ? 34 : 18) : isActive ? 40 : 42;
  const bottomPadding = titleOnly ? 18 : isActive ? 23 : 24;
  const showActiveStyle = isActive && paneActive;
  const renderedShadow = titleOnly
    ? showActiveStyle ? "var(--fc-shadow-overview-card-active)" : "var(--fc-shadow-overview-card)"
    : showActiveStyle ? "var(--fc-shadow-elevated)" : "none";
  const renderedSurface = showActiveStyle
    ? "var(--fc-color-card-surface-active)"
    : "var(--fc-color-card-surface)";

  useLayoutEffect(() => {
    const buttonElement = buttonRef.current;

    if (!buttonElement || !onMeasureHeight) {
      return;
    }

    const measureHeight = () => {
      onMeasureHeight(
        Math.max(buttonElement.offsetHeight, buttonElement.scrollHeight),
      );
    };

    measureHeight();

    const observer = new ResizeObserver(() => {
      if (Math.max(buttonElement.offsetHeight, buttonElement.scrollHeight) > 0) {
        measureHeight();
      }
    });

    observer.observe(buttonElement);

    return () => {
      observer.disconnect();
    };
  }, [contentJson, onMeasureHeight]);

  const preview = (
    <CardContentPreview cardLabels={cardLabels} onOpenCardLink={onOpenCardLink} contentJson={contentJson} placeholder={placeholder}
      historyAdditions={historyAdditions} noteAnchor={noteAnchor}
      activeAnchoredChildId={activeAnchoredChildId} onOpenAnchoredChild={onOpenAnchoredChild} />
  );

  return (
    <div
      data-manuscript-target={manuscriptTarget}
      data-reference={isReference || undefined}
      data-appearance-id={appearanceId}
      className="absolute flex min-h-[var(--fc-card-height)] w-[var(--fc-card-width)] cursor-pointer flex-col justify-start border bg-[var(--fc-color-card-surface)] px-5 py-[10px] text-left transition duration-[var(--fc-animation-ms)] ease-[var(--fc-animation-easing)]"
      onClick={onClick}
      onDoubleClick={isReference ? (event) => { event.stopPropagation(); onEdit?.(); } : undefined}
      ref={buttonRef}
      style={{
        borderColor: "transparent",
        borderWidth: "0px",
        boxShadow: renderedShadow,
        backgroundColor: renderedSurface,
        "--fc-card-content-inset": `${horizontalPadding}px`,
        left: `calc(50% + ${x}px)`,
        minHeight: minHeight ? `${minHeight}px` : undefined,
        opacity: "1",
        paddingBottom: `${bottomPadding}px`,
        paddingLeft: `${horizontalPadding}px`,
        paddingRight: `${horizontalPadding}px`,
        paddingTop: `${topPadding}px`,
        top: viewportTop == null ? `calc(50% + ${y}px)` : `${viewportTop}px`,
        transform: `${viewportTop == null ? "translate(-50%, -50%)" : "translateX(-50%)"} scale(${scale})`,
        transformOrigin: "center",
        width: cardWidth ? `${cardWidth}px` : undefined,
        zIndex: isActive ? 2 : 1,
      } as CSSProperties}
    >
      {documentTitle}
      {cardLabel ? (
        <CardIdentity cardLabel={cardLabel} descendantCount={titleOnly ? 0 : descendantCount} compact={titleOnly} isReference={isReference} noteBadge={noteBadge} />
      ) : null}
      {titleOnly ? (
        <p
          className="fc-overview-card-title m-0 max-w-full overflow-hidden font-[var(--fc-font-ui)] text-[15px] font-semibold leading-[1.25] text-[var(--fc-color-text)]"
          style={{
            display: "-webkit-box",
            WebkitBoxOrient: "vertical",
            WebkitLineClamp: 2,
          }}
        >
          {contentTitlePreview(contentJson)}
        </p>
      ) : preview}
      {manuscriptFooter}
    </div>
  );
}
