import { webAddress } from './external';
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

/**
 * The address a deep link asks the Proctor page to open, or `null`. Same rules as
 * `deepLinkAddress`, for `construct://proctor?url=<address>` instead of `construct://glasshouse?…`.
 */
export function deepLinkProctor(raw: unknown, trusted: readonly string[]): string | null {
  if (typeof raw !== 'string') {
    return null;
  }
  let link: URL;
  try {
    link = new URL(raw.trim());
  } catch {
    return null;
  }
  if (link.protocol !== `${DEEP_LINK_SCHEME}:` || link.hostname !== 'proctor') {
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

/** The two addresses of a split session: the companion page, always trusted, and the exam page. */
export interface SplitLink {
  readonly side: string;
  /** `null` when the link names no exam: the side page opens it itself. */
  readonly main: string | null;
}

/**
 * The two addresses of a split session, checked: the side address must be on a trusted origin; the
 * main address is any web address and may be left out. `null` when either is not allowed, so a main
 * address that is not a web one refuses the whole session instead of opening it without the exam.
 */
export function splitAddresses(
  side: unknown,
  main: unknown,
  trusted: readonly string[],
): SplitLink | null {
  if (typeof side !== 'string' || !isTrusted(side, trusted)) {
    return null;
  }
  const mainAddress = main === null || main === undefined ? null : webAddress(main);
  if (main !== null && main !== undefined && mainAddress === null) {
    return null;
  }
  return { side: new URL(side).href, main: mainAddress };
}

/** `construct://split?side=<address>&main=<address>`, or `null`; see `splitAddresses`. */
export function deepLinkSplit(raw: unknown, trusted: readonly string[]): SplitLink | null {
  if (typeof raw !== 'string') {
    return null;
  }
  let link: URL;
  try {
    link = new URL(raw.trim());
  } catch {
    return null;
  }
  if (link.protocol !== `${DEEP_LINK_SCHEME}:` || link.hostname !== 'split') {
    return null;
  }
  return splitAddresses(link.searchParams.get('side'), link.searchParams.get('main'), trusted);
}
