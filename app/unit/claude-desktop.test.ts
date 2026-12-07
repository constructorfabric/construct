import { describe, expect, it } from 'vitest';
import {
  claudeDesktopInstalled,
  claudeDesktopPaths,
  continueLink,
  newSessionLink,
  resumeLink,
} from '../src/claude-desktop';

const session = '0f8c2d1e-7b44-4c8a-9a51-3d2e6b7c9a10';

describe('the Claude desktop app', () => {
  it('is looked for in the system’s Applications and the person’s own', () => {
    expect(claudeDesktopPaths('/Users/anna')).toEqual([
      '/Applications/Claude.app',
      '/Users/anna/Applications/Claude.app',
    ]);
    // A home that is not a place is not searched.
    expect(claudeDesktopPaths(undefined)).toEqual(['/Applications/Claude.app']);
    expect(claudeDesktopPaths('relative')).toEqual(['/Applications/Claude.app']);
  });

  it('is installed when it is in either place', () => {
    const only = (place: string) => (found: string) => found === place;
    expect(claudeDesktopInstalled('/Users/anna', only('/Applications/Claude.app'))).toBe(true);
    expect(claudeDesktopInstalled('/Users/anna', only('/Users/anna/Applications/Claude.app'))).toBe(
      true,
    );
    expect(claudeDesktopInstalled('/Users/anna', () => false)).toBe(false);
  });
});

describe('the links that continue a run in the Claude desktop app', () => {
  it('resume the run’s own session by its id', () => {
    expect(resumeLink(session)).toBe(`claude://resume?session=${session}`);
  });

  it('are never made of an id that is not the shape of a session id', () => {
    for (const bad of ['', 'a b', 'a&folder=/', 'a/b', '../x', 'x\n--other', 'a'.repeat(65), 'é']) {
      expect(resumeLink(bad), JSON.stringify(bad)).toBeNull();
    }
  });

  it('start a new session in the folder, with the last message as the prompt', () => {
    const link = newSessionLink(
      '/Users/anna/work/atlas & co',
      'The script is ready.\nDone & sent.',
    );
    expect(link).not.toBeNull();
    const url = new URL(link ?? '');
    expect(`${url.protocol}//${url.host}${url.pathname}`).toBe('claude://code/new');
    expect(url.searchParams.get('folder')).toBe('/Users/anna/work/atlas & co');
    expect(url.searchParams.get('q')).toBe(
      'Continue from the last report of an earlier run:\n\nThe script is ready.\nDone & sent.',
    );
    // Nothing but the two parameters, whatever the text holds.
    expect([...url.searchParams.keys()]).toEqual(['q', 'folder']);
  });

  it('keep the last message to what a link can carry', () => {
    const url = new URL(newSessionLink('/w', 'x'.repeat(5000)) ?? '');
    expect((url.searchParams.get('q') ?? '').length).toBeLessThan(1600);
  });

  it('need an absolute folder with no control character, and something to say', () => {
    for (const [folder, last] of [
      ['', 'x'],
      ['relative/dir', 'x'],
      ['/w\nx', 'x'],
      ['/w\u0000', 'x'],
      [`/${'a'.repeat(1100)}`, 'x'],
      ['/w', ''],
      ['/w', '  \n '],
    ] as const) {
      expect(newSessionLink(folder, last), JSON.stringify([folder, last])).toBeNull();
    }
  });

  it('go to the session while Claude Code keeps it, else to a new session, else nowhere', () => {
    const info = { session, kept: true, folder: '/w/atlas', last: 'Done.' };
    expect(continueLink(info)).toEqual({
      mode: 'resume',
      link: `claude://resume?session=${session}`,
    });
    const lost = continueLink({ ...info, kept: false });
    expect(lost?.mode).toBe('new');
    expect(lost?.link.startsWith('claude://code/new?q=')).toBe(true);
    // Kept, but the id is not one: the new session is the way.
    expect(continueLink({ ...info, session: 'a b' })?.mode).toBe('new');
    expect(continueLink({ ...info, kept: false, folder: '', last: '' })).toBeNull();
  });
});
