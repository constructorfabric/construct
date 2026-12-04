import { isTrusted } from './glasshouse-trust';

/** The scheme the app answers to: `construct://glasshouse?url=<address>`. */
export const DEEP_LINK_SCHEME = 'construct';

/**
 * The address a deep link asks the Glasshouse page to open, or `null`. Only the `glasshouse` target
 * opens, and only an address on a trusted origin: any app or web page can start a link, so a link
 * may not take the restricted page to a site the person did not choose.
 */
export function deepLinkAddress(raw: unknown, trusted: readonly string[]): string | null {
  if (typeof raw !== 'string') {
    return null;
  }
  let link: URL;
  try {
    link = new URL(raw.trim());
  } catch {
    return null;
  }
  if (link.protocol !== `${DEEP_LINK_SCHEME}:` || link.hostname !== 'glasshouse') {
    return null;
  }
  const target = link.searchParams.get('url');
  if (target === null || !isTrusted(target, trusted)) {
    return null;
  }
  return new URL(target).href;
}

/** The first deep link in a command line, which is how Windows and Linux hand one over. */
export function deepLinkInArguments(argv: readonly string[]): string | null {
  return argv.find((argument) => argument.startsWith(`${DEEP_LINK_SCHEME}://`)) ?? null;
}
