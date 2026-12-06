import { Check } from 'lucide-react';

interface WatchedBadgeProps {
  className?: string;
}

/** Black circle with a white check, top-right of a poster or episode image: already watched. */
export function WatchedBadge({ className = 'top-2 right-2' }: WatchedBadgeProps) {
  return (
    <span
      role="img"
      aria-label="Watched"
      title="Watched"
      className={`pointer-events-none absolute flex h-7 w-7 items-center justify-center rounded-full bg-black text-white shadow-[0_2px_8px_rgba(0,0,0,0.45)] ${className}`}
    >
      <Check className="h-4 w-4" strokeWidth={3} />
    </span>
  );
}
