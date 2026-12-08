import { useEffect, useState } from 'react';
import { NARROW_QUERY, isNarrow } from './chat-dock-prefs';

/** `true` while the window is narrower than a chat column and a page fit side by side. */
export function useNarrow(): boolean {
  const [narrow, setNarrow] = useState(isNarrow);
  useEffect(() => {
    if (typeof window.matchMedia !== 'function') {
      return undefined;
    }
    const query = window.matchMedia(NARROW_QUERY);
    const change = (): void => {
      setNarrow(query.matches);
    };
    change();
    query.addEventListener('change', change);
    return () => {
      query.removeEventListener('change', change);
    };
  }, []);
  return narrow;
}
