import { createServer } from 'node:http';
import type { Server } from 'node:http';
import type { AddressInfo } from 'node:net';
import { afterEach, describe, expect, it } from 'vitest';
import { createAppUpdater, currentRelease, feedAddress, updateAddress } from '../src/app-update';
import type { Squirrel } from '../src/app-update';
import type { UpdateState } from '../src/app-update-protocol';

const manifest = (version: string) => ({
  currentRelease: version,
  releases: [
    {
      version,
      updateTo: {
        version,
        name: `Construct v${version}`,
        pub_date: '2026-12-22T10:00:00.000Z',
        url: `https://updates.example/darwin/arm64/Construct-darwin-arm64-${version}.zip`,
        notes: '',
      },
    },
  ],
});

describe('updateAddress', () => {
  it('is null without the variable or an address from the build', () => {
    expect(updateAddress({}, undefined)).toBeNull();
    expect(updateAddress({ CONSTRUCT_UPDATE_URL: ' ' }, '')).toBeNull();
  });

  it('takes the variable over the build, without a trailing slash', () => {
    expect(updateAddress({}, 'https://built.example/updates/')).toBe(
      'https://built.example/updates',
    );
    expect(
      updateAddress({ CONSTRUCT_UPDATE_URL: 'https://env.example/' }, 'https://built.example'),
    ).toBe('https://env.example');
  });

  it('ignores a value that is no web address', () => {
    expect(updateAddress({ CONSTRUCT_UPDATE_URL: 'file:///tmp' }, 'not an address')).toBeNull();
  });
});

describe('feedAddress', () => {
  it('is where the ZIP maker puts RELEASES.json', () => {
    expect(feedAddress('https://u.example', 'darwin', 'arm64')).toBe(
      'https://u.example/darwin/arm64/RELEASES.json',
    );
  });
});

describe('currentRelease', () => {
  it('is the current version when the manifest lists it with a download', () => {
    expect(currentRelease(manifest('1.0.7'))).toBe('1.0.7');
  });

  it.each([
    ['no manifest', null],
    ['no current release', { releases: [] }],
    ['a current release it does not list', { ...manifest('1.0.7'), currentRelease: '1.0.8' }],
    [
      'a release without a download',
      { currentRelease: '1.0.7', releases: [{ version: '1.0.7', updateTo: {} }] },
    ],
  ])('is null for %s', (_name, value) => {
    expect(currentRelease(value)).toBeNull();
  });
});

describe('createAppUpdater', () => {
  let server: Server | undefined;
  afterEach(async () => {
    await new Promise<void>((resolve) => (server ? server.close(() => resolve()) : resolve()));
    server = undefined;
  });

  const serve = async (status: number, body: unknown): Promise<string> => {
    server = createServer((_request, response) => {
      response.writeHead(status, { 'content-type': 'application/json' });
      response.end(JSON.stringify(body));
    });
    await new Promise<void>((resolve) => server?.listen(0, '127.0.0.1', resolve));
    const { port } = server.address() as AddressInfo;
    return `http://127.0.0.1:${port}/darwin/arm64/RELEASES.json`;
  };

  /** A Squirrel.Mac that records what it is asked, and lets the test fire its events. */
  const standInSquirrel = () => {
    const calls: string[] = [];
    const listeners: Record<string, (error?: Error) => void> = {};
    const squirrel: Squirrel = {
      setFeedURL: ({ url, serverType }) => calls.push(`feed ${url} ${serverType}`),
      checkForUpdates: () => calls.push('check'),
      quitAndInstall: () => calls.push('install'),
      onDownloaded: (listener) => {
        listeners.downloaded = listener;
      },
      onNotAvailable: (listener) => {
        listeners.notAvailable = listener;
      },
      onError: (listener) => {
        listeners.error = listener as (error?: Error) => void;
      },
    };
    return { squirrel, calls, listeners };
  };

  it('is off without a feed, and a check does nothing', async () => {
    const published: UpdateState[] = [];
    const updater = createAppUpdater({
      feed: null,
      currentVersion: '1.0.0',
      squirrel: null,
      publish: (state) => published.push(state),
    });
    await updater.check();
    expect(updater.state()).toEqual({ kind: 'off' });
    expect(published).toEqual([]);
  });

  it('is current when the manifest names the running version', async () => {
    const published: UpdateState[] = [];
    const updater = createAppUpdater({
      feed: await serve(200, manifest('1.0.0')),
      currentVersion: '1.0.0',
      squirrel: null,
      publish: (state) => published.push(state),
    });
    await updater.check();
    expect(published).toEqual([{ kind: 'checking' }, { kind: 'current' }]);
  });

  it('says a version is out when it cannot install it', async () => {
    const updater = createAppUpdater({
      feed: await serve(200, manifest('1.0.7')),
      currentVersion: '1.0.0',
      squirrel: null,
      publish: () => undefined,
    });
    await updater.check();
    expect(updater.state()).toEqual({ kind: 'available', version: '1.0.7' });
  });

  it('downloads a newer version with Squirrel.Mac, and installs it once downloaded', async () => {
    const feed = await serve(200, manifest('1.0.7'));
    const { squirrel, calls, listeners } = standInSquirrel();
    const updater = createAppUpdater({
      feed,
      currentVersion: '1.0.0',
      squirrel,
      publish: () => undefined,
    });
    await updater.check();
    expect(updater.state()).toEqual({ kind: 'downloading', version: '1.0.7' });
    expect(calls).toEqual([`feed ${feed} json`, 'check']);
    updater.install();
    expect(calls).not.toContain('install');

    listeners.downloaded?.();
    expect(updater.state()).toEqual({ kind: 'ready', version: '1.0.7' });
    await updater.check();
    updater.install();
    expect(calls).toEqual([`feed ${feed} json`, 'check', 'install']);
  });

  it('says why when Squirrel.Mac fails, and checks again after', async () => {
    const { squirrel, calls, listeners } = standInSquirrel();
    const updater = createAppUpdater({
      feed: await serve(200, manifest('1.0.7')),
      currentVersion: '1.0.0',
      squirrel,
      publish: () => undefined,
    });
    await updater.check();
    listeners.error?.(new Error('Could not get code signature for running application'));
    expect(updater.state()).toEqual({
      kind: 'failed',
      reason: 'Could not get code signature for running application',
    });
    await updater.check();
    expect(calls.filter((call) => call === 'check')).toHaveLength(2);
    expect(calls.filter((call) => call.startsWith('feed'))).toHaveLength(1);
  });

  it.each([
    [404, manifest('1.0.7'), 'The update server answered 404.'],
    [200, { releases: [] }, 'The update server lists no current version.'],
  ])('fails on an answer %i with %j', async (status, body, reason) => {
    const updater = createAppUpdater({
      feed: await serve(status, body),
      currentVersion: '1.0.0',
      squirrel: null,
      publish: () => undefined,
    });
    await updater.check();
    expect(updater.state()).toEqual({ kind: 'failed', reason });
  });
});
