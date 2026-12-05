import { Link, useNavigate, useRouterState } from '@tanstack/react-router';
import { ChevronLeft, Search } from 'lucide-react';
import { useServerStatus } from '@/api/queries';

interface NavbarProps {
  onOpenSearch: () => void;
}

const NAV_ITEMS = [
  { label: 'Home', to: '/' as const },
  { label: 'Movies', to: '/movies' as const },
  { label: 'TV Shows', to: '/shows' as const },
  { label: 'Collections', to: '/collections' as const },
];

export function Navbar({ onOpenSearch }: NavbarProps) {
  const pathname = useRouterState({ select: (state) => state.location.pathname });
  const navigate = useNavigate();
  const { data: status } = useServerStatus();

  const isDetail = pathname.startsWith('/media/') || pathname.startsWith('/collections/');
  const isSettings = pathname.startsWith('/settings');
  const backLabel = pathname.startsWith('/collections/') ? 'Collections' : 'Movies';
  const backTo = pathname.startsWith('/collections/') ? '/collections' : '/movies';

  const initial = (status?.account.username?.trim().charAt(0) || 'Z').toUpperCase();

  return (
    <header className="pointer-events-none fixed inset-x-0 top-6 z-40">
      <div className="mx-auto flex h-[44px] w-full max-w-[1440px] items-center justify-between px-6 md:px-12">
        {/* Left: Caramel brand or Detail Back button */}
        <div className="pointer-events-auto flex items-center">
          {isDetail ? (
            <button
              type="button"
              onClick={() => {
                if (window.history.length > 1) {
                  window.history.back();
                } else {
                  void navigate({ to: backTo });
                }
              }}
              className="group flex items-center gap-[10px] text-white/90 transition hover:text-white"
            >
              <span className="kite-glass-nav flex h-10 w-10 items-center justify-center rounded-full transition group-hover:bg-white/15">
                <ChevronLeft className="h-[18px] w-[18px]" strokeWidth={2} />
              </span>
              <span className="text-[14px] font-medium">{backLabel}</span>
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
                ? pathname === '/'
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

        {/* Right: Search circle + Profile / Settings avatar */}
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

          <Link
            to="/settings"
            aria-label="Settings & Account"
            title="Settings"
            className={`flex h-10 w-10 items-center justify-center rounded-full text-[14px] font-semibold transition ${
              isSettings
                ? 'border-[1.5px] border-[#F0A04B] bg-[#F0A04B]/[0.12] text-white'
                : 'kite-glass-nav text-white/90 hover:bg-white/[0.14] hover:text-white'
            }`}
          >
            {initial}
          </Link>
        </div>
      </div>
    </header>
  );
}
