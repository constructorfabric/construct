import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { _electron as electron, expect, test } from '@playwright/test';
import type { ElectronApplication, Frame, Page } from '@playwright/test';
import { startRelyingParty } from './passkey-harness/relying-party';
import type { RelyingParty, Verdict } from './passkey-harness/relying-party';
import type {} from './passkey-harness/main';

/**
 * The page bridge to the system's passkeys, from a web page to the native module and back, in a real Electron
 * with a hidden window: the real passkey notice, bridge and service of the app, a software authenticator in the
 * place of the native module (tests/passkey-harness/software-authenticator.ts), and a stand-in site that checks
 * what comes back the way a relying party does (tests/passkey-harness/relying-party.ts).
 *
 * What this proves is the plumbing: that a page's `navigator.credentials` calls reach the module with the
 * origin the browser holds, that what the module answers reaches the page in the shape WebAuthn gives, and that
 * what the module does not serve stays with the page's own WebAuthn. It proves nothing about Apple's sheet or
 * the passkeys of a real device: docs/passkeys-on-macos.md says what needs a signed build and Apple's grant.
 */

let mainFile = '';
let buildDir = '';

test.beforeAll(async () => {
  buildDir = mkdtempSync(path.join(tmpdir(), 'passkey-harness-'));
  // The harness is built from the app's own files, as the app's main process is, so what runs is what ships.
  const { build } = await import('vite');
  await build({
    configFile: false,
    logLevel: 'silent',
    root: path.resolve(__dirname, '..'),
    ssr: { noExternal: true, external: ['electron'] },
    build: {
      ssr: path.join(__dirname, 'passkey-harness', 'main.ts'),
      outDir: buildDir,
      emptyOutDir: true,
      minify: false,
      rollupOptions: { output: { format: 'cjs', entryFileNames: 'main.cjs' } },
    },
  });
  mainFile = path.join(buildDir, 'main.cjs');
});

test.afterAll(() => {
  rmSync(buildDir, { recursive: true, force: true });
});

interface Attempt {
  readonly verdict?: Verdict;
  readonly error?: string;
  readonly message?: string;
}

interface Run {
  readonly app: ElectronApplication;
  readonly page: Page;
  readonly site: RelyingParty;
  /** The requests that the native module was given. */
  readonly requests: () => Promise<Record<string, unknown>[]>;
  readonly cancelled: () => Promise<string[]>;
  /** What the passkey notice was told. */
  readonly waiting: () => Promise<boolean[]>;
  /** Tells the software authenticator what to do with the next request. */
  readonly behave: (
    behaviour: { kind: 'answer' } | { kind: 'hold' } | { kind: 'refuse'; code: number },
  ) => Promise<void>;
  /** The person approves the request that waits. */
  readonly release: () => Promise<void>;
}

async function launch(site: RelyingParty, env: Record<string, string> = {}): Promise<Run> {
  const own: Record<string, string> = {};
  for (const [key, value] of Object.entries(process.env)) {
    if (value !== undefined) {
      own[key] = value;
    }
  }
  const app = await electron.launch({
    // Without the sandbox of Chromium, as the other specs run: it cannot start under a virtual display.
    args: ['--no-sandbox', mainFile],
    env: { ...own, ...env, HARNESS_URL: `${site.origin}/` },
  });
  const page = await app.firstWindow();
  await page.waitForFunction(() => 'rp' in window);
  return {
    app,
    page,
    site,
    requests: () => app.evaluate(() => globalThis.passkeyHarness.authenticator.requests),
    cancelled: () => app.evaluate(() => globalThis.passkeyHarness.authenticator.cancelled),
    waiting: () => app.evaluate(() => globalThis.passkeyHarness.waiting),
    behave: (behaviour) =>
      app.evaluate((_electron, wanted) => {
        globalThis.passkeyHarness.authenticator.behaviour = wanted;
      }, behaviour),
    release: () =>
      app.evaluate(() => {
        globalThis.passkeyHarness.authenticator.release();
      }),
  };
}

/** Calls `window.rp[kind]` of the page or the frame, and gives the verdict of the site or the error. */
function attempt(
  where: Page | Frame,
  kind: 'register' | 'signIn',
  extra: Record<string, unknown> = {},
): Promise<Attempt> {
  return where.evaluate(
    ([name, options]) =>
      (
        window as unknown as { rp: { attempt: (kind: string, extra: unknown) => Promise<Attempt> } }
      ).rp.attempt(name, options),
    [kind, extra] as const,
  );
}

