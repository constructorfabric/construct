import { app } from 'electron';
import type { BrowserWindow, Session, WebContents } from 'electron';
import { BrowserPage, isBounds } from './browser-view';
import { copyChromeSignIn } from './chrome-copy';
import type { ChromeReader } from './chrome-session';
import { webAddress } from './external';
import type { GoResult } from './glasshouse';
import {
  DOWNLOAD_NOTICE_MS,
  hostOf,
  idleChromeSignIn,
  outsideAddress,
  panelUserAgent,
  sameOrigin,
  sameSites,
  signInSites,
  sitesOfSignIn,
} from './link-panel';
import type { ChromeSignInState } from './link-panel';
import { chooseAccount, watchPasskeyRequests } from './passkey';
import {
  WEB_BROWSER_PARTITION,
  WEB_BROWSER_PERMISSIONS,
  WEB_BROWSER_STATE_CHANNEL,
  browserTarget,
} from './web-browser';
import type { Bookmarks, WebBrowserState } from './web-browser';

/** The most tabs the browser keeps; a page that asks for more windows is not given them. */
export const maxTabs = 30;
/** A page may open this many windows in this many milliseconds; the rest it asks for are refused. */
export const popupsPerBurst = 5;
export const popupBurstMs = 3000;

/** One tab of the Browser page, and its web page. */
interface Tab {
  readonly id: number;
  readonly page: BrowserPage;
  /** The id of the page's contents, which the session's requests name; set once the page is made. */
  contentsId: number | null;
  passkeyWaiting: boolean;
  // What led the page to where it is, for the address that the system browser is given.
  opened: string;
  requestMethod: string;
  byGet: boolean;
  left: boolean;
  // The hosts the page went through since the address opened it, for the copy of Chrome's sign-in.
  visited: string[];
  chromeSignIn: ChromeSignInState;
  // Counts the addresses opened and the closings of the tab, so that a copy that outlives its page is dropped.
  generation: number;
}

/**
 * The web pages of the Browser page, one per tab, each on a `BrowserPage`: the app's own web
 * browser. A tab has no page until an address is opened in it, and a page keeps running while
 * another tab or another page of the app is open. It is the link panel's browser with an address
 * bar and tabs, and has none of the Glasshouse page's restrictions: any site opens, a page that
 * asks for a new window gets a new tab, and the session (`persist:browser`) stays on disk between
 * runs. Like the link panel's, a page gets no download, no developer tools and no permission prompt,
 * and a site that asks for a client certificate gets none; a passkey is dealt with as the link panel
 * does it.
 */
export class WebBrowser {
  private readonly tabs: Tab[] = [];
  private active: Tab;
  private nextTabId = 1;
  private bounds: unknown = null;
  // When the pages asked for a new window, newest last: a page that never stops asking is stopped.
  private popups: number[] = [];
  private downloadRefused = false;
  private downloadTimer: NodeJS.Timeout | null = null;
  private readonly watched = new WeakSet<BrowserWindow>();
  // The session that every page shares.
  private session: Session | null = null;
  // What the first tab opens when the page is first shown; `null` once it has, or when there is none.
  private start: string | null;

  /**
   * `chrome` reads the person's Chrome cookies for some hosts; without it (anywhere but macOS) the
   * browser offers no copy of Chrome's sign-in. `start` is the address the first tab opens the
   * first time the page is shown, so it is not loaded before the person sees the page; a tab that
   * is added later has no page, and neither has the tab of a person who closed the first.
   */
  constructor(
    private readonly window: () => BrowserWindow | null,
    private readonly bookmarks: Bookmarks,
    private readonly chrome: ChromeReader | null = null,
    start: string | null = null,
  ) {
    this.start = start;
    this.active = this.addTab();
    // Without this, Electron hands the site the first identity of the system's store, unasked.
    app.on('select-client-certificate', (event, contents, _url, _list, callback) => {
      if (contents !== null && this.tabs.some((tab) => tab.page.owns(contents))) {
        event.preventDefault();
        callback();
      }
    });
  }

