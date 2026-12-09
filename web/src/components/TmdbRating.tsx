import { useId } from 'react';

/** Lucide « star » outline, drawn on a 24-unit grid. */
const STAR_PATH =
  'M11.525 2.295a.53.53 0 0 1 .95 0l2.31 4.679a2.123 2.123 0 0 0 1.595 1.16l5.166.756a.53.53 0 0 1 .294.904l-3.736 3.638a2.123 2.123 0 0 0-.611 1.878l.882 5.14a.53.53 0 0 1-.771.56l-4.618-2.428a2.122 2.122 0 0 0-1.973 0L6.396 21.01a.53.53 0 0 1-.77-.56l.881-5.139a2.122 2.122 0 0 0-.611-1.879L2.16 9.795a.53.53 0 0 1 .294-.906l5.165-.755a2.122 2.122 0 0 0 1.597-1.16z';

/** Left and right ends of the star's visible shape on the 24-unit grid. */
const STAR_LEFT = 2.16;
const STAR_RIGHT = 21.84;

const STAR_FILL = '#E25B13';

const compactVotes = new Intl.NumberFormat('en', {
  notation: 'compact',
  maximumFractionDigits: 1,
});

/** 29656 → « 29.7K », 1234 → « 1.2K », 812 → « 812 ». */
export function formatVotes(votes: number): string {
  return compactVotes.format(votes);
}

/**
 * How much of each of the 5 stars is filled for a score out of 10: half the score, star by
 * star. 8.2 → 4 full stars and the 5th filled at 10 %.
 */
export function starFills(score: number): number[] {
  const stars = Math.max(0, Math.min(10, score)) / 2;
  return [0, 1, 2, 3, 4].map((i) => Math.round(Math.max(0, Math.min(1, stars - i)) * 100) / 100);
}

function Star({ fill, clipId }: { fill: number; clipId: string }) {
  // Measured on the star's visible width, not on its 24-unit box, so 10 % looks like 10 %.
  const width = (STAR_RIGHT - STAR_LEFT) * fill;
  return (
    <svg viewBox="0 0 24 24" className="h-[18px] w-[18px]" aria-hidden="true">
      <path d={STAR_PATH} fill="rgba(255,255,255,0.22)" />
      {fill > 0 && (
        <>
          <clipPath id={clipId}>
            <rect x={fill >= 1 ? 0 : STAR_LEFT} y="0" width={fill >= 1 ? 24 : width} height="24" />
          </clipPath>
          <path d={STAR_PATH} fill={STAR_FILL} clipPath={`url(#${clipId})`} />
        </>
      )}
    </svg>
  );
}

/**
 * The TMDB score as 5 stars filled to the decimal, then « 8.2 on TMDB · 29.7K votes ».
 * The source and vote count are only named when the server sent the vote count: a score
 * read from a local `.nfo` is not TMDB's, so it is shown without a source.
 */
export function TmdbRating({ score, votes }: { score: number; votes?: number }) {
  const id = useId();
  if (!(score > 0)) return null;
  const label = score.toFixed(1);
  const hasVotes = votes !== undefined && votes > 0;
  return (
    <div
      className="flex items-center gap-3"
      aria-label={
        hasVotes ? `${label} out of 10 on TMDB, ${votes} votes` : `${label} out of 10`
      }
    >
      <div className="flex items-center gap-1">
        {starFills(score).map((fill, i) => (
          <Star key={i} fill={fill} clipId={`${id}-star-${i}`} />
        ))}
      </div>
      <span className="text-[14px] text-white/70">
        <span className="font-semibold text-white">{label}</span>
        {hasVotes && ` on TMDB · ${formatVotes(votes)} votes`}
      </span>
    </div>
  );
}
