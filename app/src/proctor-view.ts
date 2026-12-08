import path from 'node:path';
import { registerProctorNative } from './proctor-native';
import { app } from 'electron';
import type { BrowserWindow, WebContents } from 'electron';
import { BrowserPage, isBounds } from './browser-view';
import { deepLinkProctor } from './deep-link';
import { ClipboardHold } from './glasshouse';
import { isTrusted, trustedOrigins } from './glasshouse-trust';
import { configureSession, systemClipboard } from './glasshouse-view';
import {
  BLOCKED_NOTICE_MS,
  ScreenGuard,
  isFocusInput,
  refusedShortcut,
  screenshotModeOf,
  glasshouseUserAgent,
} from './glasshouse';
import type { BlockedAction, GoResult } from './glasshouse';
import { PROCTOR_PARTITION, PROCTOR_REQUESTED_CHANNEL, PROCTOR_STATE_CHANNEL } from './proctor';
import type { ProctorState } from './proctor';

/**
 * The web page of the Proctor page, on a `BrowserPage`: a regular browser page, like Glasshouse's,
 * reached from its own entry in the side menu instead of Glasshouse's. Camera, microphone and a
 * share of the screen go only to a trusted origin (`glasshouse-trust.ts`), the same allowlist
 * Glasshouse uses; any other address gets none, print or developer tools. A link
 * (`construct://proctor?url=<address>`) is the only way to start an exam.
 */
export class ProctorView {
  private readonly page: BrowserPage;
  private bounds: unknown = null;
  private closedAt: string | null = null;
  private nativeContents: WebContents | null = null;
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
    env: Readonly<Record<string, string | undefined>>,
    private readonly platform: NodeJS.Platform,
    captureAllowed: boolean,
    packagedTrusted = '',
  ) {
    this.trusted = trustedOrigins(env, packagedTrusted);
    this.screenshot = screenshotModeOf(platform, captureAllowed);
    this.screen = new ScreenGuard(this.screenshot);
    this.page = new BrowserPage(window, {
      partition: PROCTOR_PARTITION,
      preload: path.join(__dirname, 'proctor-page-preload.cjs'),
      userAgent: (base) => glasshouseUserAgent(base, app.getVersion()),
      permissions: new Set(),
      refuseClientCertificates: false,
      configureSession: (ses) => {
        configureSession(ses, this.trusted);
      },
      configurePage: (contents) => {
        this.configurePage(contents);
      },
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
      onClosed: (address) => {
        void this.clipboard.release();
        this.closedAt = address;
        this.publish();
      },
    });
    registerProctorNative(() => this.nativeContents, this.window);
  }

  state(): ProctorState {
    const navigation = this.page.navigation();
    return {
      address: navigation.address,
      loading: navigation.loading,
      problem: navigation.problem,
      ...(this.closedAt === null ? {} : { address: this.closedAt, problem: { kind: 'crashed' } }),
      screenshot: this.screenshot,
      blocked: this.blocked,
    };
  }

  show(rawBounds: unknown): ProctorState {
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

  step(raw: unknown): void {
    if (raw !== 'reload') return;
    if (this.closedAt !== null) {
      const address = this.closedAt;
      this.reopen();
      if (address !== '') this.page.load(address);
    } else {
      this.page.step('reload');
    }
  }

  /** A link asked for this address. Only an address on a trusted origin opens. */
  openLink(raw: unknown): GoResult {
    const address = deepLinkProctor(raw, this.trusted);
    if (address === null) {
      return 'refused';
    }
    this.requestPending = true;
    if (this.page.isOpen() || this.closedAt !== null) {
      this.reopen();
      this.page.load(address);
    } else {
      this.requested = address;
    }
    return 'opened';
  }

  announce(): void {
    const window = this.window();
    if (this.requestPending && window !== null && !window.isDestroyed()) {
      this.requestPending = false;
      window.webContents.send(PROCTOR_REQUESTED_CHANNEL);
    }
  }

  takeRequest(): boolean {
    const pending = this.requestPending;
    this.requestPending = false;
    return pending;
  }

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

  private reopen(): void {
    if (this.closedAt === null) {
      return;
    }
    this.closedAt = null;
    this.page.ensure();
    this.page.show(this.bounds);
  }

  private start(): void {
    const start = this.requested;
    this.requested = null;
    if (start !== null) this.page.load(start);
  }

  private configurePage(contents: WebContents): void {
    this.nativeContents = contents;
    contents.on('before-input-event', (event, input) => {
      const action = refusedShortcut(input, this.platform);
      if (action !== null) {
        event.preventDefault();
        this.refuse(action);
      }
    });
    contents.on('input-event', (_event, input) => {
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

  private watch(window: BrowserWindow): void {
    if (this.watched.has(window)) {
      return;
    }
    this.watched.add(window);
    const release = (): void => {
      void this.clipboard.release();
    };
    window.on('blur', release);
    window.on('close', release);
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
      window.webContents.send(PROCTOR_STATE_CHANNEL, this.state());
    }
  }
}