  state(): WebBrowserState {
    const tab = this.active;
    const navigation = tab.page.navigation();
    return {
      tabs: this.tabs.map((each) => {
        const { title, address } = each.page.navigation();
        return { id: each.id, title: title || address };
      }),
      activeTab: tab.id,
      address: navigation.address,
      loading: navigation.loading,
      canGoBack: navigation.canGoBack,
      canGoForward: navigation.canGoForward,
      problem: navigation.problem,
      downloadRefused: this.downloadRefused,
      passkeyWaiting: tab.passkeyWaiting,
      outsideAddress: this.outside(tab),
      signInSites: this.chrome === null ? [] : sitesOfSignIn(tab.visited, navigation.address),
      chromeSignIn: tab.chromeSignIn,
      bookmarks: this.bookmarks.list(),
    };
  }

  /** The address that "Open in system browser" gives for this tab's page. */
  private outside(tab: Tab): string {
    return outsideAddress({
      opened: tab.opened,
      current: tab.page.navigation().address,
      byGet: tab.byGet,
      left: tab.left,
    });
  }

  show(rawBounds: unknown): WebBrowserState {
    const window = this.window();
    if (window === null || window.isDestroyed() || !isBounds(rawBounds)) {
      return this.state();
    }
    this.bounds = rawBounds;
    this.watch(window);
    this.openStart();
    this.active.page.show(rawBounds);
    return this.state();
  }

  /** Opens the start address in the tab shown, once, unless an address that something else asked for has opened there first. */
  private openStart(): void {
    const address = this.start;
    this.start = null;
    if (address !== null && !this.active.page.isOpen()) {
      this.navigate(this.active, address);
    }
  }

  hide(): void {
    this.bounds = null;
    for (const tab of this.tabs) {
      tab.page.hide();
    }
  }

  /** What the person typed, in the active tab: a web address, or else a search. */
  go(raw: unknown): GoResult {
    const address = browserTarget(raw);
    if (address === null) {
      return 'refused';
    }
    this.navigate(this.active, address);
    return 'opened';
  }

  /** A web address that something else asked for: the active tab if it has no page yet, else a new tab. */
  open(raw: unknown): boolean {
    const address = webAddress(raw);
    if (address === null) {
      return false;
    }
    const inNewTab = this.active.page.isOpen() && this.tabs.length < maxTabs;
    this.navigate(inNewTab ? this.addAndActivate() : this.active, address);
    return true;
  }

  step(raw: unknown): void {
    this.active.page.step(raw);
  }

  /**
   * Copies the person's Chrome cookies for the sites the active tab names into the browser's
   * session, and loads the tab again. Called by the person's click; reads nothing before it and for
   * no other site. The session is the browser's own (`persist:browser`), where the cookies stay.
   */
  async signInWithChrome(shown: unknown): Promise<void> {
    const { chrome, session } = this;
    const tab = this.active;
    if (chrome === null || session === null || !tab.page.isOpen()) {
      return;
    }
    if (tab.chromeSignIn.status === 'working') {
      return;
    }
    const address = tab.page.navigation().address;
    const sites = sitesOfSignIn(tab.visited, address);
    // Only the sites that the person was shown: a host that came into the chain since is not read.
    if (sites.length === 0 || !sameSites(shown, sites)) {
      return;
    }
    const generation = tab.generation;
    this.setChromeSignIn(tab, { status: 'working', sites });
    const outcome = await copyChromeSignIn(
      chrome,
      session,
      sites,
      // The person opened another address in the tab, went on in it, or closed it, while macOS asked.
      () =>
        generation === tab.generation &&
        tab.page.isOpen() &&
        tab.page.navigation().address === address,
    );
    if (outcome === null) {
      // The tab was left by a step inside it; an address, a closing or a new tab has reset it already.
      if (generation === tab.generation) {
        this.setChromeSignIn(tab, idleChromeSignIn);
      }
      return;
    }
    this.setChromeSignIn(tab, outcome);
    if (outcome.status === 'done') {
      // The address that starts the sign-in again, with the cookies now there.
      tab.page.load(this.outside(tab));
    }
  }

