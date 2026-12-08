import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { ChromeCookiesResult, ChromeReader } from '../src/chrome-session';
import { made, standInEvent, standInWindow } from './electron-stand-in';

vi.mock('electron', async () => (await import('./electron-stand-in')).electron);

const { LinkPanel } = await import('../src/link-panel-view');
const { LINK_PANEL_STATE_CHANNEL } = await import('../src/link-panel');
const { PASSKEY_ASKED, PASSKEY_BINDING, PASSKEY_SETTLED } = await import('../src/passkey');

const bounds = { x: 10, y: 20, width: 100, height: 50 };

function panel() {
  const stand = standInWindow(LINK_PANEL_STATE_CHANNEL);
  const linkPanel = new LinkPanel(() => stand.window as never);
  return { linkPanel, ...stand };
}

/** The panel with a page open at `address`, shown in `bounds`. */
function opened(address = 'https://example.com/') {
  const stand = panel();
  stand.linkPanel.open(address);
  stand.linkPanel.show(bounds);
  const view = made.views.at(-1);
  if (view === undefined) {
    throw new Error('no page was made');
  }
  return { ...stand, view, contents: view.webContents };
}

const session = () => {
  const ses = made.sessions.get('persist:links');
  if (ses === undefined) {
    throw new Error('the panel made no session');
  }
  return ses;
};

