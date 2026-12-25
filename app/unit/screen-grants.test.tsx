import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import type { AgentStatus } from '../src/agent-status';
import { missingGrants, parseGrants } from '../src/screen-grants';
import { ScreenGrants } from '../src/ui/ScreenGrants';

const chromeOnly = {
  grants: [
    {
      name: 'automation',
      state: 'granted',
      browsers: [
        { name: 'Chrome', state: 'granted' },
        { name: 'Safari', state: 'denied' },
        { name: '', state: 'granted' },
        { name: 'Arc', state: 'maybe' },
        'junk',
      ],
    },
  ],
};

describe('the browsers of the automation grant', () => {
  it('reads the state of each browser and skips what it does not know', () => {
    expect(parseGrants(chromeOnly)).toEqual([
      {
        name: 'automation',
        state: 'granted',
        browsers: [
          { name: 'Chrome', state: 'granted' },
          { name: 'Safari', state: 'denied' },
        ],
      },
    ]);
  });

  it('leaves the browsers out of a grant that has none', () => {
    expect(parseGrants({ grants: [{ name: 'automation', state: 'not_asked' }] })).toEqual([
      { name: 'automation', state: 'not_asked' },
    ]);
  });

  it('shows each browser with its own state, and one allowed browser is no missing grant', () => {
    const grants = parseGrants(chromeOnly);
    const status: AgentStatus = {
      state: 'running',
      version: '0.1.0',
      pid: 1,
      startAtLogin: 'registered',
      ...(grants === undefined ? {} : { grants }),
    };
    const html = renderToStaticMarkup(<ScreenGrants status={status} />);
    expect(html).toMatch(/id="screen-grant-automation-state"[^>]*>Allowed</);
    const list =
      /<ul[^>]*id="screen-grant-automation-browsers"[\s\S]*?<\/ul>/.exec(html)?.[0] ?? '';
    const browsers = list.match(/<li[\s\S]*?<\/li>/g) ?? [];
    expect(
      browsers.map((line) =>
        line
          .replaceAll(/<[^>]+>/g, ' ')
          .trim()
          .split(/\s+/),
      ),
    ).toEqual([
      ['Chrome', 'Allowed'],
      ['Safari', 'Not', 'allowed'],
    ]);
    expect(missingGrants(grants)).toEqual([]);
  });
});
