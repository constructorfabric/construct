import { app } from 'electron';
import type { BrowserWindow } from 'electron';
import { BrowserPage } from './browser-view';
import { webAddress } from './external';
import {
  DOWNLOAD_NOTICE_MS,
  LINK_PANEL_PARTITION,
  LINK_PANEL_PERMISSIONS,
  LINK_PANEL_STATE_CHANNEL,
  closedLinkPanel,
  outsideAddress,
  panelUserAgent,
  sameOrigin,
} from './link-panel';
import type { LinkPanelState } from './link-panel';
import { chooseAccount, watchPasskeyRequests } from './passkey';

/**
 * The web page of the link panel: the page a link of a chat answer opened, beside the chat. It is
 * the Glasshouse page's browser without restricted mode. It is made when a link opens it and goes,
 * with its history, when the person closes the panel, when the page closes itself and when the
 * window closes. While another page of the app is open it stays, out of sight.
 */
export class LinkPanel {
  private readonly page: BrowserPage;
  private downloadRefused = false;
  private downloadTimer: NodeJS.Timeout | null = null;
  private passkeyWaiting = false;
  // What led the page to where it is, for the address that the system browser is given.
  private opened = '';
  private requestMethod = 'GET';
  private byGet = true;
  private left = false;
  private readonly watched = new WeakSet<BrowserWindow>();

  constructor(private readonly window: () => BrowserWindow | null) {
    this.page = new BrowserPage(window, {
      partition: LINK_PANEL_PARTITION,
      userAgent: (base) => panelUserAgent(base, app.getVersion()),
      permissions: LINK_PANEL_PERMISSIONS,
      // A chat answer links to whatever the model was given: no site signs in as the person's device.
      refuseClientCertificates: true,
      // A download is not saved from the panel; the panel says so and offers the system browser.
      onDownload: () => {
        this.refuseDownload();
      },
      // A passkey on a security key signs in only with an account the person chose; Electron
      // cancels the request when nothing answers it.
      configureSession: (ses) => {
        ses.on('select-webauthn-account', (_event, details, callback) => {
          void chooseAccount(this.window(), details)
            .catch(() => undefined)
            .then(callback);
        });
        // The method of each request of the page itself, which says whether its address opens in
        // another browser: a step that a posted form made answers a GET with an error.
        ses.webRequest.onSendHeaders({ urls: ['http://*/*', 'https://*/*'] }, (details) => {
          if (details.resourceType === 'mainFrame') {
            this.requestMethod = details.method;
            this.left ||= details.method !== 'GET';
          }
        });
      },
      configurePage: (contents) => {
        watchPasskeyRequests(contents, (waiting) => {
          this.setPasskeyWaiting(waiting);
        });
        // A request lives as long as its document: a navigation that starts may still not commit (a
        // download, a refused address, "Stay" on a page with something unsaved), so only a new
        // document ends it.
        contents.on('did-navigate', () => {
          this.setPasskeyWaiting(false);
          this.byGet = this.requestMethod === 'GET';
        });
        // A redirect to another site than the one the person opened is a sign-in, as a rule.
        contents.on('will-redirect', (details) => {
          if (details.isMainFrame && !sameOrigin(details.url, this.opened)) {
            this.left = true;
          }
        });
      },
      onChange: () => {
        this.publish();
      },
      onClosed: () => {
        this.clearDownloadNotice();
        this.passkeyWaiting = false;
        this.forgetTrail();
        this.publish();
      },
    });
  }

  state(): LinkPanelState {
    if (!this.page.isOpen()) {
      return closedLinkPanel;
    }
    const navigation = this.page.navigation();
    return {
      open: true,
      ...navigation,
      downloadRefused: this.downloadRefused,
      passkeyWaiting: this.passkeyWaiting,
      outsideAddress: outsideAddress({
        opened: this.opened,
        current: navigation.address,
        byGet: this.byGet,
        left: this.left,
      }),
    };
  }

  /** Opens a web address in the panel, making its page if the panel was closed. */
  open(raw: unknown): boolean {
    const address = webAddress(raw);
    if (address === null) {
      return false;
    }
    this.forgetTrail();
    this.opened = address;
    this.page.ensure();
    this.page.load(address);
    return true;
  }

  show(rawBounds: unknown): LinkPanelState {
    const window = this.window();
    if (window !== null && !this.watched.has(window)) {
      this.watched.add(window);
      // Nothing of the page runs, or plays, once its window is gone.
      window.on('closed', () => {
        this.close();
      });
    }
    this.page.show(rawBounds);
    return this.state();
  }

  hide(): void {
    this.page.hide();
  }

  step(raw: unknown): void {
    this.page.step(raw);
  }

  close(): void {
    if (!this.page.isOpen()) {
      return;
    }
    this.page.close();
    this.clearDownloadNotice();
    this.passkeyWaiting = false;
    this.forgetTrail();
    this.publish();
  }

  private forgetTrail(): void {
    this.opened = '';
    this.byGet = true;
    this.left = false;
  }

  private setPasskeyWaiting(waiting: boolean): void {
    if (this.passkeyWaiting !== waiting) {
      this.passkeyWaiting = waiting;
      this.publish();
    }
  }

  private refuseDownload(): void {
    this.clearDownloadNotice();
    this.downloadRefused = true;
    this.downloadTimer = setTimeout(() => {
      this.downloadRefused = false;
      this.downloadTimer = null;
      this.publish();
    }, DOWNLOAD_NOTICE_MS);
    this.downloadTimer.unref();
    this.publish();
  }

  private clearDownloadNotice(): void {
    if (this.downloadTimer !== null) {
      clearTimeout(this.downloadTimer);
      this.downloadTimer = null;
    }
    this.downloadRefused = false;
  }

  private publish(): void {
    const window = this.window();
    if (window !== null && !window.isDestroyed()) {
      window.webContents.send(LINK_PANEL_STATE_CHANNEL, this.state());
    }
  }
}
