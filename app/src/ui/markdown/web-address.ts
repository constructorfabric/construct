import { constructAddress, constructPage } from '../../construct-pages';

/**
 * The address to open, or `null` when it is not one that is opened. Only web addresses and the
 * app's own pages (`construct://plan`) are: anything else an answer links to (`file:`,
 * `javascript:`, another app's scheme) is not.
 */
export function webAddress(raw: unknown): string | null {
  if (typeof raw !== 'string') {
    return null;
  }
  const page = constructPage(raw);
  if (page !== null) {
    return constructAddress(page);
  }
  let url: URL;
  try {
    url = new URL(raw);
  } catch {
    return null;
  }
  return url.protocol === 'https:' || url.protocol === 'http:' ? url.href : null;
}
