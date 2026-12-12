import type { QueryClient } from '@tanstack/react-query';
import {
  Link,
  Outlet,
  createRootRouteWithContext,
  createRoute,
  createRouter,
  lazyRouteComponent,
  redirect,
  useRouterState,
} from '@tanstack/react-router';
import { Search } from 'lucide-react';
import { useEffect, useState } from 'react';
import { isPublicPath, needsSignIn, sanitizeRedirect } from '@/api/auth';
import { setUnauthorizedHandler } from '@/api/client';
import { queryKeys, sessionQueryOptions, statusQueryOptions } from '@/api/queries';
import { isUserScopedQuery, queryClient } from '@/api/queryClient';
import type { ServerStatus, SessionUser } from '@/api/types';
import { MobileTabBar } from '@/components/MobileTabBar';
import { Navbar } from '@/components/Navbar';
import { type CategoryTab, parseCategoryTab } from '@/lib/categories';
import { codeFromSearch } from '@/lib/quickConnect';
import { SearchModal } from '@/components/SearchModal';
import { useRecordBackTrail } from '@/lib/backNavigation';

const HomePage = lazyRouteComponent(() => import('@/routes/HomePage'), 'HomePage');
const MoviesCatalogPage = lazyRouteComponent(() =>
  import('@/routes/CatalogPage').then((m) => ({
    default: function MoviesCatalogPage() {
      return <m.CatalogPage type="movie" />;
    },
  })),
);
const ShowsCatalogPage = lazyRouteComponent(() =>
  import('@/routes/CatalogPage').then((m) => ({
    default: function ShowsCatalogPage() {
      return <m.CatalogPage type="show" />;
    },
  })),
);
const CollectionsPage = lazyRouteComponent(
  () => import('@/routes/CollectionsPage'),
  'CollectionsPage',
);
const CollectionDetailPage = lazyRouteComponent(
  () => import('@/routes/CollectionDetailPage'),
  'CollectionDetailPage',
);
const CategoriesPage = lazyRouteComponent(
  () => import('@/routes/CategoriesPage'),
  'CategoriesPage',
);
const CategoryPage = lazyRouteComponent(() => import('@/routes/CategoryPage'), 'CategoryPage');
const MediaDetailPage = lazyRouteComponent(
  () => import('@/routes/MediaDetailPage'),
  'MediaDetailPage',
);
const PlayerPage = lazyRouteComponent(() => import('@/routes/PlayerPage'), 'PlayerPage');
const LoginPage = lazyRouteComponent(() => import('@/routes/LoginPage'), 'LoginPage');
const OnboardingPage = lazyRouteComponent(
  () => import('@/routes/OnboardingPage'),
  'OnboardingPage',
);
const SettingsPage = lazyRouteComponent(() => import('@/routes/SettingsPage'), 'SettingsPage');

function RootLayout() {
  const pathname = useRouterState({ select: (state) => state.location.pathname });
  const [searchOpen, setSearchOpen] = useState(false);
  // Remember where each history entry points, for the in-app Back buttons.
  useRecordBackTrail();

  const hideChrome = pathname.startsWith('/play/') || isPublicPath(pathname);

  useEffect(() => {
    if (hideChrome) {
      setSearchOpen(false);
      return;
    }

    const onKeyDown = (event: KeyboardEvent) => {
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'k') {
        event.preventDefault();
        setSearchOpen((prev) => !prev);
      }
    };

    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [hideChrome]);

  return (
    <div className="min-h-screen bg-[#141110] text-white">
      {!hideChrome && <Navbar onOpenSearch={() => setSearchOpen(true)} />}
      {/* Phones: room under the page for the tab bar and the home indicator. */}
      <main className={hideChrome ? undefined : 'pr-[env(safe-area-inset-right)] pb-[calc(84px+env(safe-area-inset-bottom))] pl-[env(safe-area-inset-left)] md:pb-0'}>
        <Outlet />
      </main>
      {!hideChrome && <MobileTabBar onOpenSearch={() => setSearchOpen(true)} />}
      {searchOpen && !hideChrome && (
        <SearchModal open={searchOpen} onClose={() => setSearchOpen(false)} />
      )}
    </div>
  );
}

