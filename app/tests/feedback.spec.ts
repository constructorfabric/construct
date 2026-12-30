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
  // On a machine with no graphics card Chromium can take longer to find that out than the app waits
  // for a picture, and until then no capture is answered.
  await expect
    .poll(
      () =>
        app.evaluate(({ BrowserWindow }) =>
          Promise.race([
            BrowserWindow.getAllWindows()[0]
              ?.webContents.capturePage()
              .then(
                (image) => !image.isEmpty(),
                () => false,
              ),
            new Promise<boolean>((resolve) => {
              setTimeout(() => {
                resolve(false);
              }, 500);
            }),
          ]),
        ),
      { timeout: 20_000 },
    )
    .toBe(true);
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

const itemEnabled = (app: ElectronApplication): Promise<boolean | undefined> =>
  app.evaluate(({ Menu }) => Menu.getApplicationMenu()?.getMenuItemById('send-feedback')?.enabled);

/** Presses the button that closes the feedback window, and waits until the app has closed it. */
async function closeWith(app: ElectronApplication, window: Page, name: string): Promise<void> {
  await window
    .getByRole('button', { name, exact: true })
    .click()
    .catch((error: unknown) => {
      // The window can be gone before the press has been answered.
      if (!window.isClosed()) {
        throw error;
      }
    });
  // The app's own count: a window it still has would be brought up again, and no new one opened.
  await expect
    .poll(() => app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows().length))
    .toBe(1);
}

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

/** The posted body of the only feedback the service got, without its screenshot. */
const postedBody = (posted: readonly Posted[]): Record<string, unknown> =>
  Object.fromEntries(
    Object.entries(posted[0]?.body as Record<string, unknown>).filter(
      ([key]) => key !== 'screenshot',
    ),
  );

/** The width and height of the posted screenshot, read from its PNG header. */
const postedSize = (posted: readonly Posted[]): number[] => {
  const body = posted[0]?.body as { screenshot: string } | undefined;
  const png = Buffer.from(body?.screenshot ?? '', 'base64');
  expect(png.subarray(0, 8)).toEqual(Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]));
  return [png.readUInt32BE(16), png.readUInt32BE(20)];
};

/** What the app says it is and runs on, as the feedback carries it. */
const contextOf = (app: ElectronApplication): Promise<{ app_version: string; system: string }> =>
  app.evaluate(({ app: electronApp }) => ({
    app_version: electronApp.getVersion(),
    system: `${process.platform === 'darwin' ? 'macOS' : process.platform === 'win32' ? 'Windows' : 'Linux'} ${process.getSystemVersion()}`,
  }));

/** Drags on the editor's picture from (`x1`, `y1`) to (`x2`, `y2`), in percent of the picture. */
async function dragOnPicture(
  window: Page,
  from: readonly [number, number],
  to: readonly [number, number],
): Promise<void> {
  const box = await window.getByRole('img', { name: 'The screenshot, to draw on' }).boundingBox();
  if (box === null) {
    throw new Error('the picture to draw on is not shown');
  }
  const at = ([x, y]: readonly [number, number]) =>
    [box.x + (box.width * x) / 100, box.y + (box.height * y) / 100] as const;
  await window.mouse.move(...at(from));
  await window.mouse.down();
  for (let step = 1; step <= 5; step += 1) {
    const x = from[0] + ((to[0] - from[0]) * step) / 5;
    const y = from[1] + ((to[1] - from[1]) * step) / 5;
    await window.mouse.move(...at([x, y]));
  }
  await window.mouse.up();
}

/**
 * True when a pixel of the highlight's red is within three pixels across the edge at (`x`, `y`):
 * the drag starts between pixels, so the edge may fall a pixel either way.
 */
const redEdgeNear = async (window: Page, x: number, y: number): Promise<boolean> => {
  for (let dx = -3; dx <= 3; dx += 1) {
    const pixel = await pixelAt(window, x + dx, y);
    if (pixel[0] === 229 && pixel[1] === 72 && pixel[2] === 77) {
      return true;
    }
  }
  return false;
};

const contentSize = (app: ElectronApplication): Promise<number[]> =>
  app.evaluate(({ BrowserWindow }) => {
    const window = BrowserWindow.getAllWindows().find((w) => w.isModal());
    const box = window?.getContentBounds();
    return [box?.width ?? 0, box?.height ?? 0];
  });

