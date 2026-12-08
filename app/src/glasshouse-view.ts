import { app, clipboard, ClipboardItem, desktopCapturer } from 'electron';
import type { BrowserWindow, ClipboardBookmark, Session, WebContents } from 'electron';
import { BrowserPage, isBounds } from './browser-view';
import { deepLinkAddress } from './deep-link';
import {
  allowsTrustedCheck,
  allowsTrustedPermission,
  isTrusted,
  screenToShare,
  trustedOrigins,
} from './glasshouse-trust';
import {
  BLOCKED_NOTICE_MS,
  ClipboardHold,
  GLASSHOUSE_PARTITION,
  ScreenGuard,
  isFocusInput,
  refusedShortcut,
  screenshotModeOf,
  GLASSHOUSE_REQUESTED_CHANNEL,
  GLASSHOUSE_STATE_CHANNEL,
  glasshouseUserAgent,
  startAddress,
  typedAddress,
  withSandbox,
} from './glasshouse';
import type { BlockedAction, GlasshouseState, GoResult } from './glasshouse';

/** What the clipboard held: every type of every item, and a text that tells two clipboards apart. */
interface Saved {
  readonly items: readonly Record<string, Blob | ClipboardBookmark>[];
  readonly fingerprint: string;
}

async function readClipboard(): Promise<Saved> {
  const items: Record<string, Blob | ClipboardBookmark>[] = [];
  const parts: string[] = [];
  for (const item of await clipboard.read()) {
    const entry: Record<string, Blob | ClipboardBookmark> = {};
    for (const type of item.types) {
      // A type that cannot be read is left out of the copy; the rest is kept.
      const value = await item.getType(type).catch(() => null);
      if (value === null) {
        continue;
      }
      entry[type] = value;
      parts.push(
        value instanceof Blob
          ? `${type}:${value.size}:${value.type.startsWith('text/') ? await value.text() : ''}`
          : `${type}:${JSON.stringify(value)}`,
      );
    }
    if (Object.keys(entry).length > 0) {
      items.push(entry);
    }
  }
  return { items, fingerprint: parts.join('\n') };
}

/** The system clipboard, kept and put back with Electron's own `clipboard`. Shared with Proctor's page. */
export const systemClipboard = {
  save: readClipboard,
  async restore(saved: Saved): Promise<void> {
    // What it holds already (the page copied nothing) is left alone.
    if ((await readClipboard()).fingerprint === saved.fingerprint) {
      return;
    }
    if (saved.items.length === 0) {
      clipboard.clear();
      return;
    }
    await clipboard.write(saved.items.map((entry) => new ClipboardItem(entry)));
  },
  clear: () => {
    clipboard.clear();
  },
};

/**
 * Sandboxes every document and frame the page loads, which keeps it from printing, and gives the
 * pages on trusted origins (and only them) the camera, the microphone and a share of the screen.
 */
export function configureSession(ses: Session, trusted: readonly string[]): void {
  ses.setPermissionRequestHandler((_contents, permission, callback, details) => {
    callback(allowsTrustedPermission(permission, details, trusted));
  });
  ses.setPermissionCheckHandler((_contents, permission, requestingOrigin, details) =>
    allowsTrustedCheck(permission, requestingOrigin, details.mediaType, trusted),
  );
  // A share goes to a trusted page only, and is always the first screen: the page has no picker.
  // macOS asks the person for the screen recording permission the first time.
  ses.setDisplayMediaRequestHandler((request, callback) => {
    if (!isTrusted(request.securityOrigin, trusted)) {
      callback({});
      return;
    }
    desktopCapturer
      .getSources({ types: ['screen'] })
      .then((screens) => {
        const screen = screenToShare(request.securityOrigin, screens, trusted);
        callback(screen === null ? {} : { video: screen });
      })
      .catch(() => {
        callback({});
      });
  });
  // A document without `allow-modals` cannot print: Chromium ignores `window.print()` there.
  ses.webRequest.onHeadersReceived((details, callback) => {
    if (details.resourceType !== 'mainFrame' && details.resourceType !== 'subFrame') {
      callback({});
      return;
    }
    callback({ responseHeaders: withSandbox(details.responseHeaders ?? {}) });
  });
}

