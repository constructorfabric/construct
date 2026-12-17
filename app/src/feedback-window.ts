import { setTimeout as sleep } from 'node:timers/promises';
import { BrowserWindow } from 'electron';
import type { NativeImage, Rectangle, WebContents, WebContentsView } from 'electron';
import { appWebPreferences, loadAppPage, lockNavigation } from './app-window';
import { createMarkup } from './feedback-markup';
import type { Markup } from './feedback-markup';
import { FEEDBACK_HASH, FEEDBACK_MARKED_UP_CHANNEL } from './feedback-protocol';
import type { FeedbackPicture } from './feedback-protocol';
import { t } from './translation';

/** The web pages the app draws over its window that are showing and have a box to show in. */
const shownViews = (window: BrowserWindow): WebContentsView[] =>
  window.contentView.children.filter((child): child is WebContentsView => {
    if (!('webContents' in child) || !child.getVisible()) {
      return false;
    }
    const { width, height } = child.getBounds();
    return width > 0 && height > 0;
  });

let feedbackWindow: BrowserWindow | null = null;
let opening = false;
let picture: FeedbackPicture | null = null;
let markup: Markup | null = null;

const RETRIES_OF_EMPTY_CAPTURE = 5;
const RETRY_WAIT_MS = 200;
const CAPTURE_DEADLINE_MS = 5000;

/** A page's picture, asked again a few times while it comes back empty. */
async function captureOf(contents: WebContents): Promise<NativeImage> {
  let image = await contents.capturePage();
  for (let again = 0; again < RETRIES_OF_EMPTY_CAPTURE && image.isEmpty(); again += 1) {
    await sleep(RETRY_WAIT_MS);
    image = await contents.capturePage();
  }
  return image;
}

interface Shot {
  readonly name: string;
  readonly contents: WebContents;
  readonly boundsNow: () => Rectangle;
  readonly box: Rectangle;
  readonly image: NativeImage;
}

const sameViews = (a: readonly WebContents[], b: readonly WebContents[]): boolean =>
  a.length === b.length && a.every((contents, i) => contents === b[i]);

const sizeOf = (box: Rectangle): string => `${box.width}x${box.height}`;

/**
 * The window's own page, and every web page the app draws over it that is showing, at its box
 * (the window's page has those boxes empty). Null, and the feedback goes without a picture, when a
 * capture stays empty (logged with the page and its size) or throws (logged with the message), when
 * the window or a box changed size, or the views changed or were re-stacked, during the captures
 * (moving the window does not count), and when the captures take over five seconds (a web page that
 * hangs must not keep the window from opening).
 */
async function pictureOf(window: BrowserWindow): Promise<FeedbackPicture | null> {
  const capture = async (signal: AbortSignal): Promise<FeedbackPicture | null> => {
    const shoot = async (
      name: string,
      contents: WebContents,
      boundsNow: () => Rectangle,
    ): Promise<Shot> => ({
      name,
      contents,
      boundsNow,
      box: boundsNow(),
      image: await captureOf(contents),
    });
    const [page, ...views] = await Promise.all([
      shoot('window page', window.webContents, () => window.getContentBounds()),
      ...shownViews(window).map((view) =>
        shoot('web view', view.webContents, () => view.getBounds()),
      ),
    ]);
    if (signal.aborted) {
      return null;
    }
    const empty = [page, ...views].find(({ image }) => image.isEmpty());
    if (empty !== undefined) {
      console.error(
        `no feedback picture: the ${empty.name} (${sizeOf(empty.box)}) stayed empty after ` +
          `${RETRIES_OF_EMPTY_CAPTURE} retries; minimized ${String(window.isMinimized())}`,
      );
      return null;
    }
    if (
      !sameViews(
        shownViews(window).map((view) => view.webContents),
        views.map(({ contents }) => contents),
      ) ||
      [page, ...views].some(({ box, boundsNow }) => sizeOf(box) !== sizeOf(boundsNow()))
    ) {
      return null;
    }
    return {
      width: page.box.width,
      png: page.image.toPNG().toString('base64'),
      views: views.map(({ box, image }) => ({ ...box, png: image.toPNG().toString('base64') })),
    };
  };
  const stop = new AbortController();
  try {
    return await Promise.race([
      capture(stop.signal),
      sleep(CAPTURE_DEADLINE_MS, stop.signal).then(() => null),
    ]);
  } catch (error) {
    console.error('the window was not captured:', error instanceof Error ? error.message : error);
    return null;
  } finally {
    stop.abort();
  }
}

