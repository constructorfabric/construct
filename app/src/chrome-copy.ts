import type { Session } from 'electron';
import type { ChromeReader } from './chrome-session';
import type { ChromeSignInState } from './link-panel';

/** How a copy of Chrome's sign-in ended; the pages that offer it say it in their own words. */
export type ChromeCopyOutcome = Extract<ChromeSignInState, { readonly status: 'done' | 'failed' }>;

/**
 * Reads the person's Chrome cookies for these sites and sets them in the session of the page that
 * asked: the part of the copy that the link panel and the Browser page share. `here` says whether
 * the page is still the one the person clicked on (a new link, a closed tab or another address
 * would end it); once it is not, the answer is dropped and `null` comes back, with no more cookie set.
 * It reads nothing of its own accord: the caller calls it from the person's click.
 */
export async function copyChromeSignIn(
  read: ChromeReader,
  session: Session,
  sites: readonly string[],
  here: () => boolean,
): Promise<ChromeCopyOutcome | null> {
  let result: Awaited<ReturnType<ChromeReader>>;
  try {
    result = await read(sites, here);
  } catch {
    result = { ok: false, problem: 'failed' };
  }
  if (!here()) {
    return null;
  }
  if (!result.ok) {
    return { status: 'failed', sites, problem: result.problem };
  }
  let copied = 0;
  for (const cookie of result.cookies) {
    // The person went on while the cookies were being set: the rest are not.
    if (!here()) {
      return null;
    }
    try {
      await session.cookies.set(cookie);
      copied += 1;
    } catch {
      // A cookie the session refuses (a name it does not allow) is left out; the rest go on.
    }
  }
  if (!here()) {
    return null;
  }
  if (copied === 0) {
    return { status: 'failed', sites, problem: 'failed' };
  }
  await session.cookies.flushStore().catch(() => undefined);
  return { status: 'done', sites: result.found, missing: result.missing, profile: result.profile };
}
