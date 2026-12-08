import type { Bounds, GlasshouseProblem, GoResult } from './glasshouse';
import { hasExplicitScheme, typedAddress } from './glasshouse';
import { idleChromeSignIn, LINK_PANEL_PERMISSIONS } from './link-panel';
import type { ChromeSignInState } from './link-panel';

/**
 * What the Browser page and the main process say to each other. The Browser page is the app's own
 * web browser: tabs, an address bar, any site, and sessions that stay between runs. It has none of
 * the Glasshouse page's restrictions, and it shares no storage with that page or with the link panel.
 */

/** One tab of the Browser page. */
export interface WebBrowserTab {
  readonly id: number;
  /** The page's title, else its address; empty for a tab with no page yet. */
  readonly title: string;
}

/** A page the person kept: the address it had, and the title it was kept with. */
export interface Bookmark {
  readonly title: string;
  readonly url: string;
}

/** Where the bookmarks are kept. */
export interface Bookmarks {
  readonly list: () => readonly Bookmark[];
  /** Keeps the page, or forgets it when it is kept already; a text that is not a web address changes nothing. */
  readonly toggle: (address: string, title: string) => void;
}

export interface WebBrowserState {
  /** The tabs, in order. There is always at least one. */
  readonly tabs: readonly WebBrowserTab[];
  /** The id of the tab shown; the rest of the state is this tab's. */
  readonly activeTab: number;
  /** The address the page is on, or the one it is going to. Empty for a tab with no page yet. */
  readonly address: string;
  readonly loading: boolean;
  readonly canGoBack: boolean;
  readonly canGoForward: boolean;
  readonly problem: GlasshouseProblem | null;
  /** `true` for a moment after a page asked to download a file, which the browser does not save. */
  readonly downloadRefused: boolean;
  /**
   * `true` while the page waits for a passkey or a security key: the window can use only a USB key
   * that asks for no PIN, so the page says what else it cannot do and offers the system browser.
   */
  readonly passkeyWaiting: boolean;
  /** The address that "Open in system browser" gives the system browser; see `outsideAddress`. */
  readonly outsideAddress: string;
  /**
   * The sites that "Use my Chrome sign-in" would copy the person's Chrome cookies for: the host the
   * tab was opened on, those its sign-in passed through, and the one it is on. Empty for a tab with
   * no page and wherever the copy is not offered (it is, on macOS only).
   */
  readonly signInSites: readonly string[];
  /** How the last copy of Chrome's sign-in for this tab went; it stays until the person dismisses it. */
  readonly chromeSignIn: ChromeSignInState;
  /** The pages the person kept, oldest first. */
  readonly bookmarks: readonly Bookmark[];
}

export interface WebBrowserApi {
  /** Shows the active tab's page in this box; a tab with no page yet shows nothing there. */
  readonly showBrowser: (bounds: Bounds) => Promise<WebBrowserState>;
  /** Takes the pages off the window; they keep running. */
  readonly hideBrowser: () => Promise<void>;
  /** Opens what the person typed in the active tab: a web address, or else a search. */
  readonly goBrowser: (address: string) => Promise<GoResult>;
  /** Keeps the page of this address under the title it has now, or forgets it when it is kept already. */
  readonly toggleBookmark: (address: string) => Promise<void>;
  /**
   * Opens a web address that something else asked for (a link of a chat answer): in the active tab
   * when it has no page yet, else in a new tab. `false` when it is not a web address.
   */
  readonly openInBrowser: (address: string) => Promise<boolean>;
  readonly stepBrowser: (step: 'back' | 'forward' | 'reload') => Promise<void>;
  /**
   * Copies the person's own Chrome cookies for `signInSites` of the active tab, and for no other
   * site, into the browser's session, and loads the tab again. The window sends the sites it
   * showed, and nothing is copied unless they are the ones the main process names now.
   */
  readonly signInBrowserWithChrome: (sites: readonly string[]) => Promise<void>;
  /** Takes the sentence about the last copy off the active tab. */
  readonly dismissBrowserChromeSignIn: () => Promise<void>;
  /** Adds a tab with no page and shows it. */
  readonly newBrowserTab: () => Promise<void>;
  readonly selectBrowserTab: (id: number) => Promise<void>;
  /** Closes a tab, with its page; the last tab stays, with no page. */
  readonly closeBrowserTab: (id: number) => Promise<void>;
  readonly getBrowser: () => Promise<WebBrowserState>;
  /** The listener is called when an address that the system handed to the app has opened in the browser; the result stops it. */
  readonly onBrowserOpened: (listener: () => void) => () => void;
  /** The listener gets every change of the state; the result stops it. */
  readonly onBrowserState: (listener: (state: WebBrowserState) => void) => () => void;
}

