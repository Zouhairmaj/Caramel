import { Link, useRouterState } from '@tanstack/react-router';
import { Search, Settings } from 'lucide-react';

interface NavbarProps {
  onOpenSearch: () => void;
}

const NAV_ITEMS = [
  { to: '/' as const, label: 'Home' },
  { to: '/movies' as const, label: 'Movies' },
  { to: '/shows' as const, label: 'TV Shows' },
];

export function Navbar({ onOpenSearch }: NavbarProps) {
  const pathname = useRouterState({ select: (state) => state.location.pathname });

  return (
    <header className="fixed inset-x-0 top-0 z-40">
      <div className="mx-auto flex h-16 max-w-[1600px] items-center justify-between px-4 sm:px-8 lg:px-12">
        {/* Left: Brand */}
        <Link
          to="/"
          className="flex items-center gap-2.5 rounded-full bg-[#0A0A0B]/55 py-1.5 pr-4 pl-2 backdrop-blur-xl border border-white/[0.08] transition hover:border-white/20"
        >
          <img
            src="/caramel-icon.png"
            alt="Caramel"
            className="h-7 w-7 rounded-lg object-contain"
          />
          <span className="text-[15px] font-semibold tracking-tight text-white">Caramel</span>
        </Link>

        {/* Center: Floating Glass Pill Navigation */}
        <nav
          aria-label="Primary"
          className="flex items-center gap-1 rounded-full border border-white/10 bg-white/[0.06] p-1 backdrop-blur-xl shadow-[0_8px_30px_rgba(0,0,0,0.35)]"
        >
          {NAV_ITEMS.map((item) => {
            const active =
              item.to === '/' ? pathname === '/' : pathname.startsWith(item.to);
            return (
              <Link
                key={item.to}
                to={item.to}
                className={`rounded-full px-4 py-1.5 text-sm font-medium transition-all ${
                  active
                    ? 'bg-white text-[#0A0A0B] shadow-sm'
                    : 'text-white/75 hover:bg-white/[0.08] hover:text-white'
                }`}
              >
                {item.label}
              </Link>
            );
          })}
        </nav>

        {/* Right: Search trigger + Settings */}
        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={onOpenSearch}
            className="flex items-center gap-2.5 rounded-full border border-white/10 bg-white/[0.06] px-3.5 py-1.5 text-sm text-white/75 backdrop-blur-xl transition hover:border-white/20 hover:bg-white/10 hover:text-white"
            aria-label="Search library"
          >
            <Search className="h-4 w-4 text-white/65" />
            <span className="hidden sm:inline">Search</span>
            <kbd className="hidden rounded border border-white/15 bg-black/30 px-1.5 py-0.5 text-[11px] font-medium text-white/60 sm:inline">
              ⌘K
            </kbd>
          </button>

          <Link
            to="/settings"
            aria-label="Settings"
            className={`flex h-9 w-9 items-center justify-center rounded-full border backdrop-blur-xl transition ${
              pathname.startsWith('/settings')
                ? 'border-[#F0A04B]/40 bg-[#F0A04B]/15 text-[#F0A04B]'
                : 'border-white/10 bg-white/[0.06] text-white/75 hover:border-white/20 hover:bg-white/10 hover:text-white'
            }`}
          >
            <Settings className="h-4 w-4" />
          </Link>
        </div>
      </div>
    </header>
  );
}
