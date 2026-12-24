import { actions, events, reads } from './bridge';
import { useMutation, useQuery } from '@tanstack/react-query';
import { useEffect, useRef, type RefObject } from 'react';
import type { TrayTarget } from '../../agent-settings';

export function useNeedsMove(): boolean {
  return (
    useQuery({
      queryKey: ['shell', 'needsMove'],
      queryFn: () => reads().getNeedsMove(),
      staleTime: Infinity,
    }).data ?? false
  );
}

export function useUserName(): string {
  return (
    useQuery({
      queryKey: ['shell', 'userName'],
      queryFn: () => reads().getUserName(),
      staleTime: Infinity,
    }).data ?? ''
  );
}

/** Listening consumes a pending click. Share that handshake across Strict Mode's effect replay. */
export function useTrayShow(show: RefObject<(target: TrayTarget) => void>): void {
  const { mutateAsync: listen } = useMutation({
    mutationFn: () => actions().trayListening(),
  });
  const handshake = useRef<Promise<TrayTarget | null> | null>(null);
  useEffect(() => {
    let current = true;
    const stop = events().onTrayShow((target) => {
      current = false;
      show.current(target);
    });
    handshake.current ??= listen().catch(() => null);
    void handshake.current.then((waiting) => {
      if (current && waiting !== null) show.current(waiting);
    });
    return () => {
      current = false;
      stop();
    };
  }, [listen, show]);
}
