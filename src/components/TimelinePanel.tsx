import type { ComponentPropsWithRef, ReactNode } from "react";

export function TimelinePanel({ title, onClose, children, ...aside }: Omit<ComponentPropsWithRef<"aside">, "title" | "children"> & {
  title: string;
  onClose: () => void;
  children: ReactNode;
}) {
  return (
    <aside {...aside} className="fc-history-timeline">
      <div className="fc-history-toolbar">
        <h2>{title}</h2>
        <button type="button" className="fc-history-close" aria-label={`Close ${title}`} title={`Close ${title}`}
          onClick={onClose}>×</button>
      </div>
      <div className="fc-history-entries" onFocusCapture={(event) => {
        const list = event.currentTarget;
        const row = event.target.getBoundingClientRect();
        const top = list.getBoundingClientRect().top + list.clientTop;
        const bottom = top + list.clientHeight;
        if (row.top < top || row.height > list.clientHeight) list.scrollTop += row.top - top;
        else if (row.bottom > bottom) list.scrollTop += row.bottom - bottom;
      }}>
        {children}
      </div>
    </aside>
  );
}
