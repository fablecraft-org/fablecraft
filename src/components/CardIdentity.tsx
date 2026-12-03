import type { ReactNode } from "react";
import { LinkIcon } from "./LinkIcon";

interface CardIdentityProps {
  cardLabel: string;
  descendantCount: number;
  compact?: boolean;
  noteBadge?: ReactNode;
  isReference?: boolean;
}

export function CardIdentity({ cardLabel, descendantCount, compact = false, isReference = false, noteBadge }: CardIdentityProps) {
  return (
    <p className={`fc-card-identity${compact ? " fc-card-identity-compact" : ""}`}>
      {isReference ? <LinkIcon label="Reference to a card elsewhere" /> : null}
      {noteBadge}
      {descendantCount > 0 ? <span
        className="fc-descendant-count"
        aria-label={`${descendantCount} descendant ${descendantCount === 1 ? "card" : "cards"}`}
        title={`${descendantCount} descendant ${descendantCount === 1 ? "card" : "cards"}`}
      >
        {descendantCount}
      </span> : null}
      <span>{cardLabel}</span>
    </p>
  );
}
