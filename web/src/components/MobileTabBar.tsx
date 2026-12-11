import { Link, useRouterState } from '@tanstack/react-router';
import { Film, House, Library, Search, Tv, type LucideIcon } from 'lucide-react';
import { useEffect, useState } from 'react';
import { useMediaItem } from '@/api/queries';
import { NAV_ITEMS, type NavTarget, activeNavTarget } from '@/lib/navigation';

const ICONS: Record<NavTarget, LucideIcon> = {
  '/': House,
  '/movies': Film,
  '/shows': Tv,
  '/collections': Library,
};

/** Pixels scrolled in one direction before the bar hides or comes back (ignores jitter). */
const SCROLL_STEP = 8;

/**
 * Hidden while the page scrolls down, back as soon as it scrolls up or reaches the top.
 * In Safari on iOS the bar sits just above Safari's own floating bar: hiding it gives the
 * page its height back while reading.
 */
function useHideOnScrollDown(): boolean {
  const [hidden, setHidden] = useState(false);
  useEffect(() => {
    let last = window.scrollY;
    const onScroll = () => {
      const y = window.scrollY;
      if (y < 80) setHidden(false);
      else if (y > last + SCROLL_STEP) setHidden(true);
      else if (y < last - SCROLL_STEP) setHidden(false);
      else return;
      last = y;
    };
    window.addEventListener('scroll', onScroll, { passive: true });
    return () => window.removeEventListener('scroll', onScroll);
  }, []);
  return hidden;
}

interface MobileTabBarProps {
  onOpenSearch: () => void;
}

/** Phones only (Kite « Mobile — App Web »): the desktop pill and search, at thumb height. */
export function MobileTabBar({ onOpenSearch }: MobileTabBarProps) {
  const pathname = useRouterState({ select: (state) => state.location.pathname });
  const mediaId = pathname.startsWith('/media/') ? pathname.split('/')[2] : '';
  // Already cached by the title page itself: only tells Movies from Series.
  const { data: media } = useMediaItem(mediaId, mediaId !== '');
  const current = activeNavTarget(pathname, media?.type);
  const hidden = useHideOnScrollDown();

  const item = (active: boolean) =>
    `flex h-full min-w-0 flex-1 flex-col items-center justify-center gap-[3px] text-[10px] font-semibold transition-colors ${
      active ? 'text-[#F0854C]' : 'text-white/55 active:text-white'
    }`;

  return (
    <nav
      aria-label="Primary"
      inert={hidden}
      className={`fixed inset-x-3.5 bottom-[max(12px,env(safe-area-inset-bottom))] z-40 flex h-[58px] items-stretch rounded-[29px] border border-white/[0.08] bg-[#241D19]/[0.92] px-2 shadow-[0_12px_32px_rgba(0,0,0,0.45)] backdrop-blur-xl transition-[transform,opacity] duration-[250ms] ease-[cubic-bezier(0.23,1,0.32,1)] md:hidden ${
        hidden
          ? // Reduced motion: fades out in place instead of sliding away.
            'pointer-events-none translate-y-[calc(100%+40px)] motion-reduce:translate-y-0 motion-reduce:opacity-0'
          : 'translate-y-0'
      }`}
    >
      {NAV_ITEMS.map(({ label, to }) => {
        const Icon = ICONS[to];
        const active = current === to;
        return (
          <Link key={to} to={to} aria-current={active ? 'page' : undefined} className={item(active)}>
            <Icon className="h-5 w-5" strokeWidth={1.9} />
            {label}
          </Link>
        );
      })}
      <button type="button" onClick={onOpenSearch} className={item(false)}>
        <Search className="h-5 w-5" strokeWidth={1.9} />
        Search
      </button>
    </nav>
  );
}
