import { describe, expect, it } from 'vitest';
import { glasshouseUserAgent } from '../src/glasshouse';
import { panelUserAgent } from '../src/link-panel';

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
