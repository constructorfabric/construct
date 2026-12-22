import { createServer } from 'node:http';
import type { Server } from 'node:http';
import type { AddressInfo } from 'node:net';
import { afterEach, describe, expect, it } from 'vitest';
import { appMenuTemplate } from '../src/app-menu';
import { createFeedbackHandler, feedbackAddress } from '../src/feedback-calls';

describe('feedbackAddress', () => {
  it('is http://localhost:8080 without the variable or an address from the build', () => {
    expect(feedbackAddress({}, undefined)).toBe('http://localhost:8080');
    expect(feedbackAddress({}, '')).toBe('http://localhost:8080');
  });

  it('takes the address of the build, then the variable over it, without a trailing slash', () => {
    expect(feedbackAddress({}, 'https://built.example/')).toBe('https://built.example');
    expect(
      feedbackAddress(
        { CONSTRUCT_FEEDBACK_URL: ' https://feedback.example/ ' },
        'https://b.example',
      ),
    ).toBe('https://feedback.example');
  });

  it.each(['not an address', 'localhost:9000', 'file:///etc/passwd', 'ftp://host'])(
    'ignores %j, which is no web address',
    (value) => {
      expect(feedbackAddress({ CONSTRUCT_FEEDBACK_URL: value }, 'https://b.example')).toBe(
        'https://b.example',
      );
    },
  );
});

