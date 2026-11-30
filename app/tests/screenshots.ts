import type { CDPSession, ElectronApplication, Page } from '@playwright/test';
import { writeFileSync } from 'node:fs';
import path from 'node:path';

type Scheme = 'light' | 'dark';

const screenshotDir = path.resolve(__dirname, '..', 'test-results', 'screenshots');

// Neither `nativeTheme` nor `page.emulateMedia` changes the theme in an Electron window under a
// virtual display; the DevTools protocol does.
export async function screenshotInTheme(
  page: Page,
  cdp: CDPSession,
  scheme: Scheme,
  name: string,
): Promise<void> {
  await cdp.send('Emulation.setEmulatedMedia', {
    features: [{ name: 'prefers-color-scheme', value: scheme }],
  });
  // The kit eases colours between themes; a screenshot taken mid-way shows a mix of both. Only
  // animations that end are waited for: a shimmer repeats, and a scroll-driven one follows the
  // scroll position, so neither ever finishes.
  await page.evaluate(() =>
    Promise.all(
      document
        .getAnimations()
        .filter(
          (a) =>
            a.timeline instanceof DocumentTimeline &&
            Number.isFinite(a.effect?.getComputedTiming().endTime),
        )
        // A transition the page replaces while it runs ends by being cancelled: that is an end too.
        .map((a) =>
          a.finished.catch((error: unknown) => {
            if (!(error instanceof DOMException && error.name === 'AbortError')) {
              throw error;
            }
          }),
        ),
    ),
  );
  await page.screenshot({ path: path.join(screenshotDir, `${name}-${scheme}.png`) });
}

export async function screenshotBothThemes(page: Page, name: string): Promise<void> {
  const cdp = await page.context().newCDPSession(page);
  for (const scheme of ['light', 'dark'] as const) {
    await screenshotInTheme(page, cdp, scheme, name);
  }
}

/** A page the main process draws over the window, as a PNG, and where it is in the window. */
interface DrawnView {
  readonly x: number;
  readonly y: number;
  readonly width: number;
  readonly height: number;
  readonly png: string;
}

/**
 * Like `screenshotBothThemes`, with the web pages the main process draws over the window (the
 * link panel, the Glasshouse page) put in their boxes: a screenshot of the window alone shows
 * those boxes empty.
 */
export async function screenshotWindowBothThemes(
  app: ElectronApplication,
  page: Page,
  name: string,
): Promise<void> {
  const cdp = await page.context().newCDPSession(page);
  for (const scheme of ['light', 'dark'] as const) {
    await screenshotInTheme(page, cdp, scheme, name);
    const file = path.join(screenshotDir, `${name}-${scheme}.png`);
    const views: DrawnView[] = await app.evaluate(async ({ BrowserWindow }) => {
      const window = BrowserWindow.getAllWindows()[0];
      const shown = (window?.contentView.children ?? []).filter(
        (child) => 'webContents' in child && child.getVisible(),
      );
      return Promise.all(
        shown.map(async (child) => {
          const view = child as Electron.WebContentsView;
          const image = await view.webContents.capturePage();
          return { ...view.getBounds(), png: image.toPNG().toString('base64') };
        }),
      );
    });
    if (views.length === 0) {
      continue;
    }
    const base = (await page.screenshot()).toString('base64');
    // The window's own page puts the pictures together, so the tests need no image library.
    const merged = await page.evaluate(
      async ({ base, views }) => {
        const bitmap = (png: string) =>
          createImageBitmap(
            new Blob([Uint8Array.from(atob(png), (c) => c.charCodeAt(0))], { type: 'image/png' }),
          );
        const window = await bitmap(base);
        const scale = window.width / innerWidth;
        const canvas = document.createElement('canvas');
        canvas.width = window.width;
        canvas.height = window.height;
        const context = canvas.getContext('2d');
        if (context === null) {
          throw new Error('no 2D context');
        }
        context.drawImage(window, 0, 0);
        for (const view of views) {
          context.drawImage(
            await bitmap(view.png),
            view.x * scale,
            view.y * scale,
            view.width * scale,
            view.height * scale,
          );
        }
        return canvas.toDataURL('image/png').split(',')[1] ?? '';
      },
      { base, views },
    );
    writeFileSync(file, Buffer.from(merged, 'base64'));
  }
}