  dismissChromeSignIn(): void {
    if (this.active.chromeSignIn.status !== 'working') {
      this.setChromeSignIn(this.active, idleChromeSignIn);
    }
  }

  /**
   * Keeps the page of this address under the title it has now, or forgets it when it is kept
   * already. The title is the page's own, as the main process sees it, not one the window sent.
   */
  toggleBookmark(address: unknown): void {
    if (typeof address !== 'string') {
      return;
    }
    const tab = this.tabs.find((each) => each.page.navigation().address === address);
    this.bookmarks.toggle(address, tab?.page.navigation().title ?? '');
    this.publish();
  }

  newTab(): void {
    if (this.tabs.length < maxTabs) {
      this.addAndActivate();
    }
  }

  selectTab(raw: unknown): void {
    const tab = this.tabs.find((each) => each.id === raw);
    if (tab !== undefined) {
      this.activate(tab);
    }
  }

  closeTab(raw: unknown): void {
    const tab = this.tabs.find((each) => each.id === raw);
    if (tab === undefined) {
      return;
    }
    tab.page.close();
    this.leave(tab);
  }

  /** Every page goes, with its history; one tab with no page stays. The window is gone. */
  closeAll(): void {
    for (const tab of this.tabs) {
      tab.page.close();
    }
    const first = this.tabs[0];
    if (first !== undefined) {
      this.tabs.splice(1);
      this.forget(first);
      this.active = first;
    }
    this.clearDownloadNotice();
    this.publish();
  }

  /** A tab after the others, with a page that is made when an address first opens in it. */
  private addTab(): Tab {
    const tab: Tab = {
      id: this.nextTabId,
      contentsId: null,
      passkeyWaiting: false,
      opened: '',
      requestMethod: 'GET',
      byGet: true,
      left: false,
      visited: [],
      chromeSignIn: idleChromeSignIn,
      generation: 0,
      page: new BrowserPage(this.window, {
        partition: WEB_BROWSER_PARTITION,
        // A site must see an ordinary browser: the User-Agent never names Construct.
        userAgent: (base) => panelUserAgent(base, app.getVersion()),
        permissions: WEB_BROWSER_PERMISSIONS,
        // Refused for every tab at once, in the constructor.
        refuseClientCertificates: false,
        onDownload: () => {
          this.refuseDownload();
        },
        configureSession: (ses) => {
          this.configureSession(ses);
        },
        configurePage: (contents) => {
          this.configurePage(tab, contents);
        },
        onChange: () => {
          this.publish();
        },
        onClosed: () => {
          this.leave(tab);
        },
        onNewWindow: (address) => {
          this.openFromPage(tab, address);
        },
      }),
    };
    this.nextTabId += 1;
    this.tabs.push(tab);
    return tab;
  }

  /**
   * A page asked for a new window: its address opens in a new tab. The tab is shown only when the
   * page that asked is the one shown, so a page in the background cannot pull itself to the
   * front, and a page that asks too often or for too many gets no more.
   */
  private openFromPage(opener: Tab, address: string): void {
    const now = Date.now();
    this.popups = this.popups.filter((at) => now - at < popupBurstMs);
    if (this.tabs.length >= maxTabs || this.popups.length >= popupsPerBurst) {
      return;
    }
    this.popups.push(now);
    const tab = this.addTab();
    if (opener === this.active) {
      this.activate(tab);
    } else {
      this.publish();
    }
    this.navigate(tab, address);
  }

  private addAndActivate(): Tab {
    const tab = this.addTab();
    this.activate(tab);
    return tab;
  }

  /** Opens `address` in the tab, making its page if it has none; the tab shows it if it is the one shown. */
  private navigate(tab: Tab, address: string): void {
    const window = this.window();
    if (window !== null && !window.isDestroyed()) {
      this.watch(window);
    }
    this.forget(tab);
    tab.opened = address;
    this.visit(tab, address);
    tab.page.ensure();
    tab.page.load(address);
    if (tab === this.active && this.bounds !== null) {
      tab.page.show(this.bounds);
    }
  }

