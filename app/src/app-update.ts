import { isRecord } from './agent-json';
import type { UpdateState } from './app-update-protocol';
import { webAddress } from './external';
import { t } from './translation';

const UPDATE_ADDRESS_VARIABLE = 'CONSTRUCT_UPDATE_URL';

// Put in by `vite.main.config.mts` from `CONSTRUCT_UPDATE_URL` in the environment of the build.
// It is not defined in the unit tests.
declare const __UPDATE_PACKAGED_ADDRESS__: string | undefined;

const feedDeadlineMs = 10_000;

/**
 * The address the updates are published under: the environment's when it is a web address, else
 * the one fixed when the app was built. Null when there is neither: the app does not update.
 */
export function updateAddress(
  env: Readonly<Record<string, string | undefined>>,
  packaged: string | undefined = typeof __UPDATE_PACKAGED_ADDRESS__ === 'undefined'
    ? undefined
    : __UPDATE_PACKAGED_ADDRESS__,
): string | null {
  for (const value of [env[UPDATE_ADDRESS_VARIABLE]?.trim() ?? '', packaged?.trim() ?? '']) {
    const address = webAddress(value);
    if (address !== null) {
      return address.replace(/\/+$/, '');
    }
  }
  return null;
}

/** The manifest of a system and architecture, laid out as the ZIP maker of Electron Forge writes it. */
export const feedAddress = (base: string, platform: string, arch: string): string =>
  `${base}/${platform}/${arch}/RELEASES.json`;

/** The version the manifest names as current, when the manifest has it with a download address. */
export function currentRelease(manifest: unknown): string | null {
  if (!isRecord(manifest) || typeof manifest.currentRelease !== 'string') {
    return null;
  }
  const version = manifest.currentRelease;
  const releases = Array.isArray(manifest.releases) ? (manifest.releases as unknown[]) : [];
  const listed = releases.some(
    (release) =>
      isRecord(release) &&
      release.version === version &&
      isRecord(release.updateTo) &&
      typeof release.updateTo.url === 'string',
  );
  return version !== '' && listed ? version : null;
}

/** The part of Electron's `autoUpdater` (Squirrel.Mac) the updater drives. */
export interface Squirrel {
  readonly setFeedURL: (options: { readonly url: string; readonly serverType: 'json' }) => void;
  readonly checkForUpdates: () => void;
  readonly quitAndInstall: () => void;
  readonly onDownloaded: (listener: () => void) => void;
  readonly onNotAvailable: (listener: () => void) => void;
  readonly onError: (listener: (error: Error) => void) => void;
}

export interface AppUpdater {
  readonly state: () => UpdateState;
  readonly check: () => Promise<void>;
  readonly install: () => void;
}

const busy = new Set<UpdateState['kind']>(['off', 'checking', 'downloading', 'ready']);

/**
 * Reads the manifest at `feed` and compares its current release with `currentVersion`. A newer one
 * is downloaded by `squirrel`, when there is one; without it the state says the version is out.
 */
export function createAppUpdater(options: {
  readonly feed: string | null;
  readonly currentVersion: string;
  readonly squirrel: Squirrel | null;
  readonly publish: (state: UpdateState) => void;
}): AppUpdater {
  const { feed, squirrel } = options;
  let state: UpdateState = feed === null ? { kind: 'off' } : { kind: 'idle' };
  let feedSet = false;
  const set = (next: UpdateState): void => {
    state = next;
    options.publish(next);
  };

  squirrel?.onDownloaded(() => {
    if (state.kind === 'downloading') {
      set({ kind: 'ready', version: state.version });
    }
  });
  squirrel?.onNotAvailable(() => {
    if (state.kind === 'downloading') {
      set({ kind: 'current' });
    }
  });
  squirrel?.onError((error) => {
    if (state.kind === 'downloading') {
      set({ kind: 'failed', reason: error.message });
    }
  });

  const check = async (): Promise<void> => {
    if (feed === null || busy.has(state.kind)) {
      return;
    }
    set({ kind: 'checking' });
    let version: string | null;
    try {
      const reply = await fetch(feed, {
        cache: 'no-store',
        signal: AbortSignal.timeout(feedDeadlineMs),
      });
      if (!reply.ok) {
        set({ kind: 'failed', reason: t('Update.FeedStatus', { status: reply.status }) });
        return;
      }
      version = currentRelease(await reply.json());
    } catch (error) {
      set({ kind: 'failed', reason: error instanceof Error ? error.message : String(error) });
      return;
    }
    if (version === null) {
      set({ kind: 'failed', reason: t('Update.FeedEmpty') });
    } else if (version === options.currentVersion) {
      set({ kind: 'current' });
    } else if (squirrel === null) {
      set({ kind: 'available', version });
    } else {
      set({ kind: 'downloading', version });
      if (!feedSet) {
        squirrel.setFeedURL({ url: feed, serverType: 'json' });
        feedSet = true;
      }
      squirrel.checkForUpdates();
    }
  };

  return {
    state: () => state,
    check,
    install: () => {
      if (state.kind === 'ready') {
        squirrel?.quitAndInstall();
      }
    },
  };
}
