import { setTimeout as sleep } from 'node:timers/promises';
import { BrowserWindow } from 'electron';
import type { NativeImage, Rectangle, WebContents, WebContentsView } from 'electron';
import { appWebPreferences, loadAppPage, lockNavigation } from './app-window';
import { isFeedbackDraft } from './feedback-draft';
import { FEEDBACK_HASH } from './feedback-protocol';
import type { FeedbackContext, FeedbackDraft, FeedbackPicture } from './feedback-protocol';
import { captureOf } from './page-capture';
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
let context: FeedbackContext | null = null;
// What the person filled in when the window last closed without a send, for this run of the app.
let draft: FeedbackDraft | null = null;

/** The form's size, and the editor's: room for the screenshot to draw on. */
const FORM_SIZE = { width: 500, height: 600 } as const;
const EDITOR_SIZE = { width: 960, height: 720 } as const;

const CAPTURE_DEADLINE_MS = 5000;
/** How often the picture is taken when the window changes meanwhile, as it does while the app starts. */
const PICTURE_TRIES = 3;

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
 * capture stays empty (logged with the page and its size) or throws (logged with the message), and
 * when the captures take over five seconds (a web page that hangs must not keep the window from
 * opening). The picture is taken again when the window or a box changed size, or the views changed or
 * were re-stacked, during the captures (moving the window does not count); null when it keeps
 * changing.
 */
async function pictureOf(window: BrowserWindow): Promise<FeedbackPicture | null> {
  const capture = async (signal: AbortSignal): Promise<FeedbackPicture | null | 'changed'> => {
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
        `no feedback picture: the ${empty.name} (${sizeOf(empty.box)}) stayed empty; ` +
          `minimized ${String(window.isMinimized())}`,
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
      return 'changed';
    }
    return {
      width: page.box.width,
      png: page.image.toPNG().toString('base64'),
      views: views.map(({ box, image }) => ({ ...box, png: image.toPNG().toString('base64') })),
    };
  };
  const settled = async (signal: AbortSignal): Promise<FeedbackPicture | null> => {
    for (let again = 0; again < PICTURE_TRIES; again += 1) {
      const taken = await capture(signal);
      if (taken !== 'changed') {
        return taken;
      }
    }
    return null;
  };
  const stop = new AbortController();
  try {
    return await Promise.race([
      settled(stop.signal),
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

/** What else goes with the feedback, for as long as the feedback window is open. */
export function feedbackContext(): FeedbackContext | null {
  return context;
}

/** The draft kept from the last time the window closed without a send. */
export function feedbackDraft(): FeedbackDraft | null {
  return draft;
}

const isFeedbackWindow = (sender: WebContents): boolean =>
  feedbackWindow !== null && !feedbackWindow.isDestroyed() && feedbackWindow.webContents === sender;

/** Keeps what the feedback window `sender` holds; null, after a send, forgets it. */
export function saveFeedbackDraft(sender: WebContents, value: unknown): void {
  if (isFeedbackWindow(sender) && (value === null || isFeedbackDraft(value))) {
    draft = value;
  }
}

/** Sizes the feedback window `sender` for its form or for the screenshot editor. */
export function sizeFeedbackWindow(sender: WebContents, layout: unknown): void {
  if (feedbackWindow === null || !isFeedbackWindow(sender)) {
    return;
  }
  const size = layout === 'editor' ? EDITOR_SIZE : layout === 'form' ? FORM_SIZE : null;
  if (size !== null) {
    feedbackWindow.setContentSize(size.width, size.height);
    feedbackWindow.center();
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
  contextNow: () => FeedbackContext,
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
  context = contextNow();
  const modalTo = parent !== null && !parent.isDestroyed() ? parent : undefined;
  const window = new BrowserWindow({
    width: FORM_SIZE.width,
    height: FORM_SIZE.height,
    useContentSize: true,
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
  window.setContentSize(FORM_SIZE.width, FORM_SIZE.height);
  lockNavigation(window);
  window.on('closed', () => {
    feedbackWindow = null;
    picture = null;
    context = null;
  });
  loadAppPage(window, FEEDBACK_HASH);
}
