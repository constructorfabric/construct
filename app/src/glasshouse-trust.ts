/**
 * Trusted pages of the Glasshouse page. Restricted mode refuses every permission; a site that the
 * person or the packager names here also gets the camera, the microphone and a share of the screen,
 * and the window is left capturable while the page is on such a site, because a site that records
 * the screen would record a hole otherwise. Nothing here names a product: it is a list of origins.
 */

/** The environment variable with the trusted origins, separated by commas. */
export const TRUSTED_ORIGINS_VARIABLE = 'CONSTRUCT_GLASSHOUSE_TRUSTED';

/**
 * The origin of `value` when it can be trusted: an `https` one, or `http` on this computer (a
 * secure context for the camera). Anything else, and anything unparsable, gives `null`.
 */
export function trustedOriginOf(value: unknown): string | null {
  if (typeof value !== 'string') {
    return null;
  }
  try {
    const url = new URL(value.trim());
    const local = url.hostname === 'localhost' || url.hostname === '127.0.0.1';
    return url.protocol === 'https:' || (url.protocol === 'http:' && local) ? url.origin : null;
  } catch {
    return null;
  }
}

/**
 * The origins named by the environment and by the packager (`packaged`), each in its own comma
 * separated text. An entry that is not a trustable origin is dropped, not an error: a typo must not
 * widen the list.
 */
export function trustedOrigins(
  env: Readonly<Record<string, string | undefined>>,
  packaged = '',
): readonly string[] {
  const entries = [env[TRUSTED_ORIGINS_VARIABLE] ?? '', packaged].flatMap((text) =>
    text.split(','),
  );
  const origins = entries.flatMap((entry) => {
    const origin = trustedOriginOf(entry);
    return origin === null ? [] : [origin];
  });
  return [...new Set(origins)];
}

export function isTrusted(address: unknown, trusted: readonly string[]): boolean {
  const origin = trustedOriginOf(address);
  return origin !== null && trusted.includes(origin);
}

const MEDIA_TYPES = ['video', 'audio'];

/**
 * Whether a trusted page may have `permission`: the camera and the microphone (never anything
 * else that `media` stands for), the share of the screen, and the clipboard (which a proctored page
 * reads to know what a student pasted). Every other permission is refused.
 */
export function allowsTrustedPermission(
  permission: string,
  details: { readonly requestingUrl?: string; readonly mediaTypes?: readonly string[] },
  trusted: readonly string[],
): boolean {
  if (!isTrusted(details.requestingUrl, trusted)) {
    return false;
  }
  if (
    permission === 'display-capture' ||
    permission === 'clipboard-read' ||
    permission === 'clipboard-sanitized-write'
  ) {
    return true;
  }
  if (permission !== 'media') {
    return false;
  }
  const types = details.mediaTypes ?? [];
  return types.length > 0 && types.every((type) => MEDIA_TYPES.includes(type));
}

/** The answer to a check (not a request) of a permission: the same list, with the origin as text. */
export function allowsTrustedCheck(
  permission: string,
  requestingOrigin: string,
  mediaType: string | undefined,
  trusted: readonly string[],
): boolean {
  return allowsTrustedPermission(
    permission,
    {
      requestingUrl: requestingOrigin,
      mediaTypes:
        permission === 'media' && mediaType !== undefined && mediaType !== 'unknown'
          ? [mediaType]
          : ['video'],
    },
    trusted,
  );
}

/** One source a page may be given to share: the first screen, or `null` when the page is not trusted. */
export function screenToShare<T>(
  securityOrigin: string | undefined,
  screens: readonly T[],
  trusted: readonly string[],
): T | null {
  return isTrusted(securityOrigin, trusted) ? (screens[0] ?? null) : null;
}
