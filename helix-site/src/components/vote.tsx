export function Vote({
  score,
  value,
  onVote,
  compact = false,
}: Readonly<{
  score: number;
  value: number;
  onVote: (next: number) => void;
  compact?: boolean;
}>) {
  return (
    <div className="vote" aria-label={`${score} points`}>
      <button
        type="button"
        className={`vote__button${value === 1 ? " vote__button--active-up" : ""}`}
        onClick={() => onVote(value === 1 ? 0 : 1)}
        aria-label="Upvote"
        title="Upvote"
      >
        ▲
      </button>
      <span className="vote__score">{score}</span>
      <button
        type="button"
        className={`vote__button${value === -1 ? " vote__button--active-down" : ""}`}
        onClick={() => onVote(value === -1 ? 0 : -1)}
        aria-label="Downvote"
        title="Downvote"
        style={compact ? { fontSize: 13 } : undefined}
      >
        ▼
      </button>
    </div>
  );
}

export const timeAgo = (seconds: number) => {
  const delta = Math.max(0, Math.floor(Date.now() / 1000) - seconds);
  if (delta < 60) return "just now";
  if (delta < 3600) return `${Math.floor(delta / 60)}m ago`;
  if (delta < 86400) return `${Math.floor(delta / 3600)}h ago`;
  if (delta < 604800) return `${Math.floor(delta / 86400)}d ago`;
  return new Date(seconds * 1000).toLocaleDateString();
};
