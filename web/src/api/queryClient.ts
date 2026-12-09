import { QueryClient } from '@tanstack/react-query';

export const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      retry: false,
      refetchOnWindowFocus: false,
    },
  },
});

/**
 * Queries that belong to the signed-in user, dropped on sign-in, sign-out and session loss.
 * The session itself and the first-run screens (welcome poster wall) are not: dropping an
 * onboarding request in flight left the wall empty until the page was reloaded.
 */
export function isUserScopedQuery(query: { queryKey: readonly unknown[] }): boolean {
  const scope = query.queryKey[0];
  return scope !== 'auth' && scope !== 'onboarding';
}
