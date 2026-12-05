import {
  Link,
  Outlet,
  createRootRoute,
  createRoute,
  createRouter,
  useRouterState,
} from '@tanstack/react-router';
import { Search } from 'lucide-react';
import { useEffect, useState } from 'react';
import { Navbar } from '@/components/Navbar';
import { SearchModal } from '@/components/SearchModal';
import { CatalogPage } from '@/routes/CatalogPage';
import { CollectionDetailPage } from '@/routes/CollectionDetailPage';
import { CollectionsPage } from '@/routes/CollectionsPage';
import { HomePage } from '@/routes/HomePage';
import { MediaDetailPage } from '@/routes/MediaDetailPage';
import { OnboardingPage } from '@/routes/OnboardingPage';
import { PlayerPage } from '@/routes/PlayerPage';
import { SettingsPage } from '@/routes/SettingsPage';

function RootLayout() {
  const pathname = useRouterState({ select: (state) => state.location.pathname });
  const [searchOpen, setSearchOpen] = useState(false);

  const hideChrome = pathname.startsWith('/play/') || pathname.startsWith('/onboarding');

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'k') {
        event.preventDefault();
        setSearchOpen((prev) => !prev);
      }
    };

    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, []);

  return (
    <div className="min-h-screen bg-[#0A0A0B] text-white">
      {!hideChrome && <Navbar onOpenSearch={() => setSearchOpen(true)} />}
      <main>
        <Outlet />
      </main>
      <SearchModal open={searchOpen} onClose={() => setSearchOpen(false)} />
    </div>
  );
}

function NotFoundView() {
  return (
    <div className="flex min-h-screen flex-col items-center justify-center bg-[#0A0A0B] px-6 text-center">
      {/* Exact Kite 7.2 Not Found Film Strip */}
      <div className="flex h-[220px] items-center justify-center gap-3.5">
        <div className="h-[165px] w-[110px] -rotate-8 rounded-[8px] bg-white/[0.04]" />
        <div className="flex h-[195px] w-[130px] items-center justify-center rounded-[10px] border border-dashed border-[#F0A04B]/50 bg-white/[0.06] text-[44px] font-extrabold tracking-[-1px] text-[#F0A04B]">
          404
        </div>
        <div className="h-[165px] w-[110px] rotate-8 rounded-[8px] bg-white/[0.04]" />
      </div>

      <h1 className="mt-6 text-[30px] font-bold tracking-[-0.8px] text-white">
        This title isn&rsquo;t here anymore
      </h1>
      <p className="mt-3 max-w-[480px] text-[15px] leading-[23px] text-white/[0.58]">
        It may have been deleted, or the link you followed is out of date.
      </p>

      <div className="mt-6 flex items-center gap-2.5">
        <Link
          to="/"
          className="flex h-[44px] items-center rounded-[22px] bg-white px-[22px] text-[14px] font-semibold text-[#0A0A0B] transition hover:bg-white/90"
        >
          Go Home
        </Link>
        <button
          type="button"
          onClick={() =>
            window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', metaKey: true }))
          }
          className="flex h-[44px] items-center gap-2 rounded-[22px] bg-white/[0.08] px-5 text-[14px] font-semibold text-white transition hover:bg-white/[0.14]"
        >
          <Search className="h-[15px] w-[15px]" />
          <span>Search Library</span>
          <span className="rounded-[5px] bg-white/10 px-1.5 py-0.5 font-mono text-[11px] text-white/65">
            ⌘K
          </span>
        </button>
      </div>
    </div>
  );
}

const rootRoute = createRootRoute({
  component: RootLayout,
  notFoundComponent: NotFoundView,
});

const indexRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: '/',
  component: HomePage,
});

const moviesRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: '/movies',
  component: () => <CatalogPage type="movie" />,
});

const showsRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: '/shows',
  component: () => <CatalogPage type="show" />,
});

const collectionsRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: '/collections',
  component: CollectionsPage,
});

const collectionDetailRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: '/collections/$id',
  component: CollectionDetailPage,
});

const mediaDetailRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: '/media/$id',
  component: MediaDetailPage,
});

const playerRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: '/play/$id',
  validateSearch: (
    search: Record<string, unknown>,
  ): { audio?: string; sub?: string; episode?: string; stats?: string; panel?: string } => ({
    audio: typeof search.audio === 'string' ? search.audio : undefined,
    sub: typeof search.sub === 'string' ? search.sub : undefined,
    episode: typeof search.episode === 'string' ? search.episode : undefined,
    stats: search.stats !== undefined && search.stats !== null ? String(search.stats) : undefined,
    panel: typeof search.panel === 'string' ? search.panel : undefined,
  }),
  component: PlayerPage,
});

const onboardingRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: '/onboarding',
  component: OnboardingPage,
});

const settingsRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: '/settings',
  component: SettingsPage,
});

const routeTree = rootRoute.addChildren([
  indexRoute,
  moviesRoute,
  showsRoute,
  collectionsRoute,
  collectionDetailRoute,
  mediaDetailRoute,
  playerRoute,
  onboardingRoute,
  settingsRoute,
]);

export const router = createRouter({
  routeTree,
  defaultPreload: 'intent',
  scrollRestoration: true,
});

declare module '@tanstack/react-router' {
  interface Register {
    router: typeof router;
  }
}
