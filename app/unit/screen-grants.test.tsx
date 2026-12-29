// @vitest-environment jsdom
import path from 'node:path';
import { QueryClientProvider } from '@tanstack/react-query';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it, vi } from 'vitest';
import { agentName } from '../src/agent-service';
import type { AgentStatus } from '../src/agent-status';
import {
  agentInSettings,
  agentPath,
  grantsToGive,
  missingGrants,
  nextGrant,
  parseGrants,
} from '../src/screen-grants';
import type { Grant, GrantState } from '../src/screen-grants';
import { createRendererClient } from '../src/ui/queries/client';
import { ScreenGrants } from '../src/ui/ScreenGrants';

/** The rows of `grants` as a running agent tells them, drawn as Settings or as the walk-through. */
function drawn(grants: readonly Grant[] | undefined, oneAtATime = false): Document {
  const status: AgentStatus = {
    state: 'running',
    version: '0.1.0',
    pid: 1,
    startAtLogin: 'registered',
    ...(grants === undefined ? {} : { grants }),
  };
  vi.stubGlobal('constructAgent', {});
  const html = renderToStaticMarkup(
    <QueryClientProvider client={createRendererClient()}>
      <ScreenGrants status={status} oneAtATime={oneAtATime} />
    </QueryClientProvider>,
  );
  vi.unstubAllGlobals();
  return new DOMParser().parseFromString(html, 'text/html');
}

/** What the agent of a Mac tells: the window in front, then the browsers, which macOS asks for itself. */
function mac(accessibility: GrantState, automation: GrantState): Grant[] {
  return [
    { name: 'accessibility', state: accessibility },
    {
      name: 'automation',
      state: automation,
      browsers: [
        { name: 'Chrome', state: automation },
        { name: 'Safari', state: automation },
      ],
    },
  ];
}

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
    const page = drawn(grants);
    expect(page.querySelector('#screen-grant-automation-state')?.textContent).toBe('Allowed');
    expect(
      [...page.querySelectorAll('#screen-grant-automation-browsers li')].map((line) =>
        [...line.children].map((part) => part.textContent),
      ),
    ).toEqual([
      ['Chrome', 'Allowed'],
      ['Safari', 'Not allowed'],
    ]);
    expect(missingGrants(grants)).toEqual([]);
  });
});

describe('what the person can do about a permission', () => {
  it('names the agent as System Settings lists it: by the file name of its program', () => {
    expect(agentInSettings).toBe(path.parse(agentName).name);
  });

  it.each([
    { accessibility: 'denied', automation: 'not_asked', next: 'accessibility' },
    { accessibility: 'not_asked', automation: 'denied', next: 'accessibility' },
    // macOS asks for the browsers itself; until it did, their pane has nothing to turn on.
    { accessibility: 'granted', automation: 'not_asked', next: undefined },
    { accessibility: 'granted', automation: 'browser_not_running', next: undefined },
    { accessibility: 'granted', automation: 'denied', next: 'automation' },
    { accessibility: 'granted', automation: 'granted', next: undefined },
  ] as const)(
    'with the window $accessibility and the browsers $automation, the next to give is $next',
    ({ accessibility, automation, next }) => {
      expect(nextGrant(mac(accessibility, automation))?.name).toBe(next);
    },
  );

  it.each([
    { told: 'every one given', grants: mac('granted', 'granted'), stops: false },
    { told: 'a closed browser', grants: mac('granted', 'browser_not_running'), stops: false },
    // All the agent can tell of the browsers before the answer, also when they are allowed.
    { told: 'the browsers not asked', grants: mac('granted', 'not_asked'), stops: false },
    { told: 'the window refused', grants: mac('denied', 'browser_not_running'), stops: true },
    // Not known is shown as such in the step, so the person is not left without it.
    { told: 'none', grants: [], stops: true },
    { told: 'nothing', grants: undefined, stops: true },
  ])('with $told told, the walk-through stops at the permissions: $stops', ({ grants, stops }) => {
    expect(grantsToGive(grants)).toBe(stops);
  });

  it('says not asked in its own words, with when macOS asks, and keeps its button in Settings', () => {
    const page = drawn(mac('denied', 'not_asked'));
    expect(page.querySelector('#screen-grants')?.tagName).toBe('UL');
    expect(page.querySelector('#screen-grant-automation-state')?.textContent).toBe('Not asked yet');
    expect(page.querySelector('#screen-grant-automation-how')?.textContent).toContain(
      'macOS asks when Chrome or Safari is next in front',
    );
    expect(page.querySelector('#screen-grant-accessibility-how')?.textContent).toContain(
      `turn on "${agentInSettings}"`,
    );
    expect(page.querySelector('#screen-grant-accessibility-how')?.textContent).toContain(
      `click +, press Command-Shift-G, enter ${agentPath}`,
    );
    // Not asked may be a refusal the agent has not seen since it started.
    expect([...page.querySelectorAll('button')].map((button) => button.id)).toEqual([
      'screen-grant-accessibility-open',
      'screen-grant-automation-open',
    ]);
  });

  it('paints not asked as no alarm: like a closed browser, not like a refusal', () => {
    const paint = (state: GrantState): string | undefined =>
      drawn([{ name: 'automation', state }]).querySelector('#screen-grant-automation-state')
        ?.className;
    expect(paint('not_asked')).toBe(paint('browser_not_running'));
    expect(paint('not_asked')).not.toBe(paint('denied'));
  });

  it('keeps a button on every row of Settings', () => {
    const page = drawn(mac('granted', 'denied'));
    expect(page.querySelector('#screen-grant-automation-how')?.textContent).toContain(
      `turn on your browser under "${agentInSettings}"`,
    );
    expect(page.querySelector('#screen-grant-accessibility-how')).toBeNull();
    expect([...page.querySelectorAll('button')].map((button) => button.id)).toEqual([
      'screen-grant-accessibility-open',
      'screen-grant-automation-open',
    ]);
  });

  it.each([
    { accessibility: 'denied', automation: 'not_asked', next: ['screen-grant-accessibility'] },
    { accessibility: 'granted', automation: 'not_asked', next: [] },
    { accessibility: 'granted', automation: 'denied', next: ['screen-grant-automation'] },
    { accessibility: 'denied', automation: 'denied', next: ['screen-grant-accessibility'] },
    { accessibility: 'granted', automation: 'granted', next: [] },
  ] as const)(
    'one at a time, with the window $accessibility and the browsers $automation, only the next row has a button',
    ({ accessibility, automation, next }) => {
      const page = drawn(mac(accessibility, automation), true);
      expect(page.querySelector('#screen-grants')?.tagName).toBe('OL');
      expect([...page.querySelectorAll('#screen-grants > li')].map((row) => row.id)).toEqual([
        'screen-grant-accessibility',
        'screen-grant-automation',
      ]);
      expect([...page.querySelectorAll('[aria-current="step"]')].map((row) => row.id)).toEqual(
        next,
      );
      expect([...page.querySelectorAll('button')].map((button) => button.id)).toEqual(
        next.map((row) => `${row}-open`),
      );
    },
  );
});
