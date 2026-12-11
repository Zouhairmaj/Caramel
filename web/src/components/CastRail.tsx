import { ChevronLeft, ChevronRight } from 'lucide-react';
import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';

interface CastRailProps {
  children: ReactNode;
}

/**
 * Horizontal, full-bleed scroller for the cast row: it runs to the screen edge (no hard crop
 * at the page padding), scrolls with a trackpad or touch, and shows round arrow buttons on
 * hover for mouse users when there is more to see on either side.
 */
export function CastRail({ children }: CastRailProps) {
  const scrollerRef = useRef<HTMLDivElement>(null);
  const [canLeft, setCanLeft] = useState(false);
  const [canRight, setCanRight] = useState(false);

  const update = useCallback(() => {
    const el = scrollerRef.current;
    if (!el) return;
    setCanLeft(el.scrollLeft > 4);
    setCanRight(el.scrollLeft + el.clientWidth < el.scrollWidth - 4);
  }, []);

  useEffect(() => {
    const el = scrollerRef.current;
    if (!el) return;
    update();
    el.addEventListener('scroll', update, { passive: true });
    const observer = new ResizeObserver(update);
    observer.observe(el);
    return () => {
      el.removeEventListener('scroll', update);
      observer.disconnect();
    };
  }, [update]);

  const scrollByPage = (direction: 1 | -1) => {
    const el = scrollerRef.current;
    if (!el) return;
    el.scrollBy({ left: direction * el.clientWidth * 0.8, behavior: 'smooth' });
  };

  const arrowClass =
    'kite-glass-btn absolute top-[60px] z-10 hidden h-10 w-10 -translate-y-1/2 items-center justify-center rounded-full text-white opacity-0 transition-opacity group-hover:opacity-100 focus-visible:opacity-100 md:flex';

  return (
    <div className="group relative -mx-4 md:-mx-12">
      <div
        ref={scrollerRef}
        className="no-scrollbar flex snap-x scroll-px-4 gap-6 overflow-x-auto px-4 pb-2 md:scroll-px-12 md:px-12"
      >
        {children}
      </div>

      {canLeft && (
        <button
          type="button"
          aria-label="Scroll cast left"
          onClick={() => scrollByPage(-1)}
          className={`${arrowClass} left-3`}
        >
          <ChevronLeft className="h-5 w-5" />
        </button>
      )}
      {canRight && (
        <button
          type="button"
          aria-label="Scroll cast right"
          onClick={() => scrollByPage(1)}
          className={`${arrowClass} right-3`}
        >
          <ChevronRight className="h-5 w-5" />
        </button>
      )}
    </div>
  );
}