function NotFoundView() {
  return (
    <div className="flex min-h-screen flex-col items-center justify-center bg-[#141110] px-6 text-center">
      {/* Exact Kite 7.2 Not Found Film Strip */}
      <div className="flex h-[220px] items-center justify-center gap-3.5">
        <div className="h-[165px] w-[110px] -rotate-8 rounded-[8px] bg-white/[0.04]" />
        <div className="flex h-[195px] w-[130px] items-center justify-center rounded-[10px] border border-dashed border-[#E25B13]/50 bg-white/[0.06] text-[44px] font-extrabold tracking-[-1px] text-[#F0854C]">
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
          className="flex h-[44px] items-center rounded-[22px] bg-white px-[22px] text-[14px] font-semibold text-[#141110] transition hover:bg-white/90"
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

interface RouterContext {
  queryClient: QueryClient;
}

/** Server status and session, or `undefined` when the server can't answer (never blocks navigation). */
async function loadAuthState(
  client: QueryClient,
): Promise<{ status: ServerStatus; user: SessionUser | null } | undefined> {
  // 'always': never pause while the browser reports offline (a LAN NAS can still answer, and
  // otherwise the request timeout and the catch below release navigation).
  const networkMode = 'always' as const;
  try {
    const status = await client.ensureQueryData({ ...statusQueryOptions, networkMode });
    if (!status.apiConnected || !status.onboardingCompleted) return { status, user: null };
    // fetchQuery honours the 60 s staleTime (ensureQueryData would keep a stale user forever).
    let user = await client.fetchQuery({ ...sessionQueryOptions, networkMode });
    // A cached "signed out" may be stale (signed in from another tab): confirm before redirecting.
    if (user === null) {
      user = await client.fetchQuery({ ...sessionQueryOptions, networkMode, staleTime: 0 });
    }
    return { status, user };
  } catch {
    return undefined;
  }
}

const rootRoute = createRootRouteWithContext<RouterContext>()({
  beforeLoad: async ({ context, location }) => {
    if (isPublicPath(location.pathname)) return;
    const auth = await loadAuthState(context.queryClient);
    if (auth && needsSignIn(location.pathname, auth.status, auth.user)) {
      throw redirect({ to: '/login', search: { redirect: location.href } });
    }
  },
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
  component: MoviesCatalogPage,
});

const showsRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: '/shows',
  component: ShowsCatalogPage,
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

const categoriesRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: '/categories',
  validateSearch: (search: Record<string, unknown>): { tab?: 'movies' | 'shows' } => {
    const tab = parseCategoryTab(search.tab);
    return tab && tab !== 'unwatched' ? { tab } : {};
  },
  component: CategoriesPage,
});

const categoryRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: '/categories/$slug',
  validateSearch: (search: Record<string, unknown>): { tab?: CategoryTab } => {
    const tab = parseCategoryTab(search.tab);
    return tab ? { tab } : {};
  },
  component: CategoryPage,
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

export interface LoginSearch {
  redirect?: string;
  reason?: 'expired';
}

const loginRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: '/login',
  validateSearch: (search: Record<string, unknown>): LoginSearch => ({
    redirect: typeof search.redirect === 'string' ? search.redirect : undefined,
    reason: search.reason === 'expired' ? 'expired' : undefined,
  }),
  beforeLoad: async ({ context, search }) => {
    // Already signed in (or nothing to sign in to yet): go where the user was heading.
    const auth = await loadAuthState(context.queryClient);
    if (auth?.status.apiConnected && !auth.status.onboardingCompleted) {
      throw redirect({ to: '/onboarding' });
    }
    if (auth?.status.apiConnected && auth.user) {
      throw redirect({ href: sanitizeRedirect(search.redirect) });
    }
  },
  component: LoginPage,
});

const onboardingRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: '/onboarding',
  component: OnboardingPage,
});

const settingsRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: '/settings',
  // `?tab=account` opens the Account pane; `?code=482913` also fills in a Quick Connect
  // code (CAR-228), for a link a TV app could show as a QR code one day.
  validateSearch: (search: Record<string, unknown>): { tab?: 'account'; code?: string } => {
    const code = codeFromSearch(search.code);
    return {
      ...(search.tab === 'account' || code ? { tab: 'account' as const } : {}),
      ...(code ? { code } : {}),
    };
  },
  component: SettingsPage,
});

const routeTree = rootRoute.addChildren([
  indexRoute,
  moviesRoute,
  showsRoute,
  collectionsRoute,
  collectionDetailRoute,
  categoriesRoute,
  categoryRoute,
  mediaDetailRoute,
  playerRoute,
  loginRoute,
  onboardingRoute,
  settingsRoute,
]);

export const router = createRouter({
  routeTree,
  context: { queryClient },
  defaultPreload: 'intent',
  scrollRestoration: true,
});

// A write rejected because the session is gone sends the user to sign in, then back here.
// The previous user's progress and settings are dropped only once the page that shows them
// is gone: removing them first would blank it (and refetch) during the redirect.
let expiryRedirect: Promise<void> | null = null;
setUnauthorizedHandler(() => {
  queryClient.setQueryData(queryKeys.session, null);
  // A second rejected write during the redirect must not drop the data early.
  if (expiryRedirect) return;
  const dropUserData = () =>
    queryClient.removeQueries({ predicate: isUserScopedQuery });
  // The page on screen, not the one the router is already loading.
  const shown = router.state.resolvedLocation ?? router.state.location;
  if (isPublicPath(shown.pathname)) {
    dropUserData();
    return;
  }
  expiryRedirect = router
    .navigate({ to: '/login', search: { redirect: shown.href, reason: 'expired' } })
    .then(() => {
      // If sign-in sent the user straight back (session restored elsewhere), keep the page.
      if (isPublicPath(router.state.location.pathname)) dropUserData();
    })
    .finally(() => {
      expiryRedirect = null;
    });
});

declare module '@tanstack/react-router' {
  interface Register {
    router: typeof router;
  }
  interface HistoryState {
    /** Set by the account menu's « Quick Connect »: each click is a new navigation, so
     *  Settings opens the Account pane again even when the URL is unchanged. */
    quickConnectAt?: number;
  }
}
