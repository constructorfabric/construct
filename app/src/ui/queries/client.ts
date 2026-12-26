import { QueryClient } from '@tanstack/react-query';

/** Each window and each unlocked workspace gets a separate in-memory cache. */
export function createRendererClient(): QueryClient {
  return new QueryClient({
    defaultOptions: {
      queries: {
        // The local agent can answer even when the OS reports no internet connection.
        networkMode: 'always',
        retry: false,
        refetchOnReconnect: false,
        refetchOnWindowFocus: false,
        gcTime: 60_000,
      },
      // Pending mutations without observers recheck on every GC tick. Avoid a zero-delay loop.
      mutations: { networkMode: 'always', retry: false, gcTime: 5000 },
    },
  });
}

const retired = new WeakSet<QueryClient>();
export function retireClient(client: QueryClient): void {
  retired.add(client);
  client.clear();
}

export function currentClient(client: QueryClient): boolean {
  return !retired.has(client);
}