test.describe('send feedback', () => {
  const cleanup: string[] = [];
  test.afterAll(() => {
    for (const dir of cleanup) {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  test('the menu item opens a modal window; Send posts the text, the like, the name, the screenshot and what else goes with it', async () => {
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
      await expect(window.getByRole('img', { name: shotLabel })).toBeVisible();
      await expect.poll(() => canvasIsDrawn(window)).toBe(true);
      await expect(window.getByText('Screenshot of Browser')).toBeVisible();
      const context = await contextOf(app);
      await expect(
        window.getByText(
          `Also sends: Construct ${context.app_version} · ${context.system} · Browser page`,
        ),
      ).toBeVisible();
      await screenshotBothThemes(window, 'feedback-empty');

      await window.getByLabel('Your feedback').fill('The menu is easy to find.');
      await window.getByRole('button', { name: 'Like', exact: true }).click();
      await expect(window.getByRole('button', { name: 'Like', exact: true })).toHaveAttribute(
        'aria-pressed',
        'true',
      );
      await screenshotBothThemes(window, 'feedback-filled');
      const shown = await window.evaluate(() => {
        const canvas = document.querySelector('canvas');
        return [canvas?.width ?? 0, canvas?.height ?? 0];
      });
      expect(shown[0]).toBeGreaterThan(300);
      await send.click();
      await expect(window.getByRole('status')).toContainText('Thanks, it’s sent');
      await expect(window.getByRole('status')).toContainText(
        'The Construct team got it, with your screenshot.',
      );
      expect(service.posted).toHaveLength(1);
      expect(service.posted[0]).toMatchObject({ method: 'POST', url: '/feedback/v1/feedback' });
      expect(postedBody(service.posted)).toEqual({
        text: 'The menu is easy to find.',
        liked: true,
        name: 'Ada Lovelace',
        source: 'computer',
        page: 'Browser',
        ...context,
      });
      expect(postedSize(service.posted)).toEqual(shown);
      await screenshotBothThemes(window, 'feedback-sent');
      expect(violations(), 'Content security policy violations').toEqual([]);

      await closeWith(app, window, 'Close');
    } finally {
      await app.close();
      await service.close();
    }
  });

  test('the page the person was on goes with the feedback', async () => {
    const service = await fakeService();
    const { app, page } = await launch(service.address, cleanup);
    try {
      await page.getByRole('button', { name: 'Status', exact: true }).click();
      const window = await openFeedback(app);
      await expect(window.getByText('Screenshot of Status')).toBeVisible();
      await window.getByLabel('Your feedback').fill('Status page.');
      await window.getByRole('button', { name: 'Send', exact: true }).click();
      await expect(window.getByRole('status')).toBeVisible();
      expect(postedBody(service.posted).page).toBe('Status');
    } finally {
      await app.close();
      await service.close();
    }
  });

  test('the person can delete the screenshot and add it back; a deleted one is not posted', async () => {
    const service = await fakeService();
    const { app } = await launch(service.address, cleanup);
    try {
      const window = await openFeedback(app);
      await expect(window.getByRole('img', { name: shotLabel })).toBeVisible();
      await window.getByRole('button', { name: 'Remove the screenshot' }).click();
      await expect(window.getByRole('img', { name: shotLabel })).toHaveCount(0);
      await expect(window.getByText('No screenshot')).toBeVisible();
      await screenshotBothThemes(window, 'feedback-without-screenshot');
      await window.getByRole('button', { name: 'Add screenshot' }).click();
      await expect(window.getByRole('img', { name: shotLabel })).toBeVisible();
      await window.getByRole('button', { name: 'Remove the screenshot' }).click();
      await window.getByLabel('Your feedback').fill('No picture, please.');
      await window.getByRole('button', { name: 'Send', exact: true }).click();
      await expect(window.getByRole('status')).toContainText('The Construct team got it.');
      expect(service.posted[0]?.body).not.toHaveProperty('screenshot');
    } finally {
      await app.close();
      await service.close();
    }
  });

  test('Send and Cancel stay in view in the window as it opens', async () => {
    const service = await fakeService();
    const { app } = await launch(service.address, cleanup);
    try {
      const window = await openFeedback(app);
      await window.getByRole('checkbox', { name: 'You may contact me about this' }).click();
      const inView = async (name: string): Promise<boolean> => {
        const box = await window.getByRole('button', { name, exact: true }).boundingBox();
        const height = await window.evaluate(() => globalThis.innerHeight);
        const scrolled = await window.evaluate(() => document.querySelector('main')?.scrollTop);
        return box !== null && box.y + box.height <= height && scrolled === 0;
      };
      expect(await inView('Send')).toBe(true);
      expect(await inView('Cancel')).toBe(true);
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
      await window.getByLabel('Your feedback').fill('Wide.');
      await expect(window.getByRole('button', { name: 'Send', exact: true })).toBeEnabled();
      await expect
        .poll(() => window.evaluate(() => document.querySelector('canvas')?.width))
        .toBe(1600);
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

  test('the editor draws a highlight and paints over a detail, and the posted screenshot has both', async () => {
    const service = await fakeService();
    const { app } = await launch(service.address, cleanup);
    try {
      const window = await openFeedback(app);
      await expect.poll(() => canvasIsDrawn(window)).toBe(true);
      const [width, height] = await window.evaluate(() => {
        const canvas = document.querySelector('canvas');
        return [canvas?.width ?? 0, canvas?.height ?? 0];
      });
      const form = await contentSize(app);
      await window.getByRole('button', { name: 'Edit the screenshot' }).first().click();
      await expect(window.getByRole('heading', { name: 'Edit screenshot' })).toBeVisible();
      // The window grows for the picture, and comes back to the form's size after.
      await expect.poll(() => contentSize(app)).not.toEqual(form);
      await expect(window.getByRole('button', { name: 'Highlight' })).toHaveAttribute(
        'aria-pressed',
        'true',
      );
      await dragOnPicture(window, [10, 10], [30, 30]);
      await window.getByRole('button', { name: 'Marker' }).click();
      await dragOnPicture(window, [50, 60], [80, 60]);
      await screenshotBothThemes(window, 'feedback-editor-drawn');
      await window.getByRole('button', { name: 'Done', exact: true }).click();
      await expect.poll(() => contentSize(app)).toEqual(form);
      await expect(
        window.getByText('2 marks added. Hide anything private before sending.'),
      ).toBeVisible();
      await screenshotBothThemes(window, 'feedback-marked');
      // The highlight's red edge at its corner, and the marker's dark under its stroke.
      expect(await redEdgeNear(window, Math.round(width * 0.1), Math.round(height * 0.2))).toBe(
        true,
      );
      const painted = await pixelAt(window, Math.round(width * 0.65), Math.round(height * 0.6));
      expect(painted.slice(0, 3)).toEqual([15, 23, 42]);

      await window.getByLabel('Your feedback').fill('Marked.');
      await window.getByRole('button', { name: 'Send', exact: true }).click();
      await expect(window.getByRole('status')).toBeVisible();
      expect(postedSize(service.posted)).toEqual([width, height]);
    } finally {
      await app.close();
      await service.close();
    }
  });

  test('the editor zooms with − and +, with Command or Control and a scroll, and back to fit with the percentage', async () => {
    const service = await fakeService();
    const { app } = await launch(service.address, cleanup);
    try {
      const window = await openFeedback(app);
      await expect.poll(() => canvasIsDrawn(window)).toBe(true);
      await window.getByRole('button', { name: 'Edit the screenshot' }).first().click();
      const picture = window.getByRole('img', { name: 'The screenshot, to draw on' });
      // Exercise scrollbars that take up layout space even on Macs with overlay scrollbars.
      await app.evaluate(async ({ BrowserWindow }) => {
        const editor = BrowserWindow.getAllWindows().find((w) => w.isModal());
        if (!editor) throw new Error('missing feedback editor');
        await editor.webContents.insertCSS('::-webkit-scrollbar { width: 15px; height: 15px; }');
      });
      const widthOf = async (): Promise<number> => (await picture.boundingBox())?.width ?? 0;
      const scrolled = (): Promise<number[]> =>
        window.evaluate(() => {
          const box = document.querySelector('canvas')?.parentElement;
          return [box?.scrollLeft ?? 0, box?.scrollTop ?? 0];
        });
      await expect(window.getByRole('button', { name: '100%' })).toBeVisible();
      await expect(window.getByRole('button', { name: 'Zoom out' })).toBeDisabled();
      await expect.poll(() => contentSize(app)).toEqual([960, 720]);
      let fit = 0;
      await expect
        .poll(async () => {
          const before = fit;
          fit = await widthOf();
          return fit === before;
        })
        .toBe(true);
      expect(fit).toBeGreaterThan(300);

      await window.getByRole('button', { name: 'Zoom in' }).click();
      await expect(window.getByRole('button', { name: '150%' })).toBeVisible();
      await expect.poll(widthOf).toBeCloseTo(fit * 1.5, 0);
      await window.getByRole('button', { name: 'Zoom in' }).click();
      await expect(window.getByRole('button', { name: '200%' })).toBeVisible();
      await expect.poll(widthOf).toBeCloseTo(fit * 2, 0);
      // The middle of the picture stays in the middle of the box, so the picture is scrolled.
      const [left, top] = await scrolled();
      expect(left).toBeGreaterThan(0);
      expect(top).toBeGreaterThan(0);
      await screenshotBothThemes(window, 'feedback-editor-zoom');

      // A mark drawn on the zoomed picture lands where the pointer was.
      await dragOnPicture(window, [45, 45], [55, 55]);
      await window.getByRole('button', { name: '200%' }).click();
      await expect(window.getByRole('button', { name: '100%' })).toBeVisible();
      await expect.poll(widthOf).toBeCloseTo(fit, 0);

      const box = await picture.boundingBox();
      if (box === null) {
        throw new Error('no picture');
      }
      await window.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
      await window.keyboard.down('Control');
      await window.mouse.wheel(0, -60);
      await window.keyboard.up('Control');
      await expect.poll(widthOf).toBeGreaterThan(fit * 1.2);

      await window.getByRole('button', { name: 'Done', exact: true }).click();
      await expect(
        window.getByText('1 mark added. Hide anything private before sending.'),
      ).toBeVisible();
      const [width, height] = await window.evaluate(() => {
        const canvas = document.querySelector('canvas');
        return [canvas?.width ?? 0, canvas?.height ?? 0];
      });
      expect(await redEdgeNear(window, Math.round(width * 0.45), Math.round(height * 0.5))).toBe(
        true,
      );
    } finally {
      await app.close();
      await service.close();
    }
  });

  test('Crop cuts the screenshot to the frame dragged in; Undo and Cancel take marks back', async () => {
    const service = await fakeService();
    const { app } = await launch(service.address, cleanup);
    try {
      const window = await openFeedback(app);
      await expect.poll(() => canvasIsDrawn(window)).toBe(true);
      const [width, height] = await window.evaluate(() => {
        const canvas = document.querySelector('canvas');
        return [canvas?.width ?? 0, canvas?.height ?? 0];
      });
      const edit = window.getByRole('button', { name: 'Edit the screenshot' }).first();

      // Cancel drops what was drawn in the editor.
      await edit.click();
      await dragOnPicture(window, [10, 10], [30, 30]);
      await window.getByRole('button', { name: 'Cancel', exact: true }).click();
      await expect(
        window.getByText('Attached automatically. Hide anything private before sending.'),
      ).toBeVisible();

      // Undo takes the last mark back.
      await edit.click();
      await dragOnPicture(window, [10, 10], [30, 30]);
      await dragOnPicture(window, [40, 40], [60, 60]);
      await window.getByRole('button', { name: 'Undo' }).click();

      await window.getByRole('button', { name: 'Crop' }).click();
      await dragOnPicture(window, [99, 99], [50, 50]);
      await screenshotBothThemes(window, 'feedback-editor-crop');
      await window.getByRole('button', { name: 'Done', exact: true }).click();
      await expect(
        window.getByText('1 mark added, cropped. Hide anything private before sending.'),
      ).toBeVisible();
      const cropped = await window.evaluate(() => {
        const canvas = document.querySelector('canvas');
        return [canvas?.width ?? 0, canvas?.height ?? 0];
      });
      expect(Math.abs((cropped[0] ?? 0) - width / 2)).toBeLessThanOrEqual(2);
      expect(Math.abs((cropped[1] ?? 0) - height / 2)).toBeLessThanOrEqual(2);

      await window.getByLabel('Your feedback').fill('Cropped.');
      await window.getByRole('button', { name: 'Send', exact: true }).click();
      await expect(window.getByRole('status')).toBeVisible();
      expect(postedSize(service.posted)).toEqual(cropped);
    } finally {
      await app.close();
      await service.close();
    }
  });

  test('the person may be contacted: the email is checked, and posted only when the box is ticked', async () => {
    const service = await fakeService();
    const { app } = await launch(service.address, cleanup);
    try {
      const window = await openFeedback(app);
      const send = window.getByRole('button', { name: 'Send', exact: true });
      const email = window.getByLabel('Email to contact you');
      await window.getByLabel('Your feedback').fill('Write to me.');
      await expect(email).toHaveCount(0);
      await window.getByRole('checkbox', { name: 'You may contact me about this' }).click();
      await expect(send).toBeDisabled();
      await email.fill('ada');
      await email.blur();
      await expect(
        window.getByText('Enter a valid email, for example name@company.com.'),
      ).toBeVisible();
      await expect(send).toBeDisabled();
      await screenshotBothThemes(window, 'feedback-email-invalid');
      await email.fill('ada@example.com');
      await expect(send).toBeEnabled();
      await screenshotBothThemes(window, 'feedback-contact');
      await send.click();
      await expect(window.getByRole('status')).toContainText(
        'They may write to you at ada@example.com.',
      );
      expect(postedBody(service.posted).email).toBe('ada@example.com');
    } finally {
      await app.close();
      await service.close();
    }
  });

  test('a like or a dislike alone is enough to send', async () => {
    const service = await fakeService();
    const { app } = await launch(service.address, cleanup);
    try {
      const window = await openFeedback(app);
      const send = window.getByRole('button', { name: 'Send', exact: true });
      await expect(send).toBeDisabled();
      await window.getByRole('button', { name: 'Dislike', exact: true }).click();
      await expect(send).toBeEnabled();
      // Taking the dislike back leaves nothing to send.
      await window.getByRole('button', { name: 'Dislike', exact: true }).click();
      await expect(send).toBeDisabled();
      await window.getByRole('button', { name: 'Like', exact: true }).click();
      await send.click();
      await expect(window.getByRole('status')).toBeVisible();
      expect(postedBody(service.posted)).toMatchObject({ text: '', liked: true });
    } finally {
      await app.close();
      await service.close();
    }
  });

  test('Command or Control and Enter sends', async () => {
    const service = await fakeService();
    const { app } = await launch(service.address, cleanup);
    try {
      const window = await openFeedback(app);
      const text = window.getByLabel('Your feedback');
      await text.fill('From the keyboard.');
      await expect(window.getByRole('button', { name: 'Send', exact: true })).toBeEnabled();
      await text.press(process.platform === 'darwin' ? 'Meta+Enter' : 'Control+Enter');
      await expect(window.getByRole('status')).toBeVisible();
      expect(postedBody(service.posted).text).toBe('From the keyboard.');
    } finally {
      await app.close();
      await service.close();
    }
  });

  test('closing without a send keeps the draft for the next open; a send clears it', async () => {
    const service = await fakeService();
    const { app } = await launch(service.address, cleanup);
    try {
      let window = await openFeedback(app);
      await window.getByLabel('Your feedback').fill('Half written.');
      await window.getByRole('button', { name: 'Dislike', exact: true }).click();
      await window.getByRole('checkbox', { name: 'You may contact me about this' }).click();
      await window.getByLabel('Email to contact you').fill('ada@example.com');
      await window.getByRole('button', { name: 'Edit the screenshot' }).first().click();
      await dragOnPicture(window, [10, 10], [30, 30]);
      await window.getByRole('button', { name: 'Done', exact: true }).click();
      await expect(
        window.getByText('1 mark added. Hide anything private before sending.'),
      ).toBeVisible();
      await closeWith(app, window, 'Cancel');

      window = await openFeedback(app);
      await expect(window.getByLabel('Your feedback')).toHaveValue('Half written.');
      await expect(window.getByRole('button', { name: 'Dislike', exact: true })).toHaveAttribute(
        'aria-pressed',
        'true',
      );
      await expect(
        window.getByRole('checkbox', { name: 'You may contact me about this' }),
      ).toBeChecked();
      await expect(window.getByLabel('Email to contact you')).toHaveValue('ada@example.com');
      await expect(
        window.getByText('1 mark added. Hide anything private before sending.'),
      ).toBeVisible();
      await window.getByRole('button', { name: 'Send', exact: true }).click();
      await expect(window.getByRole('status')).toBeVisible();
      await closeWith(app, window, 'Close');

      window = await openFeedback(app);
      await expect(window.getByLabel('Your feedback')).toHaveValue('');
      await expect(
        window.getByRole('checkbox', { name: 'You may contact me about this' }),
      ).not.toBeChecked();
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
      await closeWith(app, window, 'Cancel');

      await page.getByRole('button', { name: 'Glasshouse', exact: true }).click();
      await expect(item).toHaveCount(0);
      await page.getByRole('button', { name: 'Settings', exact: true }).click();
      await expect(item).toHaveText('Send feedback');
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