export const WEB_BROWSER_SHOW_CHANNEL = 'web-browser:show';
export const WEB_BROWSER_HIDE_CHANNEL = 'web-browser:hide';
export const WEB_BROWSER_GO_CHANNEL = 'web-browser:go';
export const WEB_BROWSER_OPEN_CHANNEL = 'web-browser:open';
export const WEB_BROWSER_BOOKMARK_CHANNEL = 'web-browser:bookmark';
export const WEB_BROWSER_STEP_CHANNEL = 'web-browser:step';
export const WEB_BROWSER_CHROME_CHANNEL = 'web-browser:chrome-sign-in';
export const WEB_BROWSER_CHROME_DISMISS_CHANNEL = 'web-browser:chrome-dismiss';
export const WEB_BROWSER_NEW_TAB_CHANNEL = 'web-browser:new-tab';
export const WEB_BROWSER_SELECT_TAB_CHANNEL = 'web-browser:select-tab';
export const WEB_BROWSER_CLOSE_TAB_CHANNEL = 'web-browser:close-tab';
export const WEB_BROWSER_GET_CHANNEL = 'web-browser:get';
export const WEB_BROWSER_STATE_CHANNEL = 'web-browser:state';
/** Sent to the window when the system handed the app an address that now opens in the Browser page. */
export const WEB_BROWSER_OPENED_CHANNEL = 'web-browser:opened';

/** The session of the pages: their own storage, kept on disk, apart from the app's, Glasshouse's and the link panel's. */
export const WEB_BROWSER_PARTITION = 'persist:browser';

/**
 * What a page may do without a prompt: the link panel's own set. The Browser page has no prompt to
 * ask with either, so every other permission is refused.
 */
export const WEB_BROWSER_PERMISSIONS: ReadonlySet<string> = LINK_PANEL_PERMISSIONS;

/** The state of a browser that has not been opened: one tab with no page. */
export const blankBrowser: WebBrowserState = {
  tabs: [{ id: 1, title: '' }],
  activeTab: 1,
  address: '',
  loading: false,
  canGoBack: false,
  canGoForward: false,
  problem: null,
  downloadRefused: false,
  passkeyWaiting: false,
  outsideAddress: '',
  signInSites: [],
  chromeSignIn: idleChromeSignIn,
  bookmarks: [],
};

/** The variable of the app's environment that replaces the address the first tab opens; an empty value means no address. */
export const BROWSER_START_VARIABLE = 'CONSTRUCT_BROWSER_URL';

/** The address the first tab opens when the environment says nothing: the Fabric Pass site. */
export const DEFAULT_BROWSER_START_ADDRESS = 'https://pass.cfabric.org/';

/**
 * The address the first tab of the Browser page opens when the app starts: the environment's when
 * it is a web address; none (`null`, a tab with no page) when the variable is set to an empty text;
 * else `DEFAULT_BROWSER_START_ADDRESS`. A value that is set but is not a web address is ignored
 * like an unset one.
 */
export function browserStartAddress(
  env: Readonly<Record<string, string | undefined>>,
  builtIn: string = DEFAULT_BROWSER_START_ADDRESS,
): string | null {
  const fromEnv = env[BROWSER_START_VARIABLE];
  if (fromEnv?.trim() === '') {
    return null;
  }
  return typedAddress(fromEnv) ?? typedAddress(builtIn);
}

/** The search engine a text that is not an address goes to; the text follows, encoded. */
export const SEARCH_ADDRESS = 'https://duckduckgo.com/?q=';

/**
 * The web address that what the person typed opens, or `null` when it opens nothing. A text with a
 * scheme of its own is an address or nothing (`file:`, `javascript:` and `mailto:` are never
 * searched for). One with no scheme is an address when it is one word that has a dot or a port in
 * it (`example.com/docs`, `localhost:3000`), and a search otherwise, as in any browser.
 */
export function browserTarget(raw: unknown): string | null {
  if (typeof raw !== 'string') {
    return null;
  }
  const text = raw.trim();
  if (text === '') {
    return null;
  }
  if (hasExplicitScheme(text)) {
    return typedAddress(text);
  }
  const host = /^[^\s/?#]*/.exec(text)?.[0] ?? '';
  const oneWord = !/\s/.test(text);
  if (oneWord && (host.includes('.') || host.includes(':') || host.toLowerCase() === 'localhost')) {
    return typedAddress(text);
  }
  return typedAddress(`${SEARCH_ADDRESS}${encodeURIComponent(text)}`);
}
