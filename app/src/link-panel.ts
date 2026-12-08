import type { Bounds, GlasshouseProblem } from './glasshouse';

/**
 * What the link panel and the main process say to each other. The panel shows a web page that a
 * link of a chat answer opened, beside the chat, as an ordinary browser would: none of the
 * Glasshouse page's restrictions apply to it, and it shares nothing with that page.
 */

/** Why the page of the panel is not shown. The reasons are the Glasshouse page's. */
export type LinkPanelProblem = GlasshouseProblem;

export interface LinkPanelState {
  /** `true` while the panel is open beside the chat; a link opens it, Close ends it. */
  readonly open: boolean;
  /** The address the page is on, or the one it is going to. Empty while the panel is closed. */
  readonly address: string;
  readonly loading: boolean;
  readonly canGoBack: boolean;
  readonly canGoForward: boolean;
  readonly problem: LinkPanelProblem | null;
  /** `true` for a moment after the page asked to download a file, which the panel does not save. */
  readonly downloadRefused: boolean;
  /**
   * `true` while the page waits for a passkey or a security key: the window can use only a USB key
   * that asks for no PIN, so the panel says what else it cannot do and offers the system browser.
   */
  readonly passkeyWaiting: boolean;
  /**
   * The address that "Open in system browser" gives the system browser: the page's own address when
   * that opens anywhere, and otherwise the one the person opened (see `outsideAddress`). Empty
   * while the panel is closed.
   */
  readonly outsideAddress: string;
  /**
   * The sites that "Use my Chrome sign-in" would copy the person's Chrome cookies for: the site the
   * panel was opened on, those its sign-in passed through, and the one it is on. Empty while the
   * panel is closed and wherever the copy is not offered (it is, on macOS only).
   */
  readonly signInSites: readonly string[];
  /** How the last copy of Chrome's sign-in went; it stays until the person dismisses it. */
  readonly chromeSignIn: ChromeSignInState;
}

/** Why the sign-in of Chrome could not be copied; the panel has a sentence for each. */
export type ChromeSignInProblem = 'no-chrome' | 'no-cookies' | 'keychain' | 'unreadable' | 'failed';

export type ChromeSignInState =
  | { readonly status: 'idle' }
  | { readonly status: 'working'; readonly sites: readonly string[] }
  | {
      readonly status: 'done';
      /** The sites Chrome had cookies for, and those it had none for. */
      readonly sites: readonly string[];
      readonly missing: readonly string[];
      readonly profile: string;
    }
  | {
      readonly status: 'failed';
      readonly sites: readonly string[];
      readonly problem: ChromeSignInProblem;
    };

export const idleChromeSignIn: ChromeSignInState = { status: 'idle' };

export const closedLinkPanel: LinkPanelState = {
  open: false,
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
};

export interface LinkPanelApi {
  /** Opens a web address in the panel beside the chat; `false` when it is not a web address. */
  readonly openInPanel: (url: string) => Promise<boolean>;
  /** Shows the page in this box. */
  readonly showLinkPanel: (bounds: Bounds) => Promise<LinkPanelState>;
  /** Takes the page off the window, while another page of the app is open; it keeps its place. */
  readonly hideLinkPanel: () => Promise<void>;
  readonly stepLinkPanel: (step: 'back' | 'forward' | 'reload') => Promise<void>;
  /**
   * Copies the person's own Chrome cookies for `signInSites`, and for no other site, into the
   * panel's session, and reloads the page. The window sends the sites it showed, and nothing is
   * copied unless they are the ones the main process names now.
   */
  readonly signInWithChrome: (sites: readonly string[]) => Promise<void>;
  /** Takes the sentence about the last copy off the panel. */
  readonly dismissChromeSignIn: () => Promise<void>;
  /** Closes the panel: the page goes, with its history. */
  readonly closeLinkPanel: () => Promise<void>;
  readonly getLinkPanel: () => Promise<LinkPanelState>;
  /** The listener gets every change of the state; the result stops it. */
  readonly onLinkPanelState: (listener: (state: LinkPanelState) => void) => () => void;
}

export const LINK_PANEL_OPEN_CHANNEL = 'link-panel:open';
export const LINK_PANEL_SHOW_CHANNEL = 'link-panel:show';
export const LINK_PANEL_HIDE_CHANNEL = 'link-panel:hide';
export const LINK_PANEL_STEP_CHANNEL = 'link-panel:step';
export const LINK_PANEL_CLOSE_CHANNEL = 'link-panel:close';
export const LINK_PANEL_GET_CHANNEL = 'link-panel:get';
export const LINK_PANEL_STATE_CHANNEL = 'link-panel:state';
export const LINK_PANEL_CHROME_CHANNEL = 'link-panel:chrome-sign-in';
export const LINK_PANEL_CHROME_DISMISS_CHANNEL = 'link-panel:chrome-dismiss';

