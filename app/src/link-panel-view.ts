import { app } from 'electron';
import type { BrowserWindow, Session } from 'electron';
import { BrowserPage } from './browser-view';
import type { ChromeReader } from './chrome-session';
import { webAddress } from './external';
import {
  DOWNLOAD_NOTICE_MS,
  LINK_PANEL_PARTITION,
  LINK_PANEL_PERMISSIONS,
  LINK_PANEL_STATE_CHANNEL,
  closedLinkPanel,
  hostOf,
  idleChromeSignIn,
  outsideAddress,
  panelUserAgent,
  sameOrigin,
  signInSites,
} from './link-panel';
import type { ChromeSignInState, LinkPanelState } from './link-panel';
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
  // The hosts the page went through since the link opened it, for the copy of Chrome's sign-in.
  private visited: string[] = [];
  private session: Session | null = null;
  private chromeSignIn: ChromeSignInState = idleChromeSignIn;
  // Counts the links and closings, so that a copy that outlives its page is dropped.
  private generation = 0;
  // `true` while macOS or the reading is at work, even for a page that is gone: one question at a time.
  private reading = false;
  private readonly watched = new WeakSet<BrowserWindow>();

  /**
   * `chrome` reads the person's Chrome cookies for some hosts; without it (anywhere but macOS) the
   * panel offers no copy of Chrome's sign-in.
   */
  constructor(
    private readonly window: () => BrowserWindow | null,
    private readonly chrome: ChromeReader | null = null,
  ) {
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
        this.session = ses;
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
            this.visit(details.url);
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
          this.visit(contents.getURL());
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
      signInSites: this.chrome === null ? [] : this.sites(navigation.address),
      chromeSignIn: this.chromeSignIn,
    };
  }

  /** The hosts of the sign-in so far, the page's own last: it is always among them. */
  private sites(current: string): string[] {
    const own = hostOf(current);
    return signInSites([...this.visited.filter((host) => host !== own), own]);
  }

  /** Notes the host of an address the page was at or went through. */
  private visit(address: string): void {
    this.visited = signInSites([...this.visited, hostOf(address)]);
  }

  /** Opens a web address in the panel, making its page if the panel was closed. */
  open(raw: unknown): boolean {
    const address = webAddress(raw);
    if (address === null) {
      return false;
    }
    this.forgetTrail();
    this.opened = address;
    this.visit(address);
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

  /**
   * Copies the person's Chrome cookies for the sites the panel names into its session, and loads the
   * page again. Called by the person's click; reads nothing before it and for no other site.
   */
  async signInWithChrome(): Promise<void> {
    const { chrome, session } = this;
    if (chrome === null || session === null || !this.page.isOpen()) {
      return;
    }
    if (this.reading) {
      return;
    }
    const sites = this.sites(this.page.navigation().address);
    if (sites.length === 0) {
      return;
    }
    const generation = this.generation;
    this.setChromeSignIn({ status: 'working', sites });
    this.reading = true;
    let result: Awaited<ReturnType<ChromeReader>>;
    try {
      result = await chrome(sites);
    } catch {
      result = { ok: false, problem: 'failed' };
    } finally {
      this.reading = false;
    }
    // The person went on to another link, or closed the panel, while macOS asked.
    if (generation !== this.generation || !this.page.isOpen()) {
      return;
    }
    if (!result.ok) {
      this.setChromeSignIn({ status: 'failed', sites, problem: result.problem });
      return;
    }
    let copied = 0;
    for (const cookie of result.cookies) {
      // The person went on to another link while the cookies were being set: the rest are not.
      if (generation !== this.generation) {
        return;
      }
      try {
        await session.cookies.set(cookie);
        copied += 1;
      } catch {
        // A cookie the session refuses (a name it does not allow) is left out; the rest go on.
      }
    }
    if (generation !== this.generation || !this.page.isOpen()) {
      return;
    }
    if (copied === 0) {
      this.setChromeSignIn({ status: 'failed', sites, problem: 'failed' });
      return;
    }
    await session.cookies.flushStore().catch(() => undefined);
    this.setChromeSignIn({
      status: 'done',
      sites: result.found,
      missing: result.missing,
      profile: result.profile,
    });
    // The address that starts the sign-in again, with the cookies now there.
    this.page.load(this.state().outsideAddress);
  }

  dismissChromeSignIn(): void {
    if (this.chromeSignIn.status !== 'working') {
      this.setChromeSignIn(idleChromeSignIn);
    }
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

  private setChromeSignIn(state: ChromeSignInState): void {
    this.chromeSignIn = state;
    this.publish();
  }

  private forgetTrail(): void {
    this.generation += 1;
    this.chromeSignIn = idleChromeSignIn;
    this.visited = [];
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