/**
 * The picture taken before the feedback window opened, for as long as that window is open (a
 * development run renders the page twice, and both asks need it).
 */
export function feedbackPicture(): FeedbackPicture | null {
  return picture;
}

/**
 * Opens the picture (a PNG in base64) of the feedback window `sender` in Preview, and sends the
 * window the picture again each time the person saves it there. Only macOS has Preview.
 */
export async function markUpFeedbackPicture(
  sender: WebContents,
  png: unknown,
  platform: NodeJS.Platform = process.platform,
): Promise<void> {
  if (platform !== 'darwin' || typeof png !== 'string' || png === '') {
    throw new Error('the picture cannot be marked up here');
  }
  if (
    feedbackWindow === null ||
    feedbackWindow.isDestroyed() ||
    feedbackWindow.webContents !== sender
  ) {
    throw new Error('only the feedback window marks its picture up');
  }
  markup ??= createMarkup(
    (marked) => {
      if (!sender.isDestroyed()) {
        sender.send(FEEDBACK_MARKED_UP_CHANNEL, marked);
      }
    },
    (error) => {
      console.error(
        'the marked up picture was not read:',
        error instanceof Error ? error.message : error,
      );
    },
  );
  await markup.start(png);
}

/** Ends the markup of the feedback window `sender`: its file is removed and its watch stopped. */
export function endFeedbackMarkUp(sender: WebContents): void {
  if (
    feedbackWindow !== null &&
    !feedbackWindow.isDestroyed() &&
    feedbackWindow.webContents === sender
  ) {
    markup?.stop();
  }
}

/**
 * Opens the feedback window, or brings the open one up. It is a window of its own, modal to the
 * app's window: the web pages the app draws above its window would cover anything inside it.
 * Its page is the app's page with `#feedback`, which shows the form and the picture of the app's
 * window taken just before it opened.
 */
export async function openFeedbackWindow(
  parent: BrowserWindow | null,
  mayOpen: () => boolean,
): Promise<void> {
  if (feedbackWindow !== null && !feedbackWindow.isDestroyed()) {
    feedbackWindow.focus();
    return;
  }
  if (opening) {
    return;
  }
  opening = true;
  try {
    // The picture comes first: once the window is up, it covers the app's.
    picture = parent !== null && !parent.isDestroyed() ? await pictureOf(parent) : null;
  } finally {
    opening = false;
  }
  // The capture takes time, and the Glasshouse page can have come up meanwhile.
  if (!mayOpen()) {
    picture = null;
    return;
  }
  const modalTo = parent !== null && !parent.isDestroyed() ? parent : undefined;
  const window = new BrowserWindow({
    width: 460,
    // The picture needs room: without one the window is as it was.
    height: picture === null ? 540 : 720,
    title: t('Feedback.Title'),
    parent: modalTo,
    modal: modalTo !== undefined,
    resizable: false,
    minimizable: false,
    maximizable: false,
    fullscreenable: false,
    webPreferences: appWebPreferences,
  });
  feedbackWindow = window;
  window.setMenuBarVisibility(false);
  lockNavigation(window);
  window.on('closed', () => {
    feedbackWindow = null;
    picture = null;
    markup?.stop();
    markup = null;
  });
  loadAppPage(window, FEEDBACK_HASH);
}
