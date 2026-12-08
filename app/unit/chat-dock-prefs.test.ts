import { describe, expect, it } from 'vitest';
import {
  MAX_DOCK_WIDTH,
  MIN_DOCK_WIDTH,
  MIN_PAGE_WIDTH,
  clampDockWidth,
  defaultDockPrefs,
  parseDockPrefs,
} from '../src/ui/chat-dock-prefs';

describe('what the app remembers about the chat column', () => {
  it('has the defaults when nothing is stored, or what is stored is not a record', () => {
    for (const raw of [null, '', 'not json', 'null', '42', '"open"', 'true']) {
      expect(parseDockPrefs(raw)).toEqual(defaultDockPrefs);
    }
  });

  it('keeps a closed column closed and a width it was dragged to', () => {
    expect(parseDockPrefs('{"open":false,"width":400}')).toEqual({ open: false, width: 400 });
    expect(parseDockPrefs('{"open":true,"width":512.4}')).toEqual({ open: true, width: 512 });
  });

  it('opens the column unless it was closed, whatever else the record says', () => {
    expect(parseDockPrefs('{}')).toEqual(defaultDockPrefs);
    expect(parseDockPrefs('{"open":"no"}')).toEqual(defaultDockPrefs);
    expect(parseDockPrefs('{"open":0}')).toEqual(defaultDockPrefs);
  });

  it('drops a width that cannot be one and cuts one that is too wide', () => {
    for (const width of ['"wide"', 'null', '10', '-300', '[]', '{}']) {
      expect(parseDockPrefs(`{"width":${width}}`).width).toBeNull();
    }
    expect(parseDockPrefs('{"width":5000}').width).toBe(MAX_DOCK_WIDTH);
  });
});

describe('how wide the column may be', () => {
  it('keeps the width the person asked for when there is room', () => {
    expect(clampDockWidth(450, 1200)).toBe(450);
  });

  it('is never narrower than the least, nor wider than the most', () => {
    expect(clampDockWidth(10, 1200)).toBe(MIN_DOCK_WIDTH);
    expect(clampDockWidth(5000, 5000)).toBe(MAX_DOCK_WIDTH);
  });

  it('leaves the page its room, but never goes under the least width', () => {
    expect(clampDockWidth(900, 900)).toBe(900 - MIN_PAGE_WIDTH);
    expect(clampDockWidth(400, 500)).toBe(MIN_DOCK_WIDTH);
  });
});
