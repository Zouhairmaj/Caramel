import { X } from 'lucide-react';
import { useEffect, useRef } from 'react';
import type { Trailer } from '@/api/types';
import { trailerEmbedUrl } from '@/lib/trailer';

interface TrailerModalProps {
  trailer: Trailer;
  /** Title of the film or series, read by screen readers. */
  title: string;
  onClose: () => void;
}

/**
 * The trailer in a 16:9 window over the title page (CAR-312). YouTube's player is loaded
 * only now, when the viewer asked for the trailer; closing the window stops the video.
 */
export function TrailerModal({ trailer, title, onClose }: TrailerModalProps) {
  const closeRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    const previous = document.activeElement as HTMLElement | null;
    closeRef.current?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.stopPropagation();
        onClose();
      }
    };
    window.addEventListener('keydown', onKey, true);
    return () => {
      window.removeEventListener('keydown', onKey, true);
      previous?.focus?.();
    };
  }, [onClose]);

  return (
    <div
      className="fixed inset-0 z-[60] flex items-center justify-center bg-[#141110]/85 px-4 backdrop-blur-md md:px-10"
      onClick={onClose}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-label={`${title} trailer`}
        className="relative w-full max-w-[min(1100px,calc((100dvh-7rem)*16/9))]"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="mb-3 flex items-center justify-between gap-4">
          <p className="min-w-0 truncate text-[14px] font-semibold text-white/80">
            {trailer.name || 'Trailer'}
          </p>
          <button
            ref={closeRef}
            type="button"
            aria-label="Close trailer"
            onClick={onClose}
            className="kite-glass-btn flex h-9 w-9 shrink-0 items-center justify-center rounded-full text-white"
          >
            <X className="h-4 w-4" />
          </button>
        </div>
        <div className="aspect-video w-full overflow-hidden rounded-[18px] bg-black shadow-2xl">
          <iframe
            src={trailerEmbedUrl(trailer.youtubeKey)}
            title={`${title} trailer`}
            className="h-full w-full border-0"
            allow="autoplay; encrypted-media; picture-in-picture; fullscreen"
            allowFullScreen
            referrerPolicy="strict-origin-when-cross-origin"
          />
        </div>
      </div>
    </div>
  );
}