describe('the link panel', () => {
  beforeEach(() => {
    made.reset();
  });

  it('is closed until a link opens it, and then shows the address it is going to', () => {
    const { linkPanel, sent } = panel();
    expect(linkPanel.state().open).toBe(false);
    expect(linkPanel.open('https://example.com/docs')).toBe(true);
    expect(made.views).toHaveLength(1);
    expect(made.views[0]?.webContents.loaded).toEqual(['https://example.com/docs']);
    // The page is on no address yet: the panel shows the one it asked for.
    expect(linkPanel.state()).toMatchObject({ open: true, address: 'https://example.com/docs' });
    expect(sent.at(-1)).toMatchObject({ open: true });
  });

  it('shows the address the page arrived at, after a redirect', () => {
    const { linkPanel, contents } = opened('https://example.com/old');
    contents.navigate('https://example.com/new');
    expect(linkPanel.state().address).toBe('https://example.com/new');
  });

  it('refuses what is not a web address, and makes no page for it', () => {
    const { linkPanel } = panel();
    for (const address of ['file:///etc/hosts', 'javascript:alert(1)', 'example.com', 42]) {
      expect(linkPanel.open(address)).toBe(false);
    }
    expect(made.views).toHaveLength(0);
    expect(linkPanel.state().open).toBe(false);
  });

  it('opens a second link in the same page', () => {
    const { linkPanel } = panel();
    linkPanel.open('https://example.com/a');
    linkPanel.open('https://example.com/b');
    expect(made.views).toHaveLength(1);
    expect(made.views[0]?.webContents.loaded).toEqual([
      'https://example.com/a',
      'https://example.com/b',
    ]);
  });

  it('shows the page in the box only while it is open, and hides it on another page', () => {
    const { linkPanel, children } = panel();
    linkPanel.show(bounds);
    expect(children).toHaveLength(0);
    linkPanel.open('https://example.com/');
    linkPanel.show(bounds);
    expect(children).toHaveLength(1);
    expect(made.views[0]?.visible.at(-1)).toBe(true);
    linkPanel.hide();
    expect(made.views[0]?.visible.at(-1)).toBe(false);
  });

  it('places the page in the window’s own pixels when the window’s page is zoomed', () => {
    const { linkPanel, view, window } = opened();
    window.zoom = 1.5;
    linkPanel.show(bounds);
    expect(view.bounds).toEqual({ x: 15, y: 30, width: 150, height: 75 });
  });

  it('closes: the page goes, and a new link makes a new one', () => {
    const { linkPanel, children, sent, contents } = opened();
    linkPanel.close();
    expect(children).toHaveLength(0);
    expect(contents.closed).toBe(true);
    expect(linkPanel.state().open).toBe(false);
    expect(sent.at(-1)).toMatchObject({ open: false, address: '' });
    linkPanel.open('https://example.com/again');
    expect(made.views).toHaveLength(2);
  });

  it('closes when the page closes itself, and when the window closes', () => {
    const first = opened();
    first.contents.fire('destroyed');
    expect(first.linkPanel.state().open).toBe(false);
    expect(first.children).toHaveLength(0);
    expect(first.sent.at(-1)).toMatchObject({ open: false });

    const second = opened();
    second.close();
    expect(second.linkPanel.state().open).toBe(false);
    expect(second.contents.closed).toBe(true);
  });

  it('pays no attention to a page that was closed', () => {
    const { linkPanel, contents } = opened('https://example.com/first');
    linkPanel.close();
    linkPanel.open('https://example.com/second');
    contents.fire('did-fail-load', standInEvent(), -105, '', 'https://example.com/first', true);
    contents.fire('render-process-gone');
    contents.fire('destroyed');
    expect(linkPanel.state()).toMatchObject({ open: true, problem: null });
  });

  it('says why a page cannot open, hides it, and Reload asks for it again', () => {
    const { linkPanel, view, contents } = opened('https://example.com/');
    contents.fire('did-fail-load', standInEvent(), -102, '', 'https://example.com/gone', true);
    expect(linkPanel.state().problem).toEqual({ kind: 'refused' });
    expect(view.visible.at(-1)).toBe(false);
    linkPanel.step('reload');
    expect(contents.loaded.at(-1)).toBe('https://example.com/gone');
    expect(linkPanel.state().problem).toBeNull();
    expect(view.visible.at(-1)).toBe(true);
  });

  it('pays no attention to a load another replaced, or to a frame that failed', () => {
    const { linkPanel, contents } = opened();
    contents.fire('did-fail-load', standInEvent(), -3, '', 'https://example.com/', true);
    contents.fire('did-fail-load', standInEvent(), -105, '', 'https://example.com/frame', false);
    expect(linkPanel.state().problem).toBeNull();
  });

  it('clears the problem on Back and Forward', () => {
    const { linkPanel, contents } = opened();
    contents.fire('did-fail-load', standInEvent(), -105, '', 'https://example.com/', true);
    linkPanel.step('back');
    expect(linkPanel.state().problem).toBeNull();
    expect(contents.navigationHistory.back).toBe(1);
    contents.fire('did-fail-load', standInEvent(), -105, '', 'https://example.com/', true);
    linkPanel.step('forward');
    expect(linkPanel.state().problem).toBeNull();
    expect(contents.navigationHistory.forward).toBe(1);
  });

  it('says that a page whose process went away stopped working', () => {
    const { linkPanel, contents } = opened();
    contents.fire('render-process-gone');
    expect(linkPanel.state().problem).toEqual({ kind: 'crashed' });
  });

  it('keeps the page on web addresses: a navigation or a redirect elsewhere is stopped', () => {
    const { contents } = opened();
    for (const name of ['will-navigate', 'will-redirect']) {
      for (const url of ['mailto:someone@example.com', 'file:///etc/hosts']) {
        const [event] = contents.fire(name, standInEvent({ url }));
        expect(event, `${name} ${url}`).toMatchObject({ defaultPrevented: true });
      }
      const [event] = contents.fire(name, standInEvent({ url: 'https://example.com/next' }));
      expect(event, name).toMatchObject({ defaultPrevented: false });
    }
  });

  it('opens a window a page asks for in the panel, and only at a web address', () => {
    const { contents } = opened();
    for (const url of ['https://example.com/popup', 'file:///etc/hosts', 'about:blank']) {
      expect(contents.windowOpen?.({ url })).toEqual({ action: 'deny' });
    }
    expect(contents.loaded).toEqual(['https://example.com/', 'https://example.com/popup']);
  });

  it('lets the page write to the clipboard, and refuses every other permission without a prompt', () => {
    opened();
    const ses = session();
    expect(ses.ask('clipboard-sanitized-write')).toBe(true);
    expect(ses.permissionCheck?.(null, 'clipboard-sanitized-write')).toBe(true);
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

  it('gives a site that asks for a client certificate none, and leaves other pages alone', () => {
    const { contents } = opened();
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
    expect(chosen).toEqual([[]]);
    expect(ask({})).toBe(false);
    expect(chosen).toEqual([[]]);
  });

  it('asks before leaving a page with something unsaved, and stays when told to', () => {
    const { contents } = opened();
    const [left] = contents.fire('will-prevent-unload', standInEvent());
    expect(left).toMatchObject({ defaultPrevented: true });
    made.leaveAnswer = 1;
    const [stayed] = contents.fire('will-prevent-unload', standInEvent());
    expect(stayed).toMatchObject({ defaultPrevented: false });
    expect(made.questions).toBe(2);
  });

  it('saves no download, and says so', () => {
    const { linkPanel, sent } = opened();
    const [event] = session().fire('will-download', standInEvent());
    expect(event).toMatchObject({ defaultPrevented: true });
    expect(linkPanel.state().downloadRefused).toBe(true);
    expect(sent.at(-1)).toMatchObject({ downloadRefused: true });
  });

  describe('the address that the system browser is given', () => {
    const ticket = 'https://tracker.example/issue/1';

    /** The page asks for `address` with `method` and the answer commits there. */
    const arrive = (
      contents: ReturnType<typeof opened>['contents'],
      address: string,
      method = 'GET',
    ) => {
      session().request(method);
      contents.navigate(address);
    };

    it('is the opened address once a redirect has taken the page to a sign-in of another site', () => {
      const { linkPanel, contents } = opened(ticket);
      expect(linkPanel.state().outsideAddress).toBe(ticket);
      contents.fire(
        'will-redirect',
        standInEvent({ url: 'https://login.example/authorize?state=1', isMainFrame: true }),
      );
      arrive(contents, 'https://login.example/authorize?state=1');
      expect(linkPanel.state().address).toBe('https://login.example/authorize?state=1');
      expect(linkPanel.state().outsideAddress).toBe(ticket);
    });

    it('is the opened address for a page that a posted form made, even on the same site', () => {
      const { linkPanel, contents } = opened(ticket);
      arrive(contents, 'https://tracker.example/login-step', 'POST');
      expect(linkPanel.state().address).toBe('https://tracker.example/login-step');
      expect(linkPanel.state().outsideAddress).toBe(ticket);
      // The next page is a GET on the same site again: its own address opens anywhere.
      arrive(contents, 'https://tracker.example/issue/2');
      expect(linkPanel.state().outsideAddress).toBe('https://tracker.example/issue/2');
    });

    it('is the page’s own address where the person went on, with no redirect or form on the way', () => {
      const { linkPanel, contents } = opened(ticket);
      arrive(contents, 'https://docs.example/page');
      expect(linkPanel.state().outsideAddress).toBe('https://docs.example/page');
    });

    it('is the address of the last link the person opened, and none while the panel is closed', () => {
      const { linkPanel, contents } = opened(ticket);
      arrive(contents, 'https://login.example/step', 'POST');
      expect(linkPanel.state().outsideAddress).toBe(ticket);
      linkPanel.open('https://tracker.example/issue/9');
      arrive(contents, 'https://login.example/authorize?state=2', 'GET');
      // The new link's own trail starts clean: a GET to another site, no redirect seen yet.
      expect(linkPanel.state().outsideAddress).toBe('https://login.example/authorize?state=2');
      contents.fire(
        'will-redirect',
        standInEvent({ url: 'https://login.example/authorize?state=2', isMainFrame: true }),
      );
      expect(linkPanel.state().outsideAddress).toBe('https://tracker.example/issue/9');
      linkPanel.close();
      expect(linkPanel.state().outsideAddress).toBe('');
      expect(linkPanel.state()).toMatchObject({ open: false });
    });

    it('does not take what a frame or a script asks for as a step of the page', () => {
      const { linkPanel, contents } = opened(ticket);
      session().request('POST', 'xhr');
      session().request('POST', 'subFrame');
      arrive(contents, 'https://tracker.example/issue/3');
      expect(linkPanel.state().outsideAddress).toBe('https://tracker.example/issue/3');
    });
  });

  describe('a passkey or a security key', () => {
    const accounts = [
      { credentialId: 'first', name: 'alice@example.com', displayName: 'Alice' },
      { credentialId: 'second', name: 'bob@example.com' },
    ];
    const asking = (callback: (credentialId?: string) => void) =>
      session().fire(
        'select-webauthn-account',
        standInEvent(),
        { relyingPartyId: 'example.com', accounts, frame: null },
        callback,
      );

    it('lets the person choose the account of a passkey held on a security key', async () => {
      opened();
      made.button = 1;
      const chosen = vi.fn();
      asking(chosen);
      await vi.waitFor(() => {
        expect(chosen).toHaveBeenCalledWith('second');
      });
      expect(made.asked).toHaveLength(1);
      expect(made.asked[0]?.options).toMatchObject({
        message: 'Sign in to example.com as',
        buttons: ['Alice (alice@example.com)', 'bob@example.com', 'Cancel'],
      });
    });

    it('cancels the request when the person cancels, or the window is gone', async () => {
      const { close } = opened();
      made.button = accounts.length;
      const cancelled = vi.fn();
      asking(cancelled);
      await vi.waitFor(() => {
        expect(cancelled).toHaveBeenCalledOnce();
      });
      expect(cancelled).toHaveBeenCalledWith(undefined);

      close();
      made.asked.length = 0;
      const gone = vi.fn();
      asking(gone);
      await vi.waitFor(() => {
        expect(gone).toHaveBeenCalledOnce();
      });
      expect(gone).toHaveBeenCalledWith(undefined);
      expect(made.asked).toEqual([]);
    });

    it('watches the page through the DevTools protocol, with no preload', () => {
      const { contents } = opened();
      expect(contents.debugger.attached).toBe(true);
      expect(contents.debugger.commands.map(({ method }) => method)).toEqual([
        'Page.enable',
        'Runtime.enable',
        'Runtime.addBinding',
        'Page.addScriptToEvaluateOnNewDocument',
      ]);
    });

    it('says, while the page waits for one, and stops when the request ends', () => {
      const { linkPanel, sent, contents } = opened();
      expect(linkPanel.state().passkeyWaiting).toBe(false);
      contents.debugger.callBinding(PASSKEY_BINDING, PASSKEY_ASKED);
      expect(linkPanel.state().passkeyWaiting).toBe(true);
      expect(sent.at(-1)).toMatchObject({ passkeyWaiting: true });
      contents.debugger.callBinding(PASSKEY_BINDING, PASSKEY_SETTLED);
      expect(linkPanel.state().passkeyWaiting).toBe(false);
      expect(sent.at(-1)).toMatchObject({ passkeyWaiting: false });
    });

    it('keeps saying it until another document commits, not when a navigation only starts', () => {
      const { linkPanel, contents } = opened();
      contents.debugger.callBinding(PASSKEY_BINDING, PASSKEY_ASKED);
      // Starts, and may never commit: a download, a refused address, "Stay" on a page with unsaved work.
      contents.fire('did-start-navigation', { isMainFrame: true, isSameDocument: false });
      contents.fire('did-navigate-in-page', standInEvent(), 'https://example.com/#top', true);
      expect(linkPanel.state().passkeyWaiting).toBe(true);
      // The old document may still ask while the new one loads: that is still a wait.
      contents.debugger.callBinding(PASSKEY_BINDING, PASSKEY_ASKED);
      expect(linkPanel.state().passkeyWaiting).toBe(true);
      contents.navigate('https://example.com/next');
      expect(linkPanel.state().passkeyWaiting).toBe(false);
    });

    it('does not keep it for the next page of the panel, nor when the page closes itself', () => {
      const { linkPanel, contents } = opened();
      contents.debugger.callBinding(PASSKEY_BINDING, PASSKEY_ASKED);
      linkPanel.close();
      linkPanel.open('https://example.com/other');
      expect(linkPanel.state().passkeyWaiting).toBe(false);

      const view = made.views.at(-1);
      view?.webContents.debugger.callBinding(PASSKEY_BINDING, PASSKEY_ASKED);
      expect(linkPanel.state().passkeyWaiting).toBe(true);
      view?.webContents.fire('destroyed');
      expect(linkPanel.state().open).toBe(false);
      linkPanel.open('https://example.com/third');
      expect(linkPanel.state().passkeyWaiting).toBe(false);
    });
  });

  it('runs its page with no preload, no Node, a sandbox, no developer tools and safe dialogs', () => {
    const { view } = opened();
    expect(view.options).toMatchObject({
      webPreferences: {
        contextIsolation: true,
        nodeIntegration: false,
        sandbox: true,
        devTools: false,
        safeDialogs: true,
      },
    });
    expect(view.options).not.toHaveProperty('webPreferences.preload');
  });
});

describe('copying the sign-in of Chrome', () => {
  const app = 'https://app.example.com/start';
  const idp = 'https://login.idp.example/authorize';
  const SECRET = 'cookie-value-that-must-not-be-shown';

  const done = (
    over: Partial<Extract<ChromeCookiesResult, { ok: true }>> = {},
  ): ChromeCookiesResult => ({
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
    ...over,
  });

  /** A panel that has a Chrome to read, which answers `answer`, with the sign-in at the IdP. */
  function withChrome(answer: () => Promise<ChromeCookiesResult>) {
    const read = vi.fn<ChromeReader>(() => answer());
    const stand = standInWindow(LINK_PANEL_STATE_CHANNEL);
    const linkPanel = new LinkPanel(() => stand.window as never, read);
    linkPanel.open(app);
    linkPanel.show(bounds);
    const contents = made.views.at(-1)?.webContents;
    if (contents === undefined) {
      throw new Error('no page was made');
    }
    // The site redirects to its identity provider, whose page is the one the person is on.
    session().request('GET', 'mainFrame', app);
    session().request('GET', 'mainFrame', idp);
    contents.navigate(idp);
    return { linkPanel, read, contents, ...stand };
  }

  const ok = () => Promise.resolve(done());

  beforeEach(() => {
    made.reset();
  });

  it('is not offered without a Chrome to read, which is anywhere but macOS', () => {
    const { linkPanel } = opened(app);
    expect(linkPanel.state()).toMatchObject({ signInSites: [], chromeSignIn: { status: 'idle' } });
  });

  it('names the site that was opened, those its sign-in passed through and the page’s own', () => {
    const { linkPanel, read } = withChrome(ok);
    expect(linkPanel.state().signInSites).toEqual(['app.example.com', 'login.idp.example']);
    // Naming them reads nothing: only the click does.
    expect(read).not.toHaveBeenCalled();
  });

  it('names no site while the panel is closed, and forgets them with a new link', () => {
    const { linkPanel, contents } = withChrome(ok);
    linkPanel.open('https://other.example/');
    contents.navigate('https://other.example/');
    expect(linkPanel.state().signInSites).toEqual(['other.example']);
    linkPanel.close();
    expect(linkPanel.state().signInSites).toEqual([]);
  });

  it('keeps the first site and the latest ones of a long chain', () => {
    const { linkPanel, contents } = withChrome(ok);
    for (let step = 0; step < 20; step += 1) {
      session().request('GET', 'mainFrame', `https://hop${step}.example/`);
    }
    // The page is on a host that the chain passed long ago: it is named all the same.
    const sites = linkPanel.state().signInSites;
    expect(sites).toHaveLength(8);
    expect(sites[0]).toBe('app.example.com');
    expect(sites.at(-1)).toBe('login.idp.example');
    expect(sites).toContain('hop19.example');
    contents.navigate('https://hop19.example/');
    expect(linkPanel.state().signInSites.at(-1)).toBe('hop19.example');
  });

  it('copies the cookies for the named sites into the panel’s session and loads the sign-in again', async () => {
    const { linkPanel, read, contents, sent } = withChrome(ok);
    const before = contents.loaded.length;
    // A step that a posted form made, which no other browser can open: the opened address starts it again.
    session().request('POST', 'mainFrame', `${idp}/step`);
    contents.navigate(`${idp}/step`);
    await linkPanel.signInWithChrome(linkPanel.state().signInSites);

    expect(read).toHaveBeenCalledTimes(1);
    expect(read.mock.calls[0]?.[0]).toEqual(['app.example.com', 'login.idp.example']);
    expect(session().cookieSets.map((c) => c.name)).toEqual(['sso', 'app']);
    expect(session().cookieSets[0]).toMatchObject({ domain: '.idp.example', value: SECRET });
    expect(session().flushed).toBe(1);
    expect(linkPanel.state().chromeSignIn).toEqual({
      status: 'done',
      sites: ['app.example.com', 'login.idp.example'],
      missing: [],
      profile: 'Work',
    });
    expect(contents.loaded).toHaveLength(before + 1);
    expect(contents.loaded.at(-1)).toBe(app);
    // The person was told when it began and when it was over; no value went to the window.
    expect(
      sent.map((state) => (state as { chromeSignIn: { status: string } }).chromeSignIn.status),
    ).toEqual(expect.arrayContaining(['working', 'done']));
    expect(JSON.stringify(sent)).not.toContain(SECRET);
    expect(JSON.stringify(linkPanel.state())).not.toContain(SECRET);
  });

  it('reloads the page itself when it is an ordinary one', async () => {
    const { linkPanel, contents } = withChrome(ok);
    await linkPanel.signInWithChrome(linkPanel.state().signInSites);
    expect(contents.loaded.at(-1)).toBe(linkPanel.state().outsideAddress);
  });

  it('says which of the sites Chrome had nothing for', async () => {
    const { linkPanel } = withChrome(() =>
      Promise.resolve(done({ found: ['app.example.com'], missing: ['login.idp.example'] })),
    );
    await linkPanel.signInWithChrome(linkPanel.state().signInSites);
    expect(linkPanel.state().chromeSignIn).toMatchObject({
      status: 'done',
      sites: ['app.example.com'],
      missing: ['login.idp.example'],
    });
  });

  it.each(['no-chrome', 'no-cookies', 'keychain', 'unreadable', 'failed'] as const)(
    'says so when it cannot (%s), copies nothing and leaves the page alone',
    async (problem) => {
      const { linkPanel, contents } = withChrome(() => Promise.resolve({ ok: false, problem }));
      const before = contents.loaded.length;
      await linkPanel.signInWithChrome(linkPanel.state().signInSites);
      expect(linkPanel.state().chromeSignIn).toEqual({
        status: 'failed',
        sites: ['app.example.com', 'login.idp.example'],
        problem,
      });
      expect(session().cookieSets).toEqual([]);
      expect(contents.loaded).toHaveLength(before);
    },
  );

  it('says it failed when the reading throws, and when the session takes none of the cookies', async () => {
    const throwing = withChrome(() => Promise.reject(new Error(SECRET)));
    await throwing.linkPanel.signInWithChrome(throwing.linkPanel.state().signInSites);
    expect(throwing.linkPanel.state().chromeSignIn).toMatchObject({
      status: 'failed',
      problem: 'failed',
    });
    expect(JSON.stringify(throwing.sent)).not.toContain(SECRET);

    made.reset();
    const refusing = withChrome(ok);
    session().refusedCookies.add('sso').add('app');
    await refusing.linkPanel.signInWithChrome(refusing.linkPanel.state().signInSites);
    expect(refusing.linkPanel.state().chromeSignIn).toMatchObject({
      status: 'failed',
      problem: 'failed',
    });
  });

  it('goes on with the cookies the session takes when it refuses one', async () => {
    const { linkPanel } = withChrome(ok);
    session().refusedCookies.add('sso');
    await linkPanel.signInWithChrome(linkPanel.state().signInSites);
    expect(session().cookieSets.map((c) => c.name)).toEqual(['app']);
    expect(linkPanel.state().chromeSignIn.status).toBe('done');
  });

  it('asks once at a time, and the sentence stays until the person dismisses it', async () => {
    let answer: (result: ChromeCookiesResult) => void = () => undefined;
    const { linkPanel, read } = withChrome(
      () =>
        new Promise((resolve) => {
          answer = resolve;
        }),
    );
    const first = linkPanel.signInWithChrome(linkPanel.state().signInSites);
    await linkPanel.signInWithChrome(linkPanel.state().signInSites);
    expect(read).toHaveBeenCalledTimes(1);
    expect(linkPanel.state().chromeSignIn.status).toBe('working');
    // It cannot be dismissed while macOS is asking.
    linkPanel.dismissChromeSignIn();
    expect(linkPanel.state().chromeSignIn.status).toBe('working');
    answer({ ok: false, problem: 'keychain' });
    await first;
    expect(linkPanel.state().chromeSignIn.status).toBe('failed');
    linkPanel.dismissChromeSignIn();
    expect(linkPanel.state().chromeSignIn).toEqual({ status: 'idle' });
  });

  it('drops an answer that comes after the person opened another link or closed the panel', async () => {
    let answer: (result: ChromeCookiesResult) => void = () => undefined;
    const pending = () =>
      new Promise<ChromeCookiesResult>((resolve) => {
        answer = resolve;
      });
    const { linkPanel, contents } = withChrome(pending);
    const copy = linkPanel.signInWithChrome(linkPanel.state().signInSites);
    linkPanel.open('https://elsewhere.example/');
    answer(done());
    await copy;
    expect(session().cookieSets).toEqual([]);
    expect(linkPanel.state().chromeSignIn).toEqual({ status: 'idle' });
    expect(contents.loaded.at(-1)).toBe('https://elsewhere.example/');

    const second = linkPanel.signInWithChrome(linkPanel.state().signInSites);
    linkPanel.close();
    answer(done());
    await second;
    expect(session().cookieSets).toEqual([]);
  });

  it('tells the reader whether its page is still wanted, so a read that waits its turn can be dropped', async () => {
    const answers: ((result: ChromeCookiesResult) => void)[] = [];
    const { linkPanel, read, contents } = withChrome(
      () =>
        new Promise((resolve) => {
          answers.push(resolve);
        }),
    );
    const first = linkPanel.signInWithChrome(linkPanel.state().signInSites);
    const wanted = read.mock.calls[0]?.[1];
    expect(wanted?.()).toBe(true);
    linkPanel.open('https://elsewhere.example/');
    contents.navigate('https://elsewhere.example/');
    expect(wanted?.()).toBe(false);
    void linkPanel.signInWithChrome(linkPanel.state().signInSites);
    expect(read).toHaveBeenCalledTimes(2);
    expect(read.mock.calls[1]?.[0]).toEqual(['elsewhere.example']);
    expect(read.mock.calls[1]?.[1]?.()).toBe(true);
    for (const answer of answers) {
      answer({ ok: false, problem: 'keychain' });
    }
    await first;
  });

  it('reads only the sites the person was shown', async () => {
    const { linkPanel, read } = withChrome(ok);
    // A host came into the chain between the page showing the sites and the click.
    await linkPanel.signInWithChrome(['app.example.com']);
    await linkPanel.signInWithChrome(['login.idp.example', 'app.example.com']);
    await linkPanel.signInWithChrome(undefined);
    await linkPanel.signInWithChrome('app.example.com');
    expect(read).not.toHaveBeenCalled();
    expect(linkPanel.state().chromeSignIn).toEqual({ status: 'idle' });
  });

  it('drops an answer that comes after the page moved on inside the panel', async () => {
    let answer: (result: ChromeCookiesResult) => void = () => undefined;
    const { linkPanel, contents } = withChrome(
      () =>
        new Promise((resolve) => {
          answer = resolve;
        }),
    );
    const copy = linkPanel.signInWithChrome(linkPanel.state().signInSites);
    const before = contents.loaded.length;
    contents.navigate('https://login.idp.example/other-step');
    answer(done());
    await copy;
    expect(session().cookieSets).toEqual([]);
    expect(contents.loaded).toHaveLength(before);
    // Not left "working": the person may ask again from where the page is now.
    expect(linkPanel.state().chromeSignIn).toEqual({ status: 'idle' });
  });

  it('does nothing without a page, and nothing for a panel that has no site yet', async () => {
    const { linkPanel, read } = withChrome(ok);
    linkPanel.close();
    await linkPanel.signInWithChrome(linkPanel.state().signInSites);
    expect(read).not.toHaveBeenCalled();
  });
});
