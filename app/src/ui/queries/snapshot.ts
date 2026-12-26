import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useCallback, useRef, useEffect } from 'react';
import type { Bounds } from '../../glasshouse';
import { currentClient } from './client';

/** Subscribe first. A push supersedes the initial read, including during Strict Mode replay. */
export function useSnapshot<T>(
  name: string,
  read: () => Promise<T>,
  subscribe: (listener: (value: T) => void) => () => void,
): T | undefined {
  const client = useQueryClient();
  const { data, refetch } = useQuery({
    queryKey: ['native', name],
    queryFn: () => read(),
    enabled: false,
    gcTime: 0,
  });
  useEffect(() => {
    let live = true;
    let pushed = false;
    const stop = subscribe((value) => {
      if (!live || !currentClient(client)) return;
      pushed = true;
      const queryKey = ['native', name];
      void client.cancelQueries({ queryKey });
      client.setQueryData(queryKey, value);
    });
    if (!pushed) void refetch({ cancelRefetch: false });
    return () => {
      live = false;
      stop();
    };
  }, [client, name, refetch, subscribe]);
  return data;
}

/** No late show reply can replace a newer navigation or restore a hidden view. */
export function useNativeView<T>(
  name: string,
  subscribe: (listener: (value: T) => void) => () => void,
  show: (bounds: Bounds) => Promise<T | null>,
  read?: () => Promise<T>,
) {
  const client = useQueryClient();
  const generation = useRef(0);
  const listen = useCallback(
    (push: (value: T | null) => void) => {
      const off = subscribe((value) => {
        generation.current++;
        push(value);
      });
      return () => {
        generation.current++;
        off();
      };
    },
    [subscribe],
  );
  const state = useSnapshot<T | null>(name, read ?? empty, listen);
  const place = useCallback(
    (bounds: Bounds) => {
      const current = ++generation.current;
      const queryKey = ['native', name];
      void client.cancelQueries({ queryKey });
      void show(bounds).then((value) => {
        if (current === generation.current && value && currentClient(client))
          client.setQueryData(queryKey, value);
      });
    },
    [client, name, show],
  );
  return { state: state ?? null, show: place };
}
async function empty() {
  return null;
}
