import { reads, unavailable } from './bridge';
import { queryOptions, useQuery, useQueryClient, type QueryClient } from '@tanstack/react-query';
import { useEffect, useRef } from 'react';
import type { LoadedSettings, SettingsResult } from '../../agent-settings';
import { currentClient } from './client';
import { useShownError } from './failure';

export const settingsOptions = queryOptions({
  queryKey: ['settings'],
  queryFn: async () => {
    const result = await reads()
      .getSettings()
      .catch(() => unavailable);
    if (!result.ok) throw new Error(result.error);
    return result;
  },
});

export function readSettings(client: QueryClient): Promise<SettingsResult> {
  // Dashboard and Memory need collection flags. Settings itself rechecks on every visit.
  return client
    .fetchQuery({ ...settingsOptions, staleTime: 15_000 })
    .catch((error: unknown) =>
      error instanceof Error ? { ok: false as const, error: error.message } : unavailable,
    );
}

/** Reads the settings again. `saved` is what a change just answered: it is shown until then. */
export function refreshSettings(client: QueryClient, saved?: LoadedSettings) {
  if (!currentClient(client)) return;
  void client.cancelQueries({ queryKey: settingsOptions.queryKey });
  if (saved !== undefined) client.setQueryData(settingsOptions.queryKey, saved);
  void client.invalidateQueries({ queryKey: settingsOptions.queryKey });
  void client.invalidateQueries({ queryKey: ['dashboard', 'frame'] });
}

export function useSettings() {
  const client = useQueryClient();
  // A previous consent or Memory snapshot does not establish that Settings opened
  // successfully. After this visit's first success, keep the form on a failed refresh.
  const read = useQuery(settingsOptions);
  const { data, isFetchedAfterMount } = read;
  const error = useShownError(read);
  const accepted = useRef(false);
  if (isFetchedAfterMount && data && !error) accepted.current = true;
  const loaded: SettingsResult | null =
    accepted.current && data
      ? data
      : isFetchedAfterMount && error
        ? { ok: false, error: error.message }
        : null;
  const setLoaded = (merge: (current: SettingsResult | null) => SettingsResult | null) => {
    if (!currentClient(client)) return;
    const key = settingsOptions.queryKey;
    void client.cancelQueries({ queryKey: key });
    client.setQueryData(key, (old) => {
      const next = merge(old ?? null);
      return next?.ok ? next : old;
    });
    void client.invalidateQueries({ queryKey: ['dashboard', 'frame'] });
  };
  return { loaded, setLoaded };
}

/** Both navigation and completion can end a progress stream. Detach exactly once. */
export function useProgressListener() {
  const dispose = useRef<(() => void) | undefined>(undefined);
  useEffect(() => () => dispose.current?.(), []);
  return (stop: () => void) => {
    dispose.current?.();
    const finish = () => {
      if (dispose.current !== finish) return;
      dispose.current = undefined;
      stop();
    };
    dispose.current = finish;
    return finish;
  };
}