/**
 * The web page of the Glasshouse page, on a `BrowserPage`: made when the page is first shown, it
 * keeps running while another page of the app is open. What restricted mode adds to `BrowserPage`:
 * - the sandbox header on every document, so the page cannot print;
 * - the refused shortcuts (print, developer tools) and print, each said in the app's window;
 * - the clipboard, kept to the page and put back when it loses the focus;
 * - the window kept out of screenshots while the page is shown, unless the Mac's user default
 *   allows them, or a notice where it cannot be;
 * - the start address, and a page that closed itself shown as stopped, with Reload.
 * Like the link panel's, the page gets no download, no developer tools and no permission prompt;
 * unlike it, it gets no permission at all and keeps Electron's choice of client certificate.
 * The exception is a trusted origin (`glasshouse-trust.ts`): the camera, the microphone and a share
 * of the screen, with the window left capturable while the page is on it.
 */
export class Glasshouse {
  private readonly page: BrowserPage;
  private bounds: unknown = null;
  // The address of a page that closed itself: it shows as stopped until Reload or a new address.
  private closedAt: string | null = null;
  // The start address waits here while the notice about the screenshot shows.
  private pendingStart: string | null = null;
  // An address a deep link asked for before the page was made; it replaces the start address.
  private requested: string | null = null;
  private requestPending = false;
  private readonly trusted: readonly string[];
  private blocked: BlockedAction | null = null;
  private blockedTimer: NodeJS.Timeout | null = null;
  private readonly clipboard = new ClipboardHold(systemClipboard, (error) => {
    console.error('the clipboard could not be put back; it was cleared', error);
  });
  private readonly screen: ScreenGuard;
  private readonly screenshot;
  private readonly watched = new WeakSet<BrowserWindow>();

  constructor(
    private readonly window: () => BrowserWindow | null,
    private readonly env: Readonly<Record<string, string | undefined>>,
    private readonly platform: NodeJS.Platform,
    captureAllowed: boolean,
    packagedTrusted = '',
  ) {
    this.trusted = trustedOrigins(env, packagedTrusted);
    this.screenshot = screenshotModeOf(platform, captureAllowed);
    this.screen = new ScreenGuard(this.screenshot);
    this.page = new BrowserPage(window, {
      partition: GLASSHOUSE_PARTITION,
      userAgent: (base) => glasshouseUserAgent(base, app.getVersion()),
      // Camera, microphone, location, notifications and the rest are refused without a prompt;
      // `configureSession` lets a trusted origin have the camera, the microphone and the screen.
      permissions: new Set(),
      refuseClientCertificates: false,
      configureSession: (ses) => {
        configureSession(ses, this.trusted);
      },
      configurePage: (contents) => {
        this.configurePage(contents);
      },
      // A download is refused; nothing is saved, and the app's window says so.
      onDownload: () => {
        this.refuse('download');
      },
      onChange: () => {
        this.syncScreen();
        this.publish();
      },
      onCrash: () => {
        void this.clipboard.release();
      },
      // A page that closed itself is not made again on its own: one that closes itself as it
      // loads would do so for ever. It shows as stopped, and Reload makes it again.
      onClosed: (address) => {
        void this.clipboard.release();
        this.closedAt = address;
        this.publish();
      },
    });
  }

  state(): GlasshouseState {
    const navigation = this.page.navigation();
    return {
      ...navigation,
      ...(this.closedAt === null ? {} : { address: this.closedAt, problem: { kind: 'crashed' } }),
      noStartAddress: startAddress(this.env) === null,
      screenshot: this.screenshot,
      waiting: this.pendingStart !== null,
      blocked: this.blocked,
    };
  }

  show(rawBounds: unknown): GlasshouseState {
    const window = this.window();
    if (window === null || window.isDestroyed() || !isBounds(rawBounds)) {
      return this.state();
    }
    if (this.closedAt === null && this.page.ensure()) {
      this.start();
    }
    this.page.show(rawBounds);
    this.bounds = rawBounds;
    this.watch(window);
    this.syncScreen();
    return this.state();
  }

  hide(): void {
    this.bounds = null;
    this.page.hide();
    this.screen.hide();
    void this.clipboard.release();
  }

  go(raw: unknown): GoResult {
    const address = typedAddress(raw);
    if (address === null) {
      return 'refused';
    }
    this.pendingStart = null;
    this.reopen();
    this.page.load(address);
    return 'opened';
  }

