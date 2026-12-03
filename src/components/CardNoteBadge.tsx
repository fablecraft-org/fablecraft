export function CardNoteBadge({ count, onOpen, expanded }: {
  count: number;
  onOpen: () => void;
  expanded: boolean;
}) {
  return (
    <button type="button" className="fc-card-note-badge"
      aria-label={expanded ? "Close Notes" : `Open ${count} ${count === 1 ? "note" : "notes"}`}
      aria-expanded={expanded}
      onClick={(event) => { event.stopPropagation(); onOpen(); }}
      onDoubleClick={(event) => event.stopPropagation()}>
      <svg className="fc-reference-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor"
        strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
        <path d="M21 11.5a8.4 8.4 0 0 1-.9 3.8 8.5 8.5 0 0 1-7.6 4.7 8.4 8.4 0 0 1-3.8-.9L3 21l1.9-5.7a8.4 8.4 0 0 1-.9-3.8 8.5 8.5 0 0 1 4.7-7.6 8.4 8.4 0 0 1 3.8-.9h.5a8.5 8.5 0 0 1 8 8z" />
      </svg>
      <span>{count}</span>
    </button>
  );
}
