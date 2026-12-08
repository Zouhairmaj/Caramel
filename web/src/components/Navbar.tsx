import { Link, useRouterState } from '@tanstack/react-router';
import { ArrowLeft, Search } from 'lucide-react';
import { useMediaItem } from '@/api/queries';
import { AccountMenu } from '@/components/AccountMenu';
import { type BackFallback, useGoBack } from '@/lib/backNavigation';

interface NavbarProps {
  onOpenSearch: () => void;
}

const NAV_ITEMS = [
  { label: 'Home', to: '/' as const },
  { label: 'Movies', to: '/movies' as const },
  { label: 'TV Shows', to: '/shows' as const },
  { label: 'Collections', to: '/collections' as const },
];

/** Where Back goes when we don't know where the user came from (fresh tab, shared link). */
function logicalParent(pathname: string, mediaType: string | undefined): BackFallback {
  if (pathname.startsWith('/collections/')) return { to: '/collections' };
  if (pathname.startsWith('/categories/')) return { to: '/categories' };
  if (mediaType === 'show') return { to: '/shows' };
  if (mediaType === 'movie') return { to: '/movies' };
  return { to: '/' }; // title still loading: Home rather than a guess
}

export function Navbar({ onOpenSearch }: NavbarProps) {
  const pathname = useRouterState({ select: (state) => state.location.pathname });
  const goBack = useGoBack();

  // Detail pages (film, show, collection, category) get the "← Back" pill (Kite "1.7 Category")
  // in place of the logo.
  const hasBack =
    pathname.startsWith('/media/') ||
    pathname.startsWith('/collections/') ||
    pathname.startsWith('/categories/');
  const mediaId = pathname.startsWith('/media/') ? pathname.split('/')[2] : '';
  // Already cached by the page itself: only picks Movies vs TV Shows as the fallback.
  const { data: media } = useMediaItem(mediaId, mediaId !== '');

  return (
    <header className="pointer-events-none fixed inset-x-0 top-6 z-40">
      <div className="flex h-[44px] w-full items-center justify-between px-6 md:px-12">
        {/* Left: Caramel brand or the Back pill */}
        <div className="pointer-events-auto flex items-center">
          {hasBack ? (
            <button
              type="button"
              onClick={() => goBack(logicalParent(pathname, media?.type))}
              className="kite-glass-nav flex h-10 items-center gap-2 rounded-[20px] pr-4 pl-3 text-[14px] font-semibold text-white transition hover:bg-white/15"
            >
              <ArrowLeft className="h-[18px] w-[18px]" strokeWidth={2} />
              Back
            </button>
          ) : (
            <Link to="/" className="group flex items-center gap-[11px]">
              <img
                src="/caramel-icon.png"
                alt="Caramel"
                className="h-[30px] w-[30px] rounded-[7px] object-contain"
              />
              <span className="text-[18px] font-semibold tracking-[-0.5px] text-white">
                Caramel
              </span>
            </Link>
          )}
        </div>

        {/* Center: Floating glass pill navigation */}
        <nav
          aria-label="Primary"
          className="kite-glass-nav pointer-events-auto flex items-center gap-[2px] rounded-[22px] p-1"
        >
          {NAV_ITEMS.map((item) => {
            const active =
              item.to === '/'
                ? // Categories are reached from Home and have no tab of their own.
                  pathname === '/' || pathname.startsWith('/categories')
                : pathname === item.to || pathname.startsWith(`${item.to}/`);

            return (
              <Link
                key={item.to}
                to={item.to}
                className={`flex h-[34px] items-center rounded-[17px] px-4 text-[14px] whitespace-nowrap transition ${
                  active
                    ? 'bg-white/[0.14] font-semibold text-white'
                    : 'font-medium text-white/[0.72] hover:text-white'
                }`}
              >
                {item.label}
              </Link>
            );
          })}
        </nav>

        {/* Right: Search circle + Account menu */}
        <div className="pointer-events-auto flex items-center gap-[10px]">
          <button
            type="button"
            onClick={onOpenSearch}
            aria-label="Search library"
            title="Search (⌘K)"
            className="kite-glass-nav flex h-10 w-10 items-center justify-center rounded-full text-white/85 transition hover:bg-white/[0.14] hover:text-white"
          >
            <Search className="h-[18px] w-[18px]" strokeWidth={1.9} />
          </button>

          <AccountMenu />
        </div>
      </div>
    </header>
  );
}
