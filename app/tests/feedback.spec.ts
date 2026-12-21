import { mkdtempSync, rmSync } from 'node:fs';
import http from 'node:http';
import type { AddressInfo } from 'node:net';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { _electron as electron, expect, test } from '@playwright/test';
import type { ElectronApplication, Page } from '@playwright/test';
import { recordPolicyViolations, stringEnv, writeStandInTool } from './fixtures';
import { readBody } from './provider';
import { screenshotBothThemes } from './screenshots';

const appDir = path.resolve(__dirname, '..');

interface Posted {
  readonly method: string | undefined;
  readonly url: string | undefined;
  readonly body: unknown;
}

/** A stand-in for the feedback service: it keeps what it is sent and answers with `status`. */
async function fakeService(): Promise<{
  readonly address: string;
  readonly posted: Posted[];
  readonly answer: (status: number) => void;
  readonly close: () => Promise<void>;
}> {
  const posted: Posted[] = [];
  let status = 201;
  const server = http.createServer((request, response) => {
    void readBody(request).then((raw) => {
      posted.push({ method: request.method, url: request.url, body: JSON.parse(raw) as unknown });
      response.writeHead(status, { 'content-type': 'application/json' });
      response.end(JSON.stringify({ id: '00000000-0000-0000-0000-000000000000' }));
    });
  });
  await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
  const { port } = server.address() as AddressInfo;
  return {
    address: `http://127.0.0.1:${port}`,
    posted,
    answer: (next) => {
      status = next;
    },
    close: () => new Promise((resolve) => server.close(() => resolve())),
  };
}

interface Launched {
  readonly app: ElectronApplication;
  readonly page: Page;
  /** The content security policy violations of every window of the app so far. */
  readonly violations: () => readonly string[];
}

/**
 * The app, with a private home, the feedback service at `address` and an `id` that says the person
 * is Ada Lovelace. No agent runs: the window and its menu do not need one.
 */
async function launch(
  address: string,
  cleanup: string[],
  extraArgs: readonly string[] = [],
): Promise<Launched> {
  const dir = mkdtempSync(path.join(tmpdir(), 'cb-feedback-'));
  cleanup.push(dir);
  const bin = writeStandInTool('id', 'echo "Ada Lovelace"');
  cleanup.push(bin);
  const app = await electron.launch({
    args: [appDir, '--no-sandbox', `--user-data-dir=${path.join(dir, 'data')}`, ...extraArgs],
    env: stringEnv({
      HOME: path.join(dir, 'home'),
      PATH: `${bin}${path.delimiter}${process.env.PATH ?? ''}`,
      CONSTRUCT_FEEDBACK_URL: address,
      CONSTRUCT_BROWSER_URL: '',
      CONSTRUCT_GLASSHOUSE_URL: '',
    }),
  });
  const violations = await recordPolicyViolations(app);
  const page = await app.firstWindow();
  await page.getByRole('button', { name: 'Settings', exact: true }).waitFor();
  return { app, page, violations };
}

const shotLabel = 'A screenshot of the app, sent with the feedback';

/** True when the picture's canvas holds more than one colour: it was drawn, not left blank. */
const canvasIsDrawn = (window: Page): Promise<boolean> =>
  window.evaluate(() => {
    const canvas = document.querySelector('canvas');
    const context = canvas?.getContext('2d');
    if (!canvas || !context || canvas.width < 2) {
      return false;
    }
    const { data } = context.getImageData(0, 0, canvas.width, canvas.height);
    for (let i = 4; i < data.length; i += 4) {
      if (data[i] !== data[0] || data[i + 1] !== data[1] || data[i + 2] !== data[2]) {
        return true;
      }
    }
    return false;
  });

/**
 * What main sends the feedback window when the person saves the picture in Preview: a PNG of
 * `width` by `height`, or `raw` bytes that are no picture. True when the feedback window was
 * there to be sent it.
 */