describe('createFeedbackHandler', () => {
  let server: Server | undefined;
  afterEach(async () => {
    await new Promise<void>((resolve) => (server ? server.close(() => resolve()) : resolve()));
    server = undefined;
  });

  /** A service that keeps the bodies it is sent and answers `status`. */
  async function serve(status: number): Promise<{ address: string; bodies: unknown[] }> {
    const bodies: unknown[] = [];
    server = createServer((request, response) => {
      let raw = '';
      request.on('data', (chunk: Buffer) => {
        raw += chunk.toString();
      });
      request.on('end', () => {
        bodies.push({ url: request.url, body: JSON.parse(raw) as unknown });
        response.writeHead(status).end('{}');
      });
    });
    await new Promise<void>((resolve) => server?.listen(0, '127.0.0.1', resolve));
    return { address: `http://127.0.0.1:${(server.address() as AddressInfo).port}`, bodies };
  }

  it('posts the text, the like, the full name and the source', async () => {
    const { address, bodies } = await serve(201);
    const send = createFeedbackHandler({
      address,
      readName: () => 'Ada Lovelace',
      context: () => null,
    });
    expect(await send({ text: 'Nice', liked: true, screenshot: null, email: null })).toEqual({
      ok: true,
    });
    expect(bodies).toEqual([
      {
        url: '/feedback/v1/feedback',
        body: { text: 'Nice', liked: true, name: 'Ada Lovelace', source: 'computer' },
      },
    ]);
  });

  it('posts the screenshot when there is one', async () => {
    const { address, bodies } = await serve(201);
    await createFeedbackHandler({ address, readName: () => '', context: () => null })({
      text: 'Look',
      liked: null,
      screenshot: 'iVBORw0KGgo=',
      email: null,
    });
    expect(bodies).toEqual([
      {
        url: '/feedback/v1/feedback',
        body: { text: 'Look', screenshot: 'iVBORw0KGgo=', source: 'computer' },
      },
    ]);
  });

  it('leaves out the like and the name when there are none', async () => {
    const { address, bodies } = await serve(201);
    await createFeedbackHandler({ address, readName: () => '', context: () => null })({
      text: 'Hm',
      liked: null,
      screenshot: null,
      email: null,
    });
    expect(bodies).toEqual([
      { url: '/feedback/v1/feedback', body: { text: 'Hm', source: 'computer' } },
    ]);
  });

  it('posts a like or a dislike without a text, as an empty text', async () => {
    const { address, bodies } = await serve(201);
    const send = createFeedbackHandler({ address, readName: () => '', context: () => null });
    expect(await send({ text: '  ', liked: false, screenshot: null, email: null })).toEqual({
      ok: true,
    });
    expect(bodies).toEqual([
      { url: '/feedback/v1/feedback', body: { text: '', liked: false, source: 'computer' } },
    ]);
  });

  it('posts the email when the person may be contacted, and the app, the system and the page', async () => {
    const { address, bodies } = await serve(201);
    await createFeedbackHandler({
      address,
      readName: () => '',
      context: () => ({ appVersion: '0.1.1', system: 'macOS 15.2', page: 'Settings' }),
    })({ text: 'Hi', liked: null, screenshot: null, email: ' ada@example.com ' });
    expect(bodies).toEqual([
      {
        url: '/feedback/v1/feedback',
        body: {
          text: 'Hi',
          email: 'ada@example.com',
          app_version: '0.1.1',
          system: 'macOS 15.2',
          page: 'Settings',
          source: 'computer',
        },
      },
    ]);
  });

  it.each([
    ['an empty text', { text: '  ', liked: null, screenshot: null, email: null }],
    ['a text that is no string', { text: 1, liked: null, screenshot: null, email: null }],
    ['a screenshot that is no string', { text: 'a', liked: null, screenshot: 1, email: null }],
    ['an email that is no address', { text: 'a', liked: null, screenshot: null, email: 'ada' }],
    ['null', null],
    ['a string', 'x'],
  ])('refuses %s without posting', async (_name, input) => {
    const { address, bodies } = await serve(201);
    const send = createFeedbackHandler({ address, readName: () => '', context: () => null });
    expect(await send(input)).toEqual({
      ok: false,
      error: 'Write a few words, or pick Like or Dislike, first.',
    });
    expect(bodies).toEqual([]);
  });

  it('says the status when the service refuses', async () => {
    const { address } = await serve(400);
    expect(
      await createFeedbackHandler({ address, readName: () => '', context: () => null })({
        text: 'a',
        liked: null,
        screenshot: null,
        email: null,
      }),
    ).toEqual({
      ok: false,
      error: 'The feedback service refused it (status 400).',
    });
  });

  it('says the service did not answer when nothing listens', async () => {
    const { address } = await serve(201);
    await new Promise<void>((resolve) => server?.close(() => resolve()));
    expect(
      await createFeedbackHandler({ address, readName: () => '', context: () => null })({
        text: 'a',
        liked: null,
        screenshot: null,
        email: null,
      }),
    ).toEqual({
      ok: false,
      error: 'The feedback service did not answer.',
    });
  });
});

describe('appMenuTemplate', () => {
  const find = (platform: string, feedbackEnabled: boolean) =>
    appMenuTemplate({
      platform,
      appName: 'App',
      feedbackEnabled,
      sendFeedback: () => undefined,
      checkForUpdates: null,
    })
      .flatMap((menu) => (Array.isArray(menu.submenu) ? menu.submenu : []))
      .find((item) => item.id === 'send-feedback');

  it.each(['darwin', 'linux'])('has the item, on, on %s', (platform) => {
    expect(find(platform, true)?.enabled).toBe(true);
  });

  it('turns the item off when asked', () => {
    expect(find('darwin', false)?.enabled).toBe(false);
  });

  it('names About, Hide and Quit after the app on macOS', () => {
    const [own] = appMenuTemplate({
      platform: 'darwin',
      appName: 'Construct',
      feedbackEnabled: true,
      sendFeedback: () => undefined,
      checkForUpdates: null,
    });
    const items = Array.isArray(own?.submenu) ? own.submenu : [];
    expect(own?.label).toBe('Construct');
    expect(
      Object.fromEntries(items.filter((item) => item.role).map((item) => [item.role, item.label])),
    ).toMatchObject({
      about: 'About Construct',
      hide: 'Hide Construct',
      quit: 'Quit Construct',
    });
  });
});
