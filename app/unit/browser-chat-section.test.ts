import { afterEach, describe, expect, it, vi } from 'vitest';
import { browserChatAvailable } from '../src/ui/BrowserChatSection';

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('browserChatAvailable', () => {
  it('is false on Windows, where the app opens no port and writes no file, and true elsewhere', () => {
    for (const [platform, available] of [
      ['Win32', false],
      ['MacIntel', true],
      ['Linux x86_64', true],
    ] as const) {
      vi.stubGlobal('navigator', { platform });
      expect(browserChatAvailable(), platform).toBe(available);
    }
  });
});