  /** Shows this tab's page in the box, in place of the one shown. */
  private activate(tab: Tab): void {
    if (tab !== this.active) {
      this.active.page.hide();
      this.active = tab;
    }
    if (this.bounds !== null) {
      tab.page.show(this.bounds);
    }
    this.publish();
  }

  /**
   * The tab has no page any more (it was closed, or the page closed itself). It goes, and the
   * tab before it, or else the one after, is shown in its place; the last one stays with no page.
   */
  private leave(tab: Tab): void {
    this.forget(tab);
    if (this.tabs.length === 1) {
      this.publish();
      return;
    }
    const index = this.tabs.indexOf(tab);
    this.tabs.splice(index, 1);
    const next = this.tabs[index - 1] ?? this.tabs[0];
    if (tab === this.active && next !== undefined) {
      this.activate(next);
    } else {
      this.publish();
    }
  }

  /** What led a page to where it is is gone with the page. */
  private forget(tab: Tab): void {
    tab.passkeyWaiting = false;
    tab.opened = '';
    tab.requestMethod = 'GET';
    tab.byGet = true;
    tab.left = false;
    tab.visited = [];
    tab.chromeSignIn = idleChromeSignIn;
    tab.generation += 1;
  }

  /** Notes the host of an address the tab's page was at or went through. */
  private visit(tab: Tab, address: string): void {
    tab.visited = signInSites([...tab.visited, hostOf(address)]);
  }

  private setChromeSignIn(tab: Tab, state: ChromeSignInState): void {
    tab.chromeSignIn = state;
    this.publish();
  }

  private configureSession(ses: Session): void {
    this.session = ses;
    // A passkey on a security key signs in only with an account the person chose; Electron
    // cancels the request when nothing answers it.
    ses.on('select-webauthn-account', (_event, details, callback) => {
      void chooseAccount(this.window(), details)
        .catch(() => undefined)
        .then(callback);
    });
    // The method of each request of a page itself, which says whether its address opens in
    // another browser: a step that a posted form made answers a GET with an error.
    ses.webRequest.onSendHeaders({ urls: ['http://*/*', 'https://*/*'] }, (details) => {
      if (details.resourceType !== 'mainFrame') {
        return;
      }
      const tab = this.tabs.find((each) => each.contentsId === details.webContentsId);
      if (tab !== undefined) {
        tab.requestMethod = details.method;
        tab.left ||= details.method !== 'GET';
        this.visit(tab, details.url);
      }
    });
  }

  private configurePage(tab: Tab, contents: WebContents): void {
    tab.contentsId = contents.id;
    watchPasskeyRequests(contents, (waiting) => {
      this.setPasskeyWaiting(tab, waiting);
    });
    // A request lives as long as its document: a navigation that starts may still not commit (a
    // download, a refused address, "Stay" on a page with something unsaved), so only a new
    // document ends it.
    contents.on('did-navigate', () => {
      this.setPasskeyWaiting(tab, false);
      tab.byGet = tab.requestMethod === 'GET';
      this.visit(tab, contents.getURL());
    });
    // A redirect to another site than the one the person opened is a sign-in, as a rule.
    contents.on('will-redirect', (details) => {
      if (details.isMainFrame && !sameOrigin(details.url, tab.opened)) {
        tab.left = true;
      }
    });
  }

  /** Nothing of a page runs, or plays, once its window is gone. */
  private watch(window: BrowserWindow): void {
    if (this.watched.has(window)) {
      return;
    }
    this.watched.add(window);
    window.on('closed', () => {
      this.bounds = null;
      this.closeAll();
    });
  }

  private setPasskeyWaiting(tab: Tab, waiting: boolean): void {
    if (tab.passkeyWaiting !== waiting) {
      tab.passkeyWaiting = waiting;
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
      window.webContents.send(WEB_BROWSER_STATE_CHANNEL, this.state());
    }
  }
}
