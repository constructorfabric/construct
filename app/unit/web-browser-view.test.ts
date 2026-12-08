import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { ChromeCookiesResult, ChromeReader } from '../src/chrome-session';
import { made, standInEvent, standInWindow } from './electron-stand-in';
import type { Bookmark, Bookmarks } from '../src/web-browser';

vi.mock('electron', async () => (await import('./electron-stand-in')).electron);

const { WebBrowser, maxTabs, popupBurstMs, popupsPerBurst } =
  await import('../src/web-browser-view');
const { WEB_BROWSER_STATE_CHANNEL, blankBrowser } = await import('../src/web-browser');
const { PASSKEY_ASKED, PASSKEY_BINDING, PASSKEY_SETTLED } = await import('../src/passkey');

const bounds = { x: 10, y: 20, width: 100, height: 50 };

/** Bookmarks kept in memory: the page that was kept, and what the file would hold. */
function memoryBookmarks(): Bookmarks {
  let kept: Bookmark[] = [];
  return {
    list: () => kept,
    toggle: (url, title) => {
      kept = kept.some((each) => each.url === url)
        ? kept.filter((each) => each.url !== url)
        : [...kept, { title, url }];
    },
  };
}

function browser() {
  const stand = standInWindow(WEB_BROWSER_STATE_CHANNEL);
  const webBrowser = new WebBrowser(() => stand.window as never, memoryBookmarks());
  return { webBrowser, ...stand };
}

/** The browser shown in `bounds`, with a page at `address` in its first tab. */
function opened(address = 'https://example.com/') {
  const stand = browser();
  stand.webBrowser.show(bounds);
  stand.webBrowser.go(address);
  const view = made.views.at(-1);
  if (view === undefined) {
    throw new Error('no page was made');
  }
  return { ...stand, view, contents: view.webContents };
}

const session = () => {
  const ses = made.sessions.get('persist:browser');
  if (ses === undefined) {
    throw new Error('the browser made no session');
  }
  return ses;
};