const sendMarkedUp = (
  app: ElectronApplication,
  ...pictures: readonly (
    | { readonly width: number; readonly height: number }
    | { readonly raw: string }
  )[]
): Promise<boolean> =>
  app.evaluate(({ BrowserWindow, nativeImage }, given) => {
    const window = BrowserWindow.getAllWindows().find((w) => w.isModal());
    // All in one turn of main: the page gets the next while it is still drawing the one before.
    for (const picture of given) {
      const png =
        'raw' in picture
          ? Buffer.from(picture.raw).toString('base64')
          : nativeImage
              .createFromBitmap(Buffer.alloc(picture.width * picture.height * 4, 0xff), picture)
              .toPNG()
              .toString('base64');
      window?.webContents.send('feedback:marked-up', png);
    }
    return window !== undefined;
  }, pictures);

/** Counts the asks to end the markup, in place of main's handler; reads the count so far. */
async function countMarkUpEnds(app: ElectronApplication): Promise<() => Promise<number>> {
  await app.evaluate(({ ipcMain }) => {
    let ended = 0;
    (globalThis as Record<string, unknown>).markUpEnds = () => ended;
    ipcMain.removeHandler('feedback:markup-end');
    ipcMain.handle('feedback:markup-end', () => {
      ended += 1;
    });
  });
  return () =>
    app.evaluate(() => ((globalThis as Record<string, unknown>).markUpEnds as () => number)());
}

const canvasSize = (window: Page): Promise<(number | undefined)[]> =>
  window.evaluate(() => {
    const canvas = document.querySelector('canvas');
    return [canvas?.width, canvas?.height];
  });

const itemEnabled = (app: ElectronApplication): Promise<boolean | undefined> =>
  app.evaluate(({ Menu }) => Menu.getApplicationMenu()?.getMenuItemById('send-feedback')?.enabled);

/**
 * Opens the feedback window, from the menu unless `ask` opens it another way. A web view is a page
 * to Playwright too, so the window is the page with the form.
 */
async function openFeedback(
  app: ElectronApplication,
  ask: () => Promise<void> = () =>
    app.evaluate(({ Menu }) => {
      Menu.getApplicationMenu()?.getMenuItemById('send-feedback')?.click();
    }),
): Promise<Page> {
  const heading = (page: Page) => page.getByRole('heading', { name: 'Send Feedback' });
  const opened = new Promise<Page>((resolve) => {
    app.on('window', (page) => {
      void heading(page)
        .waitFor()
        .then(() => {
          resolve(page);
        })
        .catch(() => undefined);
    });
  });
  await ask();
  return opened;
}

const box = { x: 120, y: 160, width: 200, height: 140 };

/** Draws a red web view over the app's window at `box`. */
const addRedView = (app: ElectronApplication): Promise<void> =>
  app.evaluate(async ({ BrowserWindow, WebContentsView }, bounds) => {
    const main = BrowserWindow.getAllWindows()[0];
    const view = new WebContentsView();
    await view.webContents.loadURL(
      `data:text/html,<body style="margin:0;background:rgb(255,0,0)">`,
    );
    view.setBounds(bounds);
    main?.contentView.addChildView(view);
  }, box);

/** The colour of the picture's canvas at the pixel (`x`, `y`) of the canvas, as [r, g, b, a]. */
const pixelAt = (window: Page, x: number, y: number): Promise<number[]> =>
  window.evaluate(
    ({ x, y }) =>
      Array.from(
        document.querySelector('canvas')?.getContext('2d')?.getImageData(x, y, 1, 1).data ?? [],
      ),
    { x, y },
  );

