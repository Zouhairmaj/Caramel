import {
  Link,
  Outlet,
  createRootRoute,
  createRoute,
  createRouter,
  useRouterState,
} from '@tanstack/react-router';
import { useEffect, useState } from 'react';
import { Navbar } from '@/components/Navbar';
import { SearchModal } from '@/components/SearchModal';
import { CatalogPage } from '@/routes/CatalogPage';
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
    <div className="min-h-screen bg-[#0A0A0B] text-[#F5F5F7]">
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
      <img
        src="/caramel-icon.png"
        alt="Caramel"
        className="h-12 w-12 rounded-xl object-contain opacity-85"
      />
      <h1 className="mt-4 text-2xl font-semibold text-white">Page not found</h1>
      <p className="mt-1.5 text-sm text-white/50">
        The requested view does not exist on this Caramel server.
      </p>
      <Link
        to="/"
        className="mt-6 rounded-full bg-white px-6 py-2.5 text-sm font-semibold text-[#0A0A0B] transition hover:bg-white/90"
      >
        Return Home
      </Link>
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
  ): { audio?: string; sub?: string; episode?: string } => ({
    audio: typeof search.audio === 'string' ? search.audio : undefined,
    sub: typeof search.sub === 'string' ? search.sub : undefined,
    episode: typeof search.episode === 'string' ? search.episode : undefined,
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