/** The session of the panel's page: its own storage, kept on disk, apart from the app's and Glasshouse's. */
export const LINK_PANEL_PARTITION = 'persist:links';

/**
 * What the panel's page may do without a prompt: write to the clipboard, so a page's own Copy
 * button works. Everything else is refused without one, as the panel has no prompt to ask with.
 * Full screen is refused too: the page is drawn in a box of the app's window, which full screen
 * would leave as it is; the system browser shows a video full screen.
 */
export const LINK_PANEL_PERMISSIONS: ReadonlySet<string> = new Set(['clipboard-sanitized-write']);

/** How long the panel says that a download was not saved. */
export const DOWNLOAD_NOTICE_MS = 5000;

/**
 * The User-Agent the panel's page sends: the browser's own, with the Electron token and the app's
 * own (`<name>/<version>`) taken out. Unlike the Glasshouse page's, it never names Construct: a
 * site that opens only in Construct's restricted mode must not open here.
 */
export function panelUserAgent(base: string, version: string): string {
  return base
    .split(' ')
    .filter((token) => !token.startsWith('Electron/') && !token.endsWith(`/${version}`))
    .join(' ');
}

/** What the main process saw lead the panel's page to the address it is on. */
export interface PageTrail {
  /** The address the person opened in the panel, the link they clicked; empty when none is known. */
  readonly opened: string;
  /** The address the page is on. */
  readonly current: string;
  /** `true` when a GET request made the document on `current`, `false` when a posted form did. */
  readonly byGet: boolean;
  /** `true` when, since `opened`, a form was posted or a redirect led to another site: a sign-in. */
  readonly left: boolean;
}

/** The most sites the copy of a sign-in names: the first one, which was opened, and the latest. */
export const MAX_SIGN_IN_SITES = 8;

/** The host of a web address, or `''` when it is not one. */
export function hostOf(address: string): string {
  try {
    const url = new URL(address);
    return url.protocol === 'https:' || url.protocol === 'http:' ? url.hostname : '';
  } catch {
    return '';
  }
}

/**
 * The name under which a host is shown to the person who is asked to copy its sign-in: the widest
 * domain whose cookies come with it (a cookie of `.microsoftonline.com` is sent to
 * `login.microsoftonline.com`), which is the host's last two labels. An address or a bare name
 * stands for itself.
 */
export function signInScope(host: string): string {
  if (host.includes(':') || /^\d+(\.\d+){3}$/.test(host)) {
    return host;
  }
  return host.split('.').slice(-2).join('.');
}

/** The hosts in the order they were visited, each once; a long chain keeps its first and its latest. */
export function signInSites(visited: readonly string[]): string[] {
  const hosts = [...new Set(visited.filter((host) => host !== ''))];
  return hosts.length <= MAX_SIGN_IN_SITES
    ? hosts
    : [hosts[0] ?? '', ...hosts.slice(hosts.length - (MAX_SIGN_IN_SITES - 1))];
}

/** The hosts of a sign-in so far and the page's own, which is last: it is always among them. */
export function sitesOfSignIn(visited: readonly string[], current: string): string[] {
  const own = hostOf(current);
  return signInSites([...visited.filter((host) => host !== own), own]);
}

/** Whether the sites a window says it showed are the ones the main process names now. */
export function sameSites(shown: unknown, now: readonly string[]): boolean {
  return (
    Array.isArray(shown) &&
    shown.length === now.length &&
    shown.every((site, index) => site === now[index])
  );
}

/** Whether two web addresses are on the same site (scheme, host and port). */
export function sameOrigin(a: string, b: string): boolean {
  try {
    return new URL(a).origin === new URL(b).origin;
  } catch {
    return false;
  }
}

/**
 * The address to give the system browser for the page of the panel. The page's own address is the
 * one when it opens anywhere: a document that a GET request made, on the site the person opened, or
 * a page the person went to on another site. Midway through a sign-in it does not: the step that a
 * form posted answers a GET with an error, and a login on another site carries a state that only
 * this window holds. There the address the person opened goes instead, so that the system browser
 * starts the sign-in itself, with the session and the passkeys it has.
 */
export function outsideAddress({ opened, current, byGet, left }: PageTrail): string {
  if (opened === '' || current === opened) {
    return current;
  }
  if (current === '') {
    return opened;
  }
  if (!byGet) {
    return opened;
  }
  return sameOrigin(current, opened) || !left ? current : opened;
}
