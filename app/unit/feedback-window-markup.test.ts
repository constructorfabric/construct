import { beforeEach, describe, expect, it, vi } from 'vitest';

const markup = vi.hoisted(() => ({
  starts: [] as string[],
  stops: 0,
}));

vi.mock('../src/feedback-markup', () => ({
  createMarkup: (changed: (png: string) => void) => ({
    start: (png: string) => {
      markup.starts.push(png);
      changed('marked');
      return Promise.resolve();
    },
    stop: () => {
      markup.stops += 1;
    },
  }),
}));
vi.mock('../src/app-window', () => ({
  appWebPreferences: {},
  loadAppPage: () => undefined,
  lockNavigation: () => undefined,
}));
vi.mock('../src/translation', () => ({ t: (key: string) => key }));
vi.mock('electron', () => {
  class FakeWindow {
    static last: FakeWindow | null = null;
    readonly webContents = { isDestroyed: () => false, send: vi.fn() };
    private readonly listeners = new Map<string, () => void>();
    constructor() {
      FakeWindow.last = this;
    }
    setMenuBarVisibility = (): void => undefined;
    isDestroyed = (): boolean => false;
    focus = (): void => undefined;
    on = (name: string, listener: () => void): void => {
      this.listeners.set(name, listener);
    };
    close = (): void => {
      this.listeners.get('closed')?.();
    };
  }
  return { BrowserWindow: FakeWindow };
});

const { BrowserWindow } = await import('electron');
const { endFeedbackMarkUp, markUpFeedbackPicture, openFeedbackWindow } =
  await import('../src/feedback-window');

type Fake = {
  webContents: { send: ReturnType<typeof vi.fn> };
  close: () => void;
};
const lastWindow = (): Fake => (BrowserWindow as unknown as { last: Fake }).last;
const asSender = (window: Fake): Parameters<typeof markUpFeedbackPicture>[0] =>
  window.webContents as unknown as Parameters<typeof markUpFeedbackPicture>[0];

describe('markUpFeedbackPicture', () => {
  beforeEach(async () => {
    markup.starts.length = 0;
    markup.stops = 0;
    await openFeedbackWindow(null, () => true);
  });

  it('opens the picture for the feedback window on macOS and sends it back when it changes', async () => {
    const window = lastWindow();
    await markUpFeedbackPicture(asSender(window), 'cGljdHVyZQ==', 'darwin');
    expect(markup.starts).toEqual(['cGljdHVyZQ==']);
    expect(window.webContents.send).toHaveBeenCalledWith('feedback:marked-up', 'marked');
  });

  it.each(['linux', 'win32'] as const)('refuses on %s', async (platform) => {
    const window = lastWindow();
    await expect(
      markUpFeedbackPicture(asSender(window), 'cGljdHVyZQ==', platform),
    ).rejects.toThrow();
    expect(markup.starts).toEqual([]);
  });

  it.each([undefined, 42, '', {}])('refuses %j as a picture', async (png) => {
    const window = lastWindow();
    await expect(markUpFeedbackPicture(asSender(window), png, 'darwin')).rejects.toThrow();
    expect(markup.starts).toEqual([]);
  });

  it('refuses a page that is not the feedback window', async () => {
    const other = { isDestroyed: () => false, send: vi.fn() };
    await expect(
      markUpFeedbackPicture(
        other as unknown as Parameters<typeof markUpFeedbackPicture>[0],
        'cGljdHVyZQ==',
        'darwin',
      ),
    ).rejects.toThrow();
    expect(markup.starts).toEqual([]);
  });

  it('stops the markup, with its watch and its file, when the window closes', async () => {
    const window = lastWindow();
    await markUpFeedbackPicture(asSender(window), 'cGljdHVyZQ==', 'darwin');
    window.close();
    expect(markup.stops).toBe(1);
    // With the window gone nothing is marked up for it.
    await expect(
      markUpFeedbackPicture(asSender(window), 'cGljdHVyZQ==', 'darwin'),
    ).rejects.toThrow();
  });

  it('ends the markup for the feedback window, and for no other page', async () => {
    const window = lastWindow();
    await markUpFeedbackPicture(asSender(window), 'cGljdHVyZQ==', 'darwin');
    endFeedbackMarkUp({ isDestroyed: () => false } as unknown as Parameters<
      typeof endFeedbackMarkUp
    >[0]);
    expect(markup.stops).toBe(0);
    endFeedbackMarkUp(asSender(window) as unknown as Parameters<typeof endFeedbackMarkUp>[0]);
    expect(markup.stops).toBe(1);
  });
});