describe('the Browser page', () => {
  beforeEach(() => {
    made.reset();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('starts with one tab and no page, and shows nothing in its box until an address opens', () => {
    const { webBrowser, children } = browser();
    expect(webBrowser.state()).toEqual(blankBrowser);
    expect(webBrowser.show(bounds)).toEqual(blankBrowser);
    expect(made.views).toHaveLength(0);
    expect(children).toHaveLength(0);
  });

  it('opens an address that was typed in the active tab, with https when it has no scheme', () => {
    const { webBrowser, children } = browser();
    webBrowser.show(bounds);
    expect(webBrowser.go('example.com/docs')).toBe('opened');
    expect(made.views).toHaveLength(1);
    expect(made.views[0]?.webContents.loaded).toEqual(['https://example.com/docs']);
    // The box was given before the page was made: the page takes it at once.
    expect(children).toEqual([made.views[0]]);
    expect(made.views[0]?.bounds).toEqual(bounds);
    expect(made.views[0]?.visible.at(-1)).toBe(true);
    expect(webBrowser.state()).toMatchObject({ address: 'https://example.com/docs' });
  });

  it('refuses what is not a web address, and makes no page for it', () => {
    const { webBrowser } = browser();
    for (const address of [
      'file:///etc/hosts',
      'javascript:alert(1)',
      'mailto:a@example.com',
      '',
      42,
    ]) {
      expect(webBrowser.go(address), String(address)).toBe('refused');
    }
    for (const address of ['file:///etc/hosts', 'javascript:alert(1)', 'example.com', 42]) {
      expect(webBrowser.open(address), String(address)).toBe(false);
    }
    expect(made.views).toHaveLength(0);
    expect(webBrowser.state().tabs).toHaveLength(1);
  });

  it('opens a link in the active tab while it has no page, and in a new tab after that', () => {
    const { webBrowser, children } = browser();
    webBrowser.show(bounds);
    expect(webBrowser.open('https://example.com/a')).toBe(true);
    expect(webBrowser.state().tabs).toHaveLength(1);
    expect(webBrowser.open('https://example.com/b')).toBe(true);
    const state = webBrowser.state();
    expect(state.tabs).toHaveLength(2);
    expect(state.activeTab).toBe(state.tabs[1]?.id);
    expect(state.address).toBe('https://example.com/b');
    const [first, second] = made.views;
    expect(first?.webContents.loaded).toEqual(['https://example.com/a']);
    expect(second?.webContents.loaded).toEqual(['https://example.com/b']);
    // Only the tab shown is visible, in the box.
    expect(children).toEqual([first, second]);
    expect(first?.visible.at(-1)).toBe(false);
    expect(second?.visible.at(-1)).toBe(true);
    expect(second?.bounds).toEqual(bounds);
  });

  it('opens a link while the browser is not shown, and shows the page when it is', () => {
    const { webBrowser, children } = browser();
    webBrowser.open('https://example.com/a');
    expect(made.views).toHaveLength(1);
    expect(made.views[0]?.webContents.loaded).toEqual(['https://example.com/a']);
    expect(children).toHaveLength(0);
    expect(webBrowser.show(bounds)).toMatchObject({ address: 'https://example.com/a' });
    expect(children).toEqual([made.views[0]]);
  });

  it('opens a typed address in the tab that is shown, which keeps the other tabs', () => {
    const { webBrowser } = browser();
    webBrowser.show(bounds);
    webBrowser.open('https://example.com/a');
    webBrowser.open('https://example.com/b');
    webBrowser.go('https://example.com/typed');
    expect(made.views).toHaveLength(2);
    expect(made.views[0]?.webContents.loaded).toEqual(['https://example.com/a']);
    expect(made.views[1]?.webContents.loaded).toEqual([
      'https://example.com/b',
      'https://example.com/typed',
    ]);
  });

  it('opens a window a page asks for in a new tab, shown at once, and only at a web address', () => {
    const { webBrowser, contents } = opened('https://example.com/');
    for (const url of ['file:///etc/hosts', 'about:blank', 'mailto:someone@example.com']) {
      expect(contents.windowOpen?.({ url })).toEqual({ action: 'deny' });
    }
    expect(webBrowser.state().tabs).toHaveLength(1);
    expect(contents.windowOpen?.({ url: 'https://example.com/popup' })).toEqual({ action: 'deny' });
    const state = webBrowser.state();
    expect(state.tabs).toHaveLength(2);
    expect(state.address).toBe('https://example.com/popup');
    expect(made.views[1]?.visible.at(-1)).toBe(true);
    expect(made.views[0]?.visible.at(-1)).toBe(false);
  });

  it('opens a window that a page in the background asks for in the background', () => {
    const { webBrowser } = opened('https://example.com/a');
    webBrowser.open('https://example.com/b');
    const [first, second] = webBrowser.state().tabs;
    // The first tab is in the background now; its page asks for a window.
    made.views[0]?.webContents.windowOpen?.({ url: 'https://example.com/popup' });
    const state = webBrowser.state();
    expect(state.tabs).toHaveLength(3);
    expect(state.activeTab).toBe(second?.id);
    expect(made.views[2]?.webContents.loaded).toEqual(['https://example.com/popup']);
    expect(made.views[2]?.visible.at(-1)).not.toBe(true);
    expect(state.tabs[0]?.id).toBe(first?.id);
  });

  it('stops a page that asks for window after window, and keeps at most so many tabs', () => {
    vi.useFakeTimers();
    const { webBrowser, contents } = opened('https://example.com/');
    const ask = () => contents.windowOpen?.({ url: 'https://example.com/popup' });
    for (let index = 0; index < 20; index += 1) {
      ask();
    }
    // A burst gets a few windows, the rest are refused.
    expect(webBrowser.state().tabs).toHaveLength(1 + popupsPerBurst);
    // Time passes, and the page may ask again; the browser still stops at its most tabs.
    for (let round = 0; round < 20; round += 1) {
      vi.advanceTimersByTime(popupBurstMs + 1);
      for (let index = 0; index < popupsPerBurst + 1; index += 1) {
        ask();
      }
    }
    expect(webBrowser.state().tabs).toHaveLength(maxTabs);
    // A link and a new tab ask for no more than that either: the link opens in the tab shown.
    webBrowser.newTab();
    expect(webBrowser.state().tabs).toHaveLength(maxTabs);
    expect(webBrowser.open('https://example.com/link')).toBe(true);
    expect(webBrowser.state().tabs).toHaveLength(maxTabs);
    expect(webBrowser.state().address).toBe('https://example.com/link');
  });

  it('adds a tab with no page, selects tabs, and keeps each tab’s page running', () => {
    const { webBrowser, children } = opened('https://example.com/');
    webBrowser.newTab();
    let state = webBrowser.state();
    expect(state.tabs).toHaveLength(2);
    expect(state).toMatchObject({ address: '', activeTab: state.tabs[1]?.id });
    expect(made.views).toHaveLength(1);
    expect(made.views[0]?.visible.at(-1)).toBe(false);
    expect(children).toEqual([made.views[0]]);

    webBrowser.selectTab(state.tabs[0]?.id);
    state = webBrowser.state();
    expect(state.address).toBe('https://example.com/');
    expect(made.views[0]?.visible.at(-1)).toBe(true);
    // A tab that is not there changes nothing.
    webBrowser.selectTab(99);
    expect(webBrowser.state().activeTab).toBe(state.activeTab);
  });

  it('closes a tab with its page, and shows the tab before it', () => {
    const { webBrowser } = opened('https://example.com/a');
    webBrowser.open('https://example.com/b');
    const [first, second] = webBrowser.state().tabs;
    webBrowser.closeTab(second?.id);
    expect(made.views[1]?.webContents.closed).toBe(true);
    expect(made.views[0]?.webContents.closed).toBe(false);
    expect(webBrowser.state()).toMatchObject({
      tabs: [{ id: first?.id }],
      activeTab: first?.id,
      address: 'https://example.com/a',
    });
    expect(made.views[0]?.visible.at(-1)).toBe(true);
  });

  it('keeps the last tab when it is closed, with no page, and a new address makes a new page', () => {
    const { webBrowser, children, sent } = opened('https://example.com/a');
    const [only] = webBrowser.state().tabs;
    webBrowser.closeTab(only?.id);
    expect(made.views[0]?.webContents.closed).toBe(true);
    expect(children).toHaveLength(0);
    expect(webBrowser.state()).toMatchObject({ tabs: [{ id: only?.id, title: '' }], address: '' });
    expect(sent.at(-1)).toMatchObject({ address: '' });
    webBrowser.go('https://example.com/again');
    expect(made.views).toHaveLength(2);
    expect(children).toEqual([made.views[1]]);
  });

  it('drops a tab whose page closed itself, and leaves the last one with no page', () => {
    const { webBrowser, contents } = opened('https://example.com/a');
    webBrowser.open('https://example.com/b');
    made.views[1]?.webContents.fire('destroyed');
    expect(webBrowser.state()).toMatchObject({ address: 'https://example.com/a' });
    expect(webBrowser.state().tabs).toHaveLength(1);
    contents.fire('destroyed');
    expect(webBrowser.state()).toMatchObject({ address: '', tabs: [{ title: '' }] });
  });

  it('closes every page with the window, and starts again with one tab', () => {
    const { webBrowser, close } = opened('https://example.com/a');
    webBrowser.open('https://example.com/b');
    close();
    expect(made.views.map((view) => view.webContents.closed)).toEqual([true, true]);
    expect(webBrowser.state().address).toBe('');
    expect(webBrowser.state().tabs).toHaveLength(1);
  });

  it('closes the pages of links that opened before the browser was ever shown', () => {
    const stand = browser();
    stand.webBrowser.open('https://example.com/a');
    stand.close();
    expect(made.views[0]?.webContents.closed).toBe(true);
  });

  it('moves the page of the tab that is shown: Back, Forward and Reload', () => {
    const { webBrowser, contents } = opened('https://example.com/a');
    webBrowser.step('back');
    webBrowser.step('forward');
    expect(contents.navigationHistory).toMatchObject({ back: 1, forward: 1 });
    // A tab with no page has nothing to move.
    webBrowser.newTab();
    expect(() => {
      webBrowser.step('back');
      webBrowser.step('reload');
    }).not.toThrow();
    expect(contents.navigationHistory).toMatchObject({ back: 1, forward: 1 });
  });

  it('says why a page cannot open, and Reload asks for it again', () => {
    const { webBrowser, contents, view } = opened('https://example.com/');
    contents.fire('did-fail-load', standInEvent(), -105, '', 'https://example.com/gone', true);
    expect(webBrowser.state().problem).toEqual({ kind: 'not-found' });
    expect(view.visible.at(-1)).toBe(false);
    webBrowser.step('reload');
    expect(contents.loaded.at(-1)).toBe('https://example.com/gone');
    expect(webBrowser.state().problem).toBeNull();
  });

  it('keeps every page on web addresses: a navigation or a redirect elsewhere is stopped', () => {
    const { contents } = opened();
    for (const name of ['will-navigate', 'will-redirect']) {
      for (const url of ['mailto:someone@example.com', 'file:///etc/hosts']) {
        const [event] = contents.fire(name, standInEvent({ url }));
        expect(event, `${name} ${url}`).toMatchObject({ defaultPrevented: true });
      }
    }
  });

  it('searches for what is typed when it is not an address', () => {
    const { webBrowser } = browser();
    expect(webBrowser.go('how to bake bread')).toBe('opened');
    expect(made.views[0]?.webContents.loaded).toEqual([
      'https://duckduckgo.com/?q=how%20to%20bake%20bread',
    ]);
  });

  it('keeps a page under the title it has, forgets it, and says which are kept', () => {
    const { webBrowser, sent, contents } = opened('https://example.com/a');
    contents.navigate('https://example.com/a');
    contents.title = 'A page';
    expect(webBrowser.state().bookmarks).toEqual([]);
    webBrowser.toggleBookmark('https://example.com/a');
    expect(webBrowser.state().bookmarks).toEqual([
      { title: 'A page', url: 'https://example.com/a' },
    ]);
    expect(sent.at(-1)).toMatchObject({ bookmarks: [{ url: 'https://example.com/a' }] });
    webBrowser.toggleBookmark('https://example.com/a');
    expect(webBrowser.state().bookmarks).toEqual([]);
    // What is not a text asks for nothing; an address no tab is on has no title yet.
    webBrowser.toggleBookmark(42);
    webBrowser.toggleBookmark('https://example.com/b');
    expect(webBrowser.state().bookmarks).toEqual([{ title: '', url: 'https://example.com/b' }]);
  });

  describe('its start address', () => {
    const start = 'https://start.example/';
    /** A browser whose first tab opens `start` when the page is first shown. */
    function starting() {
      const stand = standInWindow(WEB_BROWSER_STATE_CHANNEL);
      const webBrowser = new WebBrowser(
        () => stand.window as never,
        memoryBookmarks(),
        null,
        start,
      );
      return { webBrowser, ...stand };
    }

    it('opens in the first tab when the page is first shown, and not before', () => {
      const { webBrowser, children } = starting();
      expect(made.views).toHaveLength(0);
      expect(webBrowser.state()).toEqual(blankBrowser);
      // A box that is not one shows nothing, and keeps the address for the box that is.
      webBrowser.show('nonsense');
      expect(made.views).toHaveLength(0);
      expect(webBrowser.show(bounds)).toMatchObject({ address: start });
      expect(made.views).toHaveLength(1);
      expect(made.views[0]?.webContents.loaded).toEqual([start]);
      expect(children).toEqual([made.views[0]]);
      expect(made.views[0]?.visible.at(-1)).toBe(true);
    });

    it('opens once: the page shown again, or the first tab closed, leaves no page of it', () => {
      const { webBrowser } = starting();
      webBrowser.show(bounds);
      webBrowser.hide();
      webBrowser.show(bounds);
      expect(made.views).toHaveLength(1);
      expect(made.views[0]?.webContents.loaded).toEqual([start]);

      const id = webBrowser.state().activeTab;
      webBrowser.closeTab(id);
      // The last tab stays, with no page, and showing the page again does not open the address.
      expect(webBrowser.state().tabs).toHaveLength(1);
      expect(webBrowser.state().address).toBe('');
      webBrowser.hide();
      webBrowser.show(bounds);
      expect(webBrowser.state().address).toBe('');
    });

    it('is not in a tab that is added, which is blank', () => {
      const { webBrowser } = starting();
      webBrowser.show(bounds);
      webBrowser.newTab();
      const state = webBrowser.state();
      expect(state.tabs).toHaveLength(2);
      expect(state.address).toBe('');
      expect(made.views).toHaveLength(1);
    });

    it('gives the first tab to a link that was handed over before, and opens nothing of its own', () => {
      const { webBrowser } = starting();
      webBrowser.open('https://example.com/handed');
      webBrowser.show(bounds);
      expect(webBrowser.state().tabs).toHaveLength(1);
      expect(webBrowser.state().address).toBe('https://example.com/handed');
      expect(made.views).toHaveLength(1);
      expect(made.views[0]?.webContents.loaded).toEqual(['https://example.com/handed']);
    });

    it('lets a link that is handed over after it open in a tab of its own', () => {
      const { webBrowser } = starting();
      webBrowser.show(bounds);
      webBrowser.open('https://example.com/handed');
      expect(webBrowser.state().tabs).toHaveLength(2);
      expect(made.views.map((view) => view.webContents.loaded)).toEqual([
        [start],
        ['https://example.com/handed'],
      ]);
    });
  });

  describe('its session', () => {
    it('is the browser’s own, kept on disk, and shared by every tab', () => {
      const { webBrowser } = opened();
      webBrowser.open('https://example.com/second');
      expect([...made.sessions.keys()]).toEqual(['persist:browser']);
    });

    it('sends the User-Agent of a browser that names neither Electron nor the app', () => {
      opened();
      expect(session().userAgent).toBe('Mozilla/5.0 Chrome/1.0');
    });

    it('lets a page write to the clipboard, and refuses every other permission without a prompt', () => {
      opened();
      const ses = session();
      expect(ses.ask('clipboard-sanitized-write')).toBe(true);
      for (const permission of [
        'clipboard-read',
        'fullscreen',
        'media',
        'geolocation',
        'notifications',
      ]) {
        expect(ses.ask(permission), permission).toBe(false);
        expect(ses.permissionCheck?.(null, permission), permission).toBe(false);
      }
      expect(ses.devicePermission?.()).toBe(false);
    });

    it('runs a page with no preload, no Node, a sandbox and no developer tools', () => {
      const { view } = opened();
      expect(view.options).toMatchObject({
        webPreferences: {
          contextIsolation: true,
          nodeIntegration: false,
          sandbox: true,
          devTools: false,
        },
      });
      expect(view.options).not.toHaveProperty('webPreferences.preload');
    });

    it('gives a site that asks for a client certificate none, in any tab, and leaves other pages alone', () => {
      const { webBrowser, contents } = opened();
      webBrowser.open('https://example.com/second');
      const chosen: unknown[][] = [];
      const ask = (asking: unknown) => {
        const event = standInEvent();
        made.app.fire(
          'select-client-certificate',
          event,
          asking,
          'https://example.com/',
          [],
          (...args: unknown[]) => chosen.push(args),
        );
        return event.defaultPrevented;
      };
      expect(ask(contents)).toBe(true);
      expect(ask(made.views[1]?.webContents)).toBe(true);
      expect(chosen).toEqual([[], []]);
      expect(ask({})).toBe(false);
      expect(ask(null)).toBe(false);
      expect(chosen).toEqual([[], []]);
    });

    it('saves no download, and says so for a moment', () => {
      vi.useFakeTimers();
      const { webBrowser, sent } = opened();
      const [event] = session().fire('will-download', standInEvent());
      expect(event).toMatchObject({ defaultPrevented: true });
      expect(webBrowser.state().downloadRefused).toBe(true);
      expect(sent.at(-1)).toMatchObject({ downloadRefused: true });
      vi.advanceTimersByTime(5000);
      expect(webBrowser.state().downloadRefused).toBe(false);
      expect(sent.at(-1)).toMatchObject({ downloadRefused: false });
    });
  });

  describe('the address that the system browser is given', () => {
    const ticket = 'https://tracker.example/issue/1';

    /** The page asks for `address` with `method` and the answer commits there. */
    const arrive = (
      contents: ReturnType<typeof opened>['contents'],
      address: string,
      method = 'GET',
    ) => {
      session().request(method, 'mainFrame', '', contents.id);
      contents.navigate(address);
    };

    it('is the opened address once a redirect has taken the page to a sign-in of another site', () => {
      const { webBrowser, contents } = opened(ticket);
      expect(webBrowser.state().outsideAddress).toBe(ticket);
      contents.fire(
        'will-redirect',
        standInEvent({ url: 'https://login.example/authorize?state=1', isMainFrame: true }),
      );
      arrive(contents, 'https://login.example/authorize?state=1');
      expect(webBrowser.state().outsideAddress).toBe(ticket);
    });

    it('is the opened address for a page that a posted form made, even on the same site', () => {
      const { webBrowser, contents } = opened(ticket);
      arrive(contents, 'https://tracker.example/login-step', 'POST');
      expect(webBrowser.state().outsideAddress).toBe(ticket);
      arrive(contents, 'https://tracker.example/issue/2');
      expect(webBrowser.state().outsideAddress).toBe('https://tracker.example/issue/2');
    });

    it('follows the tab that is shown, each with its own trail, and is empty for a tab with no page', () => {
      const { webBrowser, contents } = opened(ticket);
      arrive(contents, 'https://tracker.example/login-step', 'POST');
      webBrowser.open('https://docs.example/page');
      const second = made.views[1]?.webContents;
      expect(webBrowser.state().outsideAddress).toBe('https://docs.example/page');
      // A form posted in the first tab says nothing about the second.
      second?.navigate('https://docs.example/page');
      expect(webBrowser.state().outsideAddress).toBe('https://docs.example/page');
      webBrowser.selectTab(webBrowser.state().tabs[0]?.id);
      expect(webBrowser.state().outsideAddress).toBe(ticket);
      webBrowser.newTab();
      expect(webBrowser.state().outsideAddress).toBe('');
    });

    it('does not take what a frame, a script or another page asks for as a step of the page', () => {
      const { webBrowser, contents } = opened(ticket);
      session().request('POST', 'xhr', '', contents.id);
      session().request('POST', 'subFrame', '', contents.id);
      session().request('POST', 'mainFrame', '', contents.id + 100);
      arrive(contents, 'https://tracker.example/issue/3');
      expect(webBrowser.state().outsideAddress).toBe('https://tracker.example/issue/3');
    });
  });

  describe('a passkey or a security key', () => {
    it('says, while the page of the tab waits for one, and stops when the request ends', () => {
      const { webBrowser, sent, contents } = opened();
      expect(webBrowser.state().passkeyWaiting).toBe(false);
      contents.debugger.callBinding(PASSKEY_BINDING, PASSKEY_ASKED);
      expect(webBrowser.state().passkeyWaiting).toBe(true);
      expect(sent.at(-1)).toMatchObject({ passkeyWaiting: true });
      contents.debugger.callBinding(PASSKEY_BINDING, PASSKEY_SETTLED);
      expect(webBrowser.state().passkeyWaiting).toBe(false);
    });

    it('keeps saying it until another document commits, and only for the tab that waits', () => {
      const { webBrowser, contents } = opened();
      contents.debugger.callBinding(PASSKEY_BINDING, PASSKEY_ASKED);
      contents.fire('did-navigate-in-page', standInEvent(), 'https://example.com/#top', true);
      expect(webBrowser.state().passkeyWaiting).toBe(true);
      webBrowser.newTab();
      expect(webBrowser.state().passkeyWaiting).toBe(false);
      webBrowser.selectTab(webBrowser.state().tabs[0]?.id);
      expect(webBrowser.state().passkeyWaiting).toBe(true);
      contents.navigate('https://example.com/next');
      expect(webBrowser.state().passkeyWaiting).toBe(false);
    });

    it('lets the person choose the account of a passkey held on a security key', async () => {
      opened();
      made.button = 1;
      const chosen = vi.fn();
      session().fire(
        'select-webauthn-account',
        standInEvent(),
        {
          relyingPartyId: 'example.com',
          accounts: [
            { credentialId: 'first', name: 'alice@example.com', displayName: 'Alice' },
            { credentialId: 'second', name: 'bob@example.com' },
          ],
          frame: null,
        },
        chosen,
      );
      await vi.waitFor(() => {
        expect(chosen).toHaveBeenCalledWith('second');
      });
    });
  });
});

describe('copying the sign-in of Chrome into the Browser page', () => {
  const app = 'https://app.example.com/start';
  const idp = 'https://login.idp.example/authorize';
  const SECRET = 'cookie-value-that-must-not-be-shown';

  const done = (): ChromeCookiesResult => ({
    ok: true,
    profile: 'Work',
    cookies: [
      {
        url: 'https://login.idp.example/',
        name: 'sso',
        value: SECRET,
        domain: '.idp.example',
        path: '/',
        secure: true,
        httpOnly: true,
        sameSite: 'lax',
      },
      {
        url: 'https://app.example.com/',
        name: 'app',
        value: SECRET,
        path: '/',
        secure: true,
        httpOnly: true,
        sameSite: 'unspecified',
      },
    ],
    found: ['app.example.com', 'login.idp.example'],
    missing: [],
  });
  const ok = () => Promise.resolve(done());

  /** A browser that has a Chrome to read, whose first tab is on the identity provider of `app`. */
  function withChrome(answer: () => Promise<ChromeCookiesResult>) {
    const read = vi.fn<ChromeReader>(() => answer());
    const stand = standInWindow(WEB_BROWSER_STATE_CHANNEL);
    const webBrowser = new WebBrowser(() => stand.window as never, memoryBookmarks(), read);
    webBrowser.show(bounds);
    webBrowser.go(app);
    const contents = made.views.at(-1)?.webContents;
    if (contents === undefined) {
      throw new Error('no page was made');
    }
    // The site redirects to its identity provider, whose page is the one the tab is on.
    session().request('GET', 'mainFrame', app, contents.id);
    session().request('GET', 'mainFrame', idp, contents.id);
    contents.navigate(idp);
    return { webBrowser, read, contents, ...stand };
  }

  beforeEach(() => {
    made.reset();
  });

  it('is not offered without a Chrome to read, which is anywhere but macOS', () => {
    const { webBrowser } = opened(app);
    expect(webBrowser.state()).toMatchObject({ signInSites: [], chromeSignIn: { status: 'idle' } });
  });

  it('names the sites of the tab’s own sign-in, reads nothing before the click, and keeps each tab’s apart', () => {
    const { webBrowser, read } = withChrome(ok);
    expect(webBrowser.state().signInSites).toEqual(['app.example.com', 'login.idp.example']);
    webBrowser.open('https://docs.example/page');
    made.views[1]?.webContents.navigate('https://docs.example/page');
    expect(webBrowser.state().signInSites).toEqual(['docs.example']);
    webBrowser.selectTab(webBrowser.state().tabs[0]?.id);
    expect(webBrowser.state().signInSites).toEqual(['app.example.com', 'login.idp.example']);
    webBrowser.newTab();
    expect(webBrowser.state().signInSites).toEqual([]);
    expect(read).not.toHaveBeenCalled();
  });

  it('copies the cookies of the named sites into the browser’s own session and loads the tab again', async () => {
    const { webBrowser, read, contents, sent } = withChrome(ok);
    const before = contents.loaded.length;
    // A step that a posted form made, which no other browser can open: the opened address starts it again.
    session().request('POST', 'mainFrame', `${idp}/step`, contents.id);
    contents.navigate(`${idp}/step`);
    await webBrowser.signInWithChrome(webBrowser.state().signInSites);

    expect(read).toHaveBeenCalledTimes(1);
    expect(read.mock.calls[0]?.[0]).toEqual(['app.example.com', 'login.idp.example']);
    // The cookies go to the session that stays on disk, and to no other.
    expect(session().cookieSets.map((c) => c.name)).toEqual(['sso', 'app']);
    expect(session().cookieSets[0]).toMatchObject({ domain: '.idp.example', value: SECRET });
    expect(session().flushed).toBe(1);
    expect(made.sessions.has('persist:links')).toBe(false);
    expect(webBrowser.state().chromeSignIn).toEqual({
      status: 'done',
      sites: ['app.example.com', 'login.idp.example'],
      missing: [],
      profile: 'Work',
    });
    expect(contents.loaded).toHaveLength(before + 1);
    expect(contents.loaded.at(-1)).toBe(app);
    // The window was told when it began and when it was over, and never a value.
    expect(
      sent.map((state) => (state as { chromeSignIn: { status: string } }).chromeSignIn.status),
    ).toEqual(expect.arrayContaining(['working', 'done']));
    expect(JSON.stringify(sent)).not.toContain(SECRET);
    expect(JSON.stringify(webBrowser.state())).not.toContain(SECRET);
  });

  it('reloads an ordinary page itself, and leaves the other tabs as they were', async () => {
    const { webBrowser, contents } = withChrome(ok);
    webBrowser.open('https://docs.example/page');
    const other = made.views[1]?.webContents;
    other?.navigate('https://docs.example/page');
    webBrowser.selectTab(webBrowser.state().tabs[0]?.id);
    await webBrowser.signInWithChrome(webBrowser.state().signInSites);
    expect(contents.loaded.at(-1)).toBe(webBrowser.state().outsideAddress);
    expect(other?.loaded).toEqual(['https://docs.example/page']);
    // The sentence belongs to the tab it was for.
    expect(webBrowser.state().chromeSignIn.status).toBe('done');
    webBrowser.selectTab(webBrowser.state().tabs[1]?.id);
    expect(webBrowser.state().chromeSignIn).toEqual({ status: 'idle' });
  });

  it.each(['no-chrome', 'no-cookies', 'keychain', 'unreadable', 'failed'] as const)(
    'says so when it cannot (%s), copies nothing and leaves the tab alone',
    async (problem) => {
      const { webBrowser, contents } = withChrome(() => Promise.resolve({ ok: false, problem }));
      const before = contents.loaded.length;
      await webBrowser.signInWithChrome(webBrowser.state().signInSites);
      expect(webBrowser.state().chromeSignIn).toEqual({
        status: 'failed',
        sites: ['app.example.com', 'login.idp.example'],
        problem,
      });
      expect(session().cookieSets).toEqual([]);
      expect(contents.loaded).toHaveLength(before);
      webBrowser.dismissChromeSignIn();
      expect(webBrowser.state().chromeSignIn).toEqual({ status: 'idle' });
    },
  );

  it('says it failed when the reading throws, or the session takes none of the cookies', async () => {
    const throwing = withChrome(() => Promise.reject(new Error(SECRET)));
    await throwing.webBrowser.signInWithChrome(throwing.webBrowser.state().signInSites);
    expect(throwing.webBrowser.state().chromeSignIn).toMatchObject({
      status: 'failed',
      problem: 'failed',
    });
    expect(JSON.stringify(throwing.sent)).not.toContain(SECRET);

    made.reset();
    const refusing = withChrome(ok);
    session().refusedCookies.add('sso').add('app');
    await refusing.webBrowser.signInWithChrome(refusing.webBrowser.state().signInSites);
    expect(refusing.webBrowser.state().chromeSignIn).toMatchObject({
      status: 'failed',
      problem: 'failed',
    });
  });

  it('cannot be asked again, or dismissed, while macOS is asking for that tab', async () => {
    let answer: (result: ChromeCookiesResult) => void = () => undefined;
    const { webBrowser, read } = withChrome(
      () =>
        new Promise((resolve) => {
          answer = resolve;
        }),
    );
    const first = webBrowser.signInWithChrome(webBrowser.state().signInSites);
    await webBrowser.signInWithChrome(webBrowser.state().signInSites);
    expect(read).toHaveBeenCalledTimes(1);
    webBrowser.dismissChromeSignIn();
    expect(webBrowser.state().chromeSignIn.status).toBe('working');
    answer({ ok: false, problem: 'keychain' });
    await first;
    expect(webBrowser.state().chromeSignIn.status).toBe('failed');
  });

  it('tells the reader which tab’s page is still wanted, so a read that waits its turn can be dropped', async () => {
    const answers: ((result: ChromeCookiesResult) => void)[] = [];
    const { webBrowser, read } = withChrome(
      () =>
        new Promise((resolve) => {
          answers.push(resolve);
        }),
    );
    const first = webBrowser.signInWithChrome(webBrowser.state().signInSites);
    const wanted = read.mock.calls[0]?.[1];
    expect(wanted?.()).toBe(true);
    // Another tab asks while the first question is open: its read is handed over with its own check.
    webBrowser.open('https://docs.example/page');
    made.views[1]?.webContents.navigate('https://docs.example/page');
    void webBrowser.signInWithChrome(webBrowser.state().signInSites);
    expect(read).toHaveBeenCalledTimes(2);
    expect(read.mock.calls[1]?.[0]).toEqual(['docs.example']);
    // The first tab was closed meanwhile: its read, if it were waiting, would not be made.
    webBrowser.closeTab(webBrowser.state().tabs[0]?.id);
    expect(wanted?.()).toBe(false);
    expect(read.mock.calls[1]?.[1]?.()).toBe(true);
    for (const answer of answers) {
      answer({ ok: false, problem: 'keychain' });
    }
    await first;
  });

  it('reads only the sites the person was shown', async () => {
    const { webBrowser, read } = withChrome(ok);
    await webBrowser.signInWithChrome(['app.example.com']);
    await webBrowser.signInWithChrome(['login.idp.example', 'app.example.com']);
    await webBrowser.signInWithChrome(undefined);
    await webBrowser.signInWithChrome('app.example.com');
    expect(read).not.toHaveBeenCalled();
    expect(webBrowser.state().chromeSignIn).toEqual({ status: 'idle' });
  });

  it('drops an answer that comes after the tab went on inside itself, and is not left working', async () => {
    let answer: (result: ChromeCookiesResult) => void = () => undefined;
    const { webBrowser, contents } = withChrome(
      () =>
        new Promise((resolve) => {
          answer = resolve;
        }),
    );
    const copy = webBrowser.signInWithChrome(webBrowser.state().signInSites);
    const before = contents.loaded.length;
    // Back, a link or a script of the page: no address of the person's.
    contents.navigate('https://login.idp.example/other-step');
    answer(done());
    await copy;
    expect(session().cookieSets).toEqual([]);
    expect(contents.loaded).toHaveLength(before);
    expect(webBrowser.state().chromeSignIn).toEqual({ status: 'idle' });
  });

  it('drops an answer that comes after the tab opened another address or was closed', async () => {
    let answer: (result: ChromeCookiesResult) => void = () => undefined;
    const pending = () =>
      new Promise<ChromeCookiesResult>((resolve) => {
        answer = resolve;
      });
    const { webBrowser, contents } = withChrome(pending);
    const copy = webBrowser.signInWithChrome(webBrowser.state().signInSites);
    webBrowser.go('https://elsewhere.example/');
    answer(done());
    await copy;
    expect(session().cookieSets).toEqual([]);
    expect(webBrowser.state().chromeSignIn).toEqual({ status: 'idle' });
    expect(contents.loaded.at(-1)).toBe('https://elsewhere.example/');

    const second = webBrowser.signInWithChrome(webBrowser.state().signInSites);
    webBrowser.closeTab(webBrowser.state().activeTab);
    answer(done());
    await second;
    expect(session().cookieSets).toEqual([]);
  });

  it('does nothing for a tab with no page', async () => {
    const stand = standInWindow(WEB_BROWSER_STATE_CHANNEL);
    const read = vi.fn<ChromeReader>(ok);
    const webBrowser = new WebBrowser(() => stand.window as never, memoryBookmarks(), read);
    await webBrowser.signInWithChrome(webBrowser.state().signInSites);
    expect(read).not.toHaveBeenCalled();
    expect(webBrowser.state().chromeSignIn).toEqual({ status: 'idle' });
  });
});
