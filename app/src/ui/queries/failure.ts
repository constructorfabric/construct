import { useRef } from 'react';

interface Read {
  readonly error: Error | null;
  readonly isPending: boolean;
  readonly errorUpdateCount: number;
}

/** Query clears the error of a read that never succeeded as soon as the next read starts. A page
 * that polls would then blink between its failure and its loader, so the failure stays until the
 * next read settles. Another key, or a reset one, has no failures yet and starts clean. */
export function useShownError(read: Read): Error | null {
  const last = useRef<Error | null>(null);
  if (read.error) last.current = read.error;
  return read.error ?? (read.isPending && read.errorUpdateCount > 0 ? last.current : null);
}
