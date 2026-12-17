import { describe, expect, it } from 'vitest';
import type { TrayTarget } from '../src/agent-settings';
import { TrayShow } from '../src/tray-show';

function make(hasWindow = true) {
  const sent: TrayTarget[] = [];
  const state = { hasWindow };
  const show = new TrayShow({ send: (t) => sent.push(t), hasWindow: () => state.hasWindow });
  return { show, sent, state };
}

describe('TrayShow', () => {
  it('sends at once to a page that listens', () => {
    const { show, sent } = make();
    expect(show.listening()).toBeNull();
    show.show('status');
    expect(sent).toEqual(['status']);
  });

  it('keeps a target for a page that does not listen yet, and gives it once', () => {
    const { show, sent } = make();
    show.show('settings');
    expect(sent).toEqual([]);
    expect(show.listening()).toBe('settings');
    expect(show.listening()).toBeNull();
  });

  it('lets a later target replace a waiting one', () => {
    const { show } = make();
    show.show('status');
    show.show('tracker');
    expect(show.listening()).toBe('tracker');
  });

  it('waits again after reset', () => {
    const { show, sent } = make();
    show.listening();
    show.reset();
    show.show('question');
    expect(sent).toEqual([]);
    expect(show.listening()).toBe('question');
  });

  it('drops a target kept for a window that closed before it listened', () => {
    const { show, sent } = make();
    show.show('status');
    show.newWindow();
    expect(show.listening()).toBeNull();
    show.show('settings');
    expect(sent).toEqual(['settings']);
  });

  it('does nothing without a window', () => {
    const { show, sent } = make(false);
    show.show('status');
    expect(sent).toEqual([]);
    expect(show.listening()).toBeNull();
  });
});
