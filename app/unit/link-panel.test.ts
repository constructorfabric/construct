import { describe, expect, it } from 'vitest';
import { glasshouseUserAgent } from '../src/glasshouse';
import { outsideAddress, panelUserAgent, sameOrigin } from '../src/link-panel';

describe('the User-Agent of the link panel', () => {
  const base =
    'Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) ConstructBrowser/1.0.0 Chrome/150.0.1.2 Electron/45.2.3 Safari/537.36';

  it('keeps Chrome and drops Electron and the app’s own token', () => {
    expect(panelUserAgent(base, '1.0.0')).toBe(
      'Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/150.0.1.2 Safari/537.36',
    );
  });

  it('never names Construct, so a site for restricted mode only does not open in it', () => {
    expect(panelUserAgent(base, '1.0.0')).not.toContain('Construct');
    // The Glasshouse page's names it, so such a site does open there.
    expect(glasshouseUserAgent(base, '1.0.0')).toBe(
      'Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/150.0.1.2 Safari/537.36 Construct/1.0.0',
    );
  });
});

describe('the address that the system browser is given', () => {
  const ticket = 'https://tracker.example/issue/1';
  const trail = { opened: ticket, current: ticket, byGet: true, left: false };

  it('is the page’s own address when it is the one the person opened, or none was opened', () => {
    expect(outsideAddress(trail)).toBe(ticket);
    expect(outsideAddress({ ...trail, opened: '' })).toBe(ticket);
    // A step that a posted form made is no excuse when the page is the opened one.
    expect(outsideAddress({ ...trail, byGet: false })).toBe(ticket);
  });

  it('is the opened address while the page has no address yet', () => {
    expect(outsideAddress({ ...trail, current: '' })).toBe(ticket);
  });

  it('is the opened address for a page that a posted form made, on any site', () => {
    const step = 'https://login.example/tenant/login';
    expect(outsideAddress({ ...trail, current: step, byGet: false, left: true })).toBe(ticket);
    const sameSiteStep = 'https://tracker.example/login-step';
    expect(outsideAddress({ ...trail, current: sameSiteStep, byGet: false })).toBe(ticket);
  });

  it('is the opened address for a page of another site that a redirect or a form led to', () => {
    const login = 'https://login.example/authorize?state=1';
    expect(outsideAddress({ ...trail, current: login, left: true })).toBe(ticket);
  });

  it('is the page’s own address on the site the person opened, and where the person went on', () => {
    const other = 'https://tracker.example/issue/2';
    expect(outsideAddress({ ...trail, current: other, left: true })).toBe(other);
    // A link that the person clicked to another site, with no redirect or form on the way.
    const site = 'https://docs.example/page';
    expect(outsideAddress({ ...trail, current: site })).toBe(site);
  });
});

describe('sameOrigin', () => {
  it('compares scheme, host and port, and says no to what is not an address', () => {
    expect(sameOrigin('https://a.example/x', 'https://a.example/y?z')).toBe(true);
    expect(sameOrigin('https://a.example/', 'http://a.example/')).toBe(false);
    expect(sameOrigin('https://a.example/', 'https://a.example:8443/')).toBe(false);
    expect(sameOrigin('https://a.example/', 'https://b.example/')).toBe(false);
    expect(sameOrigin('', 'https://a.example/')).toBe(false);
  });
});
