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
async function launch(address: string, cleanup: string[]): Promise<Launched> {
  const dir = mkdtempSync(path.join(tmpdir(), 'cb-feedback-'));
  cleanup.push(dir);
  const bin = writeStandInTool('id', 'echo "Ada Lovelace"');
  cleanup.push(bin);
  const app = await electron.launch({
    args: [appDir, '--no-sandbox', `--user-data-dir=${path.join(dir, 'data')}`],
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

const itemEnabled = (app: ElectronApplication): Promise<boolean | undefined> =>
  app.evaluate(({ Menu }) => Menu.getApplicationMenu()?.getMenuItemById('send-feedback')?.enabled);

async function openFeedback(app: ElectronApplication): Promise<Page> {
  const opened = app.waitForEvent('window');
  await app.evaluate(({ Menu }) => {
    Menu.getApplicationMenu()?.getMenuItemById('send-feedback')?.click();
  });
  const window = await opened;
  await window.getByRole('heading', { name: 'Send Feedback' }).waitFor();
  return window;
}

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
      await send.click();
      await expect(window.getByRole('status')).toHaveText('Thank you, your feedback was sent.');
      expect(service.posted).toEqual([
        {
          method: 'POST',
          url: '/feedback/v1/feedback',
          body: {
            text: 'The menu is easy to find.',
            liked: true,
            name: 'Ada Lovelace',
            source: 'computer',
          },
        },
      ]);
      await screenshotBothThemes(window, 'feedback-sent');
      expect(violations(), 'Content security policy violations').toEqual([]);

      await window.getByRole('button', { name: 'Close', exact: true }).click();
      await expect.poll(() => app.windows().length).toBe(1);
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