test.describe('send feedback from the menu bar', () => {
  const cleanup: string[] = [];
  test.afterAll(() => {
    for (const dir of cleanup) {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  test('the item opens a modal window; Send posts the text, the like, the full name and the source', async () => {
    const service = await fakeService();
    const { app, violations } = await launch(service.address, cleanup);
    try {
      expect(await itemEnabled(app)).toBe(true);
      const window = await openFeedback(app);
      // A window of its own, modal to the app's window: the web pages drawn above it cannot cover it.
      expect(
        await app.evaluate(({ BrowserWindow }) =>
          BrowserWindow.getAllWindows().some((w) => w.isModal() && w.getParentWindow() !== null),
        ),
      ).toBe(true);

      const send = window.getByRole('button', { name: 'Send', exact: true });
      await expect(send).toBeDisabled();
      await screenshotBothThemes(window, 'feedback-empty');

      await window.getByLabel('Your feedback').fill('The menu is easy to find.');
      await window.getByRole('button', { name: 'Like', exact: true }).click();
      await expect(window.getByRole('button', { name: 'Like', exact: true })).toHaveAttribute(
        'aria-pressed',
        'true',
      );
      await expect(window.getByRole('img', { name: shotLabel })).toBeVisible();
      await expect.poll(() => canvasIsDrawn(window)).toBe(true);
      const shown = await window.evaluate(() => {
        const canvas = document.querySelector('canvas');
        return [canvas?.width ?? 0, canvas?.height ?? 0];
      });
      expect(shown[0]).toBeGreaterThan(300);
      // Preview marks the picture up on macOS; no other system has the button.
      await expect(window.getByRole('button', { name: 'Mark Up' })).toHaveCount(
        process.platform === 'darwin' ? 1 : 0,
      );
      await screenshotBothThemes(window, 'feedback-with-screenshot');
      await send.click();
      await expect(window.getByRole('status')).toHaveText('Thank you, your feedback was sent.');
      expect(service.posted).toHaveLength(1);
      const { screenshot, ...rest } = service.posted[0]?.body as Record<string, unknown>;
      expect(service.posted[0]).toMatchObject({ method: 'POST', url: '/feedback/v1/feedback' });
      expect(rest).toEqual({
        text: 'The menu is easy to find.',
        liked: true,
        name: 'Ada Lovelace',
        source: 'computer',
      });
      const png = Buffer.from(screenshot as string, 'base64');
      expect(png.subarray(0, 8)).toEqual(
        Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
      );
      expect([png.readUInt32BE(16), png.readUInt32BE(20)]).toEqual(shown);
      await screenshotBothThemes(window, 'feedback-sent');
      expect(violations(), 'Content security policy violations').toEqual([]);

      await window.getByRole('button', { name: 'Close', exact: true }).click();
      await expect.poll(() => app.windows().length).toBe(1);
    } finally {
      await app.close();
      await service.close();
    }
  });

  test('the person can remove the screenshot, and then it is not posted', async () => {
    const service = await fakeService();
    const { app } = await launch(service.address, cleanup);
    try {
      const window = await openFeedback(app);
      await expect(window.getByRole('img', { name: shotLabel })).toBeVisible();
      await window.getByRole('button', { name: 'Remove the screenshot' }).click();
      await expect(window.getByRole('img', { name: shotLabel })).toHaveCount(0);
      await window.getByLabel('Your feedback').fill('No picture, please.');
      await screenshotBothThemes(window, 'feedback-without-screenshot');
      await window.getByRole('button', { name: 'Send', exact: true }).click();
      await expect(window.getByRole('status')).toBeVisible();
      expect(service.posted.map((p) => p.body)).toEqual([
        { text: 'No picture, please.', name: 'Ada Lovelace', source: 'computer' },
      ]);
    } finally {
      await app.close();
      await service.close();
    }
  });

  test('a tall window gives a screenshot that leaves Send and Close in view, before and after the send', async () => {
    const service = await fakeService();
    const { app } = await launch(service.address, cleanup);
    try {
      await app.evaluate(({ BrowserWindow }) => {
        BrowserWindow.getAllWindows()[0]?.setContentSize(500, 860);
      });
      await expect
        .poll(() =>
          app.evaluate(
            ({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]?.getContentBounds().height,
          ),
        )
        .toBe(860);
      const window = await openFeedback(app);
      await window.getByLabel('Your feedback').fill('Tall.');
      const send = window.getByRole('button', { name: 'Send', exact: true });
      await expect(send).toBeEnabled();
      const inView = async (name: string): Promise<boolean> => {
        const box = await window.getByRole('button', { name, exact: true }).boundingBox();
        const height = await window.evaluate(() => globalThis.innerHeight);
        const scrolled = await window.evaluate(() => document.querySelector('main')?.scrollTop);
        return box !== null && box.y + box.height <= height && scrolled === 0;
      };
      expect(await inView('Send')).toBe(true);
      expect(await inView('Close')).toBe(true);
      await screenshotBothThemes(window, 'feedback-tall-screenshot');
      await send.click();
      await expect(window.getByRole('status')).toHaveText('Thank you, your feedback was sent.');
      expect(await inView('Close')).toBe(true);
      await screenshotBothThemes(window, 'feedback-tall-screenshot-sent');
    } finally {
      await app.close();
      await service.close();
    }
  });

  test('a wide window gives a picture 1600 pixels wide, with a web view in its box and nowhere else', async () => {
    const service = await fakeService();
    const { app } = await launch(service.address, cleanup, ['--force-device-scale-factor=2']);
    try {
      await app.evaluate(({ BrowserWindow }) => {
        BrowserWindow.getAllWindows()[0]?.setContentSize(1800, 600);
      });
      await expect
        .poll(() =>
          app.evaluate(
            ({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]?.getContentBounds().width,
          ),
        )
        .toBe(1800);
      await addRedView(app);
      const window = await openFeedback(app);
      // Send is enabled once the picture is drawn, the view's part of it included.
      await window.getByLabel('Your feedback').fill('Wide.');
      await expect(window.getByRole('button', { name: 'Send', exact: true })).toBeEnabled();
      expect(await window.evaluate(() => document.querySelector('canvas')?.width)).toBe(1600);
      // The window's 1800 points come out as 1600 canvas pixels; the app runs at twice the density.
      const at = (n: number) => Math.round((n * 1600) / 1800);
      const red = [255, 0, 0, 255];
      const right = box.x + box.width;
      const bottom = box.y + box.height;
      for (const [x, y] of [
        [box.x + 3, box.y + 3],
        [right - 4, bottom - 4],
        [box.x + 3, bottom - 4],
        [right - 4, box.y + 3],
      ] as const) {
        expect(await pixelAt(window, at(x), at(y))).toEqual(red);
      }
      for (const [x, y] of [
        [box.x - 4, box.y - 4],
        [right + 4, bottom + 4],
        [box.x - 4, bottom + 4],
        [right + 4, box.y - 4],
      ] as const) {
        const outside = await pixelAt(window, at(x), at(y));
        expect(outside).not.toEqual(red);
        expect(outside[3]).toBe(255);
      }
    } finally {
      await app.close();
      await service.close();
    }
  });

  test('a picture saved in Preview replaces the screenshot, and that one is posted', async () => {
    const service = await fakeService();
    const { app } = await launch(service.address, cleanup);
    try {
      const window = await openFeedback(app);
      await expect.poll(() => canvasIsDrawn(window)).toBe(true);
      expect(await sendMarkedUp(app, { width: 3, height: 2 })).toBe(true);
      await expect
        .poll(() =>
          window.evaluate(() => {
            const canvas = document.querySelector('canvas');
            return [canvas?.width, canvas?.height];
          }),
        )
        .toEqual([3, 2]);
      await window.getByLabel('Your feedback').fill('Marked up.');
      await window.getByRole('button', { name: 'Send', exact: true }).click();
      await expect(window.getByRole('status')).toBeVisible();
      const { screenshot } = service.posted[0]?.body as { screenshot: string };
      const png = Buffer.from(screenshot, 'base64');
      expect([png.readUInt32BE(16), png.readUInt32BE(20)]).toEqual([3, 2]);
    } finally {
      await app.close();
      await service.close();
    }
  });

  test('a save in Preview after the screenshot was removed brings nothing back', async () => {
    const service = await fakeService();
    const { app } = await launch(service.address, cleanup);
    try {
      const window = await openFeedback(app);
      await expect.poll(() => canvasIsDrawn(window)).toBe(true);
      await window.getByRole('button', { name: 'Remove the screenshot' }).click();
      // The window was there to be sent it, so it was the page that left it alone.
      expect(await sendMarkedUp(app, { width: 3, height: 2 })).toBe(true);
      await window.getByLabel('Your feedback').fill('Removed for good.');
      await window.getByRole('button', { name: 'Send', exact: true }).click();
      await expect(window.getByRole('status')).toBeVisible();
      await expect(window.getByRole('img', { name: shotLabel })).toHaveCount(0);
      expect(service.posted.map((p) => p.body)).toEqual([
        { text: 'Removed for good.', name: 'Ada Lovelace', source: 'computer' },
      ]);
    } finally {
      await app.close();
      await service.close();
    }
  });

  test('Mark Up gives main the screenshot, and says so when Preview cannot be opened', async () => {
    test.skip(process.platform !== 'darwin', 'Mark Up is shown on macOS only');
    const service = await fakeService();
    const { app } = await launch(service.address, cleanup);
    try {
      const window = await openFeedback(app);
      await expect.poll(() => canvasIsDrawn(window)).toBe(true);
      // Main's own handler would open Preview; this one keeps what it was given and refuses.
      await app.evaluate(({ ipcMain }) => {
        const given: string[] = [];
        (globalThis as Record<string, unknown>).markUpGiven = given;
        ipcMain.removeHandler('feedback:markup');
        ipcMain.handle('feedback:markup', (_event, png: string) => {
          given.push(png);
          throw new Error('no Preview');
        });
      });
      await window.getByRole('button', { name: 'Mark Up' }).click();
      await expect(window.getByRole('alert')).toHaveText('Preview could not be opened.');
      const given = await app.evaluate(
        () => (globalThis as Record<string, unknown>).markUpGiven as string[],
      );
      expect(given).toHaveLength(1);
      expect(
        Buffer.from(given[0] ?? '', 'base64')
          .subarray(1, 4)
          .toString(),
      ).toBe('PNG');
      // The screenshot is still there, and Mark Up can be tried again.
      await expect(window.getByRole('button', { name: 'Mark Up' })).toBeEnabled();
    } finally {
      await app.close();
      await service.close();
    }
  });

  test('a saved picture that cannot be read keeps the screenshot as it was and says so', async () => {
    const service = await fakeService();
    const { app } = await launch(service.address, cleanup);
    try {
      const window = await openFeedback(app);
      await expect.poll(() => canvasIsDrawn(window)).toBe(true);
      const before = await window.evaluate(() => {
        const canvas = document.querySelector('canvas');
        return [canvas?.width, canvas?.height];
      });
      expect(await sendMarkedUp(app, { raw: 'not a picture' })).toBe(true);
      await expect(window.getByRole('alert')).toHaveText(
        'The saved picture could not be read. The screenshot as it was is kept.',
      );
      await window.getByLabel('Your feedback').fill('Kept.');
      await window.getByRole('button', { name: 'Send', exact: true }).click();
      await expect(window.getByRole('status')).toBeVisible();
      const { screenshot } = service.posted[0]?.body as { screenshot: string };
      const png = Buffer.from(screenshot, 'base64');
      expect([png.readUInt32BE(16), png.readUInt32BE(20)]).toEqual(before);
    } finally {
      await app.close();
      await service.close();
    }
  });

  test('the later of two saves in a row is the picture shown and posted', async () => {
    const service = await fakeService();
    const { app } = await launch(service.address, cleanup);
    try {
      const window = await openFeedback(app);
      await expect.poll(() => canvasIsDrawn(window)).toBe(true);
      expect(await sendMarkedUp(app, { width: 3, height: 2 }, { width: 5, height: 4 })).toBe(true);
      await expect.poll(() => canvasSize(window)).toEqual([5, 4]);
      await window.getByLabel('Your feedback').fill('Twice.');
      await window.getByRole('button', { name: 'Send', exact: true }).click();
      await expect(window.getByRole('status')).toBeVisible();
      const { screenshot } = service.posted[0]?.body as { screenshot: string };
      const png = Buffer.from(screenshot, 'base64');
      expect([png.readUInt32BE(16), png.readUInt32BE(20)]).toEqual([5, 4]);
    } finally {
      await app.close();
      await service.close();
    }
  });

  test('saves in flight when the screenshot is removed, and one after, leave it removed', async () => {
    const service = await fakeService();
    const { app } = await launch(service.address, cleanup);
    try {
      const window = await openFeedback(app);
      await expect.poll(() => canvasIsDrawn(window)).toBe(true);
      // Decoding is held, so the first save is surely still being drawn, and the second queued,
      // when Remove is clicked.
      await window.evaluate(() => {
        const decode = globalThis.createImageBitmap.bind(globalThis);
        const held: (() => void)[] = [];
        let holding = true;
        (globalThis as unknown as Record<string, unknown>).releaseDecoding = () => {
          holding = false;
          for (const release of held.splice(0)) {
            release();
          }
        };
        globalThis.createImageBitmap = ((...args: Parameters<typeof decode>) =>
          holding
            ? new Promise((resolve) => {
                held.push(() => {
                  resolve(decode(...args));
                });
              })
            : decode(...args)) as typeof globalThis.createImageBitmap;
      });
      expect(await sendMarkedUp(app, { width: 3, height: 2 }, { width: 5, height: 4 })).toBe(true);
      await window.getByRole('button', { name: 'Remove the screenshot' }).click();
      await window.evaluate(() => {
        (globalThis as unknown as Record<string, () => void>).releaseDecoding?.();
      });
      // The saves in flight are drawn (on the hidden canvas) and a later one comes.
      await expect.poll(() => canvasSize(window)).toEqual([5, 4]);
      expect(await sendMarkedUp(app, { width: 7, height: 6 })).toBe(true);
      await window.waitForTimeout(500);
      await expect(window.getByRole('img', { name: shotLabel })).toHaveCount(0);
      await window.getByLabel('Your feedback').fill('Still removed.');
      await window.getByRole('button', { name: 'Send', exact: true }).click();
      await expect(window.getByRole('status')).toBeVisible();
      expect(service.posted.map((p) => p.body)).toEqual([
        { text: 'Still removed.', name: 'Ada Lovelace', source: 'computer' },
      ]);
    } finally {
      await app.close();
      await service.close();
    }
  });

  test('a good save takes the alert about an unreadable one away', async () => {
    const service = await fakeService();
    const { app } = await launch(service.address, cleanup);
    try {
      const window = await openFeedback(app);
      await expect.poll(() => canvasIsDrawn(window)).toBe(true);
      expect(await sendMarkedUp(app, { raw: 'not a picture' })).toBe(true);
      await expect(window.getByRole('alert')).toBeVisible();
      expect(await sendMarkedUp(app, { width: 3, height: 2 })).toBe(true);
      await expect.poll(() => canvasSize(window)).toEqual([3, 2]);
      await expect(window.getByRole('alert')).toHaveCount(0);
    } finally {
      await app.close();
      await service.close();
    }
  });

  test('a save in Preview once the feedback was sent changes nothing on screen', async () => {
    const service = await fakeService();
    const { app } = await launch(service.address, cleanup);
    try {
      const window = await openFeedback(app);
      await expect.poll(() => canvasIsDrawn(window)).toBe(true);
      const before = await canvasSize(window);
      await window.getByLabel('Your feedback').fill('Sent as it was.');
      await window.getByRole('button', { name: 'Send', exact: true }).click();
      await expect(window.getByRole('status')).toBeVisible();
      expect(await sendMarkedUp(app, { width: 3, height: 2 })).toBe(true);
      await window.waitForTimeout(500);
      expect(await canvasSize(window)).toEqual(before);
    } finally {
      await app.close();
      await service.close();
    }
  });

  test('the markup ends when the screenshot is removed and when the feedback is sent, not when a send fails', async () => {
    const service = await fakeService();
    const { app } = await launch(service.address, cleanup);
    try {
      const ends = await countMarkUpEnds(app);
      const window = await openFeedback(app);
      await expect.poll(() => canvasIsDrawn(window)).toBe(true);
      await window.getByLabel('Your feedback').fill('Ending.');
      service.answer(500);
      await window.getByRole('button', { name: 'Send', exact: true }).click();
      await expect(window.getByRole('alert')).toBeVisible();
      expect(await ends()).toBe(0);
      service.answer(201);
      await window.getByRole('button', { name: 'Send', exact: true }).click();
      await expect(window.getByRole('status')).toBeVisible();
      await expect.poll(ends).toBe(1);
    } finally {
      await app.close();
      await service.close();
    }
  });

  test('removing the screenshot ends the markup', async () => {
    const service = await fakeService();
    const { app } = await launch(service.address, cleanup);
    try {
      const ends = await countMarkUpEnds(app);
      const window = await openFeedback(app);
      await expect.poll(() => canvasIsDrawn(window)).toBe(true);
      expect(await ends()).toBe(0);
      await window.getByRole('button', { name: 'Remove the screenshot' }).click();
      await expect.poll(ends).toBe(1);
    } finally {
      await app.close();
      await service.close();
    }
  });

  test('a dislike is posted as false, and a refusal or a missing service is said in the window', async () => {
    const service = await fakeService();
    const { app } = await launch(service.address, cleanup);
    try {
      const window = await openFeedback(app);
      await window.getByLabel('Your feedback').fill('It is slow.');
      await window.getByRole('button', { name: 'Dislike', exact: true }).click();
      service.answer(500);
      await window.getByRole('button', { name: 'Send', exact: true }).click();
      await expect(window.getByRole('alert')).toHaveText(
        'The feedback was not sent: The feedback service refused it (status 500).',
      );
      expect(service.posted.map((p) => (p.body as { liked: boolean }).liked)).toEqual([false]);
      await screenshotBothThemes(window, 'feedback-failed');

      // The text stays, and Send tries again.
      await service.close();
      await window.getByRole('button', { name: 'Send', exact: true }).click();
      await expect(window.getByRole('alert')).toHaveText(
        'The feedback was not sent: The feedback service did not answer.',
      );
      await expect(window.getByLabel('Your feedback')).toHaveValue('It is slow.');
    } finally {
      await app.close();
    }
  });

  test('Send feedback at the bottom of the sidebar opens the same window, and is not there on the Glasshouse page', async () => {
    const service = await fakeService();
    const { app, page } = await launch(service.address, cleanup);
    try {
      const item = page.locator('#sidebar-feedback');
      await expect(item).toHaveAccessibleName('Send feedback');
      await screenshotBothThemes(page, 'sidebar-send-feedback');
      const window = await openFeedback(app, () => item.click());
      await window.getByRole('button', { name: 'Close', exact: true }).click();
      await expect.poll(() => app.windows().length).toBe(1);

      await page.getByRole('button', { name: 'Glasshouse', exact: true }).click();
      await expect(item).toHaveCount(0);
      await page.getByRole('button', { name: 'Settings', exact: true }).click();
      await expect(item).toHaveText('Send feedback');
      await screenshotBothThemes(page, 'sidebar-send-feedback-open');
    } finally {
      await app.close();
      await service.close();
    }
  });

  test('the item is off on the Glasshouse page and on again after it', async () => {
    const service = await fakeService();
    const { app, page } = await launch(service.address, cleanup);
    try {
      await page.getByRole('button', { name: 'Glasshouse', exact: true }).click();
      await expect.poll(() => itemEnabled(app)).toBe(false);
      await page.getByRole('button', { name: 'Settings', exact: true }).click();
      await expect.poll(() => itemEnabled(app)).toBe(true);
    } finally {
      await app.close();
      await service.close();
    }
  });
});
