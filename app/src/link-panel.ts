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
}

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
};

export interface LinkPanelApi {
  /** Opens a web address in the panel beside the chat; `false` when it is not a web address. */
  readonly openInPanel: (url: string) => Promise<boolean>;
  /** Shows the page in this box. */
  readonly showLinkPanel: (bounds: Bounds) => Promise<LinkPanelState>;
  /** Takes the page off the window, while another page of the app is open; it keeps its place. */
  readonly hideLinkPanel: () => Promise<void>;
  readonly stepLinkPanel: (step: 'back' | 'forward' | 'reload') => Promise<void>;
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