let site: RelyingParty;
let run: Run | null = null;

test.beforeEach(async () => {
  site = await startRelyingParty();
});

test.afterEach(async () => {
  await run?.app.close();
  run = null;
  await site.close();
});

test.describe('signed with the browser entitlement', () => {
  test.beforeEach(async () => {
    run = await launch(site);
  });

  test('a passkey is made and used with the origin of the page, and the site verifies both', async () => {
    const { page, requests } = run!;
    const made = await attempt(page, 'register');
    expect(made).toEqual({ verdict: { ok: true, id: expect.any(String) } });
    const signedIn = await attempt(page, 'signIn');
    expect(signedIn).toEqual({ verdict: { ok: true, id: made.verdict?.id, counter: 1 } });
    // The counter of the credential grows, which only a signature of the same key can have the site accept.
    expect(await attempt(page, 'signIn')).toEqual({
      verdict: { ok: true, id: made.verdict?.id, counter: 2 },
    });

    const [create, get] = await requests();
    expect(create).toMatchObject({
      operation: 'create',
      origin: site.origin,
      rpId: 'localhost',
      algorithms: [-7],
      user: {
        id: Buffer.from([1, 2, 3, 4]).toString('base64url'),
        name: 'ada',
        displayName: 'Ada',
      },
      residentKey: 'required',
      userVerification: 'required',
      hybrid: true,
      crossOrigin: false,
    });
    expect(get).toMatchObject({
      operation: 'get',
      origin: site.origin,
      rpId: 'localhost',
      credentials: [],
    });
    // The sheet comes over a window: the module is given the handle of the app's own.
    expect(
      (await run!.app.evaluate(() => globalThis.passkeyHarness.authenticator.windows)).every(
        (size) => size > 0,
      ),
    ).toBe(true);
    // The notice has nothing to say about a request that the system's sheet takes.
    expect(await run!.waiting()).toEqual([]);
  });

  test('the origin and the relying party come from the browser, whatever the page says', async () => {
    const { page, requests } = run!;
    await attempt(page, 'register');
    // A field that the standard does not have is not read, and the origin of the request is the one of the document.
    const outcome = await attempt(page, 'signIn', {
      origin: 'https://evil.example',
      rpId: 'localhost',
    });
    expect(outcome.verdict?.ok).toBe(true);
    expect((await requests()).at(-1)).toMatchObject({ origin: site.origin });
  });

  test('the page cannot reach the module, the main process or the names the bridge uses', async () => {
    const found = await run!.page.evaluate(() => ({
      binding: typeof (window as unknown as Record<string, unknown>).constructPasskeyBridge,
      notice: typeof (window as unknown as Record<string, unknown>).constructPasskeyRequest,
      require: typeof (window as unknown as Record<string, unknown>).require,
      process: typeof (window as unknown as Record<string, unknown>).process,
      named: Object.getOwnPropertyNames(window).filter((name) => /passkey|bridge/i.test(name)),
    }));
    expect(found).toEqual({
      binding: 'undefined',
      notice: 'undefined',
      require: 'undefined',
      process: 'undefined',
      named: [],
    });
  });

  test('the platform authenticator is there for a site that asks', async () => {
    const asked = await run!.page.evaluate(async () => ({
      available: await PublicKeyCredential.isUserVerifyingPlatformAuthenticatorAvailable(),
    }));
    expect(asked).toEqual({ available: true });
  });

  test('the system refuses as Chromium does: "not allowed", or "already registered"', async () => {
    const { page, behave } = run!;
    await behave({ kind: 'refuse', code: 1001 });
    expect(await attempt(page, 'signIn')).toMatchObject({ error: 'NotAllowedError' });
    await behave({ kind: 'refuse', code: 1006 });
    expect(await attempt(page, 'register')).toMatchObject({ error: 'InvalidStateError' });
    // The same code for a sign-in is no such thing.
    expect(await attempt(page, 'signIn')).toMatchObject({ error: 'NotAllowedError' });
  });

  test("what the system cannot serve is left to the page's own WebAuthn, which says what it makes of it", async () => {
    const { page, requests } = run!;
    // A relying party that the origin may not claim: Chromium's own answer.
    expect(await attempt(page, 'signIn', { rpId: 'example.org' })).toMatchObject({
      error: 'SecurityError',
    });
    // A user id that is not a buffer: Chromium's own answer.
    expect(
      await attempt(page, 'register', { user: { id: 'text', name: 'a', displayName: 'A' } }),
    ).toMatchObject({
      error: 'TypeError',
    });
    expect(await requests()).toEqual([]);
  });

  test('a frame of another origin is not served', async () => {
    const { page, site: where, requests } = run!;
    await page.goto(`${where.origin}/framing`);
    const frame = await (await page.waitForSelector('#frame')).contentFrame();
    expect(frame).not.toBeNull();
    await frame!.waitForFunction(() => 'rp' in window);
    expect(await attempt(frame!, 'signIn')).toMatchObject({ error: 'NotAllowedError' });
    expect(await requests()).toEqual([]);
  });

  test('the abort signal of the page closes the sheet, and the page is told it was aborted', async () => {
    const { page, requests, cancelled, behave } = run!;
    await attempt(page, 'register');
    await behave({ kind: 'hold' });
    await page.evaluate(() => {
      const controller = new AbortController();
      const target = window as unknown as Record<string, unknown> & {
        rp: { attempt: (kind: string, extra: unknown, signal: AbortSignal) => Promise<unknown> };
      };
      target.controller = controller;
      target.pending = target.rp.attempt('signIn', {}, controller.signal);
    });
    await expect.poll(async () => (await requests()).length).toBe(2);
    const asked = (await requests())[1]?.id;
    await page.evaluate(() => {
      (window as unknown as { controller: AbortController }).controller.abort();
    });
    expect(
      await page.evaluate(() => (window as unknown as { pending: Promise<unknown> }).pending),
    ).toMatchObject({
      error: 'AbortError',
    });
    expect(await cancelled()).toEqual([asked]);
    // The sheet is free again.
    await behave({ kind: 'answer' });
    expect((await attempt(page, 'signIn')).verdict?.ok).toBe(true);
  });

  test('a page that goes away closes the sheet of what it asked for', async () => {
    const { page, requests, cancelled, behave, site: where } = run!;
    await attempt(page, 'register');
    await behave({ kind: 'hold' });
    await page.evaluate(() => {
      void (window as unknown as { rp: { signIn: () => Promise<unknown> } }).rp
        .signIn()
        .catch(() => undefined);
    });
    await expect.poll(async () => (await requests()).length).toBe(2);
    const asked = (await requests())[1]?.id;
    await page.goto(`${where.origin}/other`);
    await expect.poll(cancelled).toEqual([asked]);
  });

  test('a second request while one waits is refused, and the first goes on', async () => {
    const { page, requests, behave, release } = run!;
    await attempt(page, 'register');
    await behave({ kind: 'hold' });
    await page.evaluate(() => {
      const target = window as unknown as Record<string, unknown> & {
        rp: { attempt: (kind: string) => Promise<unknown> };
      };
      target.first = target.rp.attempt('signIn');
    });
    await expect.poll(async () => (await requests()).length).toBe(2);
    expect(await attempt(page, 'signIn')).toMatchObject({
      error: 'NotAllowedError',
      message: expect.stringContaining('already pending'),
    });
    await release();
    expect(
      await page.evaluate(() => (window as unknown as { first: Promise<unknown> }).first),
    ).toMatchObject({
      verdict: { ok: true },
    });
    expect(await requests()).toHaveLength(2);
  });
});

for (const [name, env] of [
  ['an unsigned build, or one without the entitlement', { HARNESS_ENTITLED: '0' }],
  ['a page that is not in front', { HARNESS_FRONT: '0' }],
] as const) {
  test(`${name}: the page's own WebAuthn answers, and the notice is told, as before`, async () => {
    run = await launch(site, env);
    const { page, requests, waiting } = run;
    await page.evaluate(() => {
      const controller = new AbortController();
      const target = window as unknown as Record<string, unknown> & {
        rp: { attempt: (kind: string, extra: unknown, signal: AbortSignal) => Promise<unknown> };
      };
      target.controller = controller;
      target.pending = target.rp.attempt('signIn', {}, controller.signal);
    });
    // Chromium has no authenticator here, so it waits, as the notice's sentence has always depended on.
    await expect.poll(waiting).toEqual([true]);
    expect(await requests()).toEqual([]);
    await page.evaluate(() => {
      (window as unknown as { controller: AbortController }).controller.abort();
    });
    await expect.poll(waiting).toEqual([true, false]);
    expect(await requests()).toEqual([]);
  });
}