  step(raw: unknown): void {
    const closedAt = this.closedAt;
    if (closedAt !== null) {
      // Only Reload brings back a page that closed itself, at its address or the start address.
      if (raw === 'reload') {
        this.reopen();
        const address = closedAt === '' ? startAddress(this.env) : closedAt;
        if (address !== null) {
          this.page.load(address);
        }
      }
      return;
    }
    if (raw !== 'continue') {
      this.page.step(raw);
      return;
    }
    const start = this.pendingStart;
    this.pendingStart = null;
    if (start !== null && this.page.isOpen()) {
      this.page.load(start);
    }
  }

  /**
   * A deep link asked for this address. Only an address on a trusted origin opens; the person's
   * window is told, so it can show the page.
   */
  openLink(raw: unknown): GoResult {
    const address = deepLinkAddress(raw, this.trusted);
    if (address === null) {
      return 'refused';
    }
    this.pendingStart = null;
    this.requestPending = true;
    if (this.page.isOpen() || this.closedAt !== null) {
      this.reopen();
      this.page.load(address);
    } else {
      this.requested = address;
    }
    return 'opened';
  }

  /** Tells the app's window that a link asked for a page, when it is loaded to hear. */
  announce(): void {
    const window = this.window();
    if (this.requestPending && window !== null && !window.isDestroyed()) {
      this.requestPending = false;
      window.webContents.send(GLASSHOUSE_REQUESTED_CHANNEL);
    }
  }

  /** A window that was not there when the link came asks once it is up. */
  takeRequest(): boolean {
    const pending = this.requestPending;
    this.requestPending = false;
    return pending;
  }

  /**
   * The window is capturable while the page is on a trusted origin (it may record the screen), and
   * kept out of screenshots on any other, wherever the system can do it.
   */
  private syncScreen(): void {
    const window = this.window();
    if (this.bounds === null || window === null || window.isDestroyed()) {
      return;
    }
    if (isTrusted(this.page.navigation().address, this.trusted)) {
      this.screen.hide();
    } else {
      this.screen.show(window);
    }
  }

  /** Makes a new page for one that closed itself, in the box the page was last shown in. */
  private reopen(): void {
    if (this.closedAt === null) {
      return;
    }
    this.closedAt = null;
    this.page.ensure();
    this.page.show(this.bounds);
  }

  /** A new page opens the start address, or waits with it while the notice about the screenshot shows. */
  private start(): void {
    const start = this.requested ?? startAddress(this.env);
    this.requested = null;
    // A trusted site wants the screen to be captured, so the notice about screenshots is not for it.
    if (start !== null && this.screenshot === 'open' && !isTrusted(start, this.trusted)) {
      // The person reads the notice about the screenshot first; the page asks to go on.
      this.pendingStart = start;
    } else if (start !== null) {
      this.page.load(start);
    }
  }

  /** Restricted mode's listeners on the page: shortcuts, the clipboard and print. */
  private configurePage(contents: WebContents): void {
    contents.on('before-input-event', (event, input) => {
      const action = refusedShortcut(input, this.platform);
      if (action !== null) {
        event.preventDefault();
        this.refuse(action);
      }
    });
    contents.on('input-event', (_event, input) => {
      // The clipboard is read at the first sign of the page (a hover); a click or a key means it has the focus.
      if (isFocusInput(input.type)) {
        this.clipboard.engage();
      } else {
        this.clipboard.take();
      }
    });
    contents.on('console-message', (event) => {
      if (/Ignored call to 'print\(\)'/.test(event.message)) {
        this.refuse('print');
      }
    });
  }

  /** The clipboard goes back at each moment the page may stop having the focus. */
  private watch(window: BrowserWindow): void {
    if (this.watched.has(window)) {
      return;
    }
    this.watched.add(window);
    const release = (): void => {
      void this.clipboard.release();
    };
    // Another app, or another window of the app, has the focus; or the window is going away.
    window.on('blur', release);
    window.on('close', release);
    // A click or a key in the app's own window (the address bar) means the page is not focused.
    window.webContents.on('input-event', (_event, input) => {
      if (isFocusInput(input.type)) {
        release();
      }
    });
  }

  private refuse(action: BlockedAction): void {
    this.blocked = action;
    if (this.blockedTimer !== null) {
      clearTimeout(this.blockedTimer);
    }
    this.blockedTimer = setTimeout(() => {
      this.blocked = null;
      this.blockedTimer = null;
      this.publish();
    }, BLOCKED_NOTICE_MS);
    this.blockedTimer.unref();
    this.publish();
  }

  private publish(): void {
    const window = this.window();
    if (window !== null && !window.isDestroyed()) {
      window.webContents.send(GLASSHOUSE_STATE_CHANNEL, this.state());
    }
  }
}
