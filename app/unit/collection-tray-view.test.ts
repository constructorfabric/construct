import { afterEach, describe, expect, it, vi } from 'vitest';
import type { SettingsResult } from '../src/agent-settings';

interface StandInImage {
  readonly sizes: number[];
  template: boolean;
}

interface StandInItem {
  readonly label?: string;
  readonly type?: string;
  readonly enabled?: boolean;
  readonly click?: () => void;
}

const trays: StandInTray[] = [];

class StandInTray {
  image: StandInImage;
  tooltip = '';
  menu: StandInItem[] = [];
  destroyed = false;

  constructor(image: StandInImage) {
    this.image = image;
    trays.push(this);
  }

  setImage(image: StandInImage): void {
    this.image = image;
  }

  setToolTip(tooltip: string): void {
    this.tooltip = tooltip;
  }

  setContextMenu(menu: StandInItem[]): void {
    this.menu = menu;
  }

  destroy(): void {
    this.destroyed = true;
  }
}

vi.mock('electron', () => ({
  Tray: StandInTray,
  Menu: { buildFromTemplate: (template: StandInItem[]) => template },
  nativeImage: {
    createEmpty: (): StandInImage & {
      addRepresentation: (options: { scaleFactor: number }) => void;
      setTemplateImage: (on: boolean) => void;
    } => {
      const image = {
        sizes: [] as number[],
        template: false,
        addRepresentation: ({ scaleFactor }: { scaleFactor: number }) => {
          image.sizes.push(scaleFactor);
        },
        setTemplateImage: (on: boolean) => {
          image.template = on;
        },
      };
      return image;
    },
  },
}));

const { startCollectionTray } = await import('../src/collection-tray-view');

function settings(enabled: boolean): SettingsResult {
  return {
    ok: true,
    harness: 'model',
    model: { baseUrl: '', model: '', apiKeySet: false, keyHeader: '' },
    collection: {
      enabled,
      claudeCode: true,
      codex: true,
      chatgpt: false,
      claudeApp: false,
      screen: false,
    },
    supportsScreen: false,
    reads: { apps: [], hosts: [] },
    notice: null,
    answered: true,
    sources: [],
  };
}

function start(platform: NodeJS.Platform, enabled: boolean) {
  let current = settings(enabled);
  const calls: string[] = [];
  const started = startCollectionTray(platform, {
    read: () => Promise.resolve(current),
    save: (on) => {
      calls.push(`save ${on}`);
      current = settings(on);
      return Promise.resolve(current);
    },
    changed: () => calls.push('changed'),
    open: () => calls.push('open'),
    quit: () => calls.push('quit'),
  });
  const tray = trays.at(-1) as StandInTray;
  const click = async (label: string): Promise<void> => {
    const item = tray.menu.find((entry) => entry.label === label);
    expect(item?.enabled).toBe(true);
    item?.click?.();
    await vi.waitFor(() => {
      expect(tray.menu.find((entry) => entry.label === label)).toBeUndefined();
    });
  };
  return { started, tray, calls, click };
}

afterEach(() => {
  trays.length = 0;
});

describe('startCollectionTray', () => {
  it('pauses and resumes collection from the menu, and the icon follows', async () => {
    const { started, tray, calls, click } = start('darwin', true);
    await vi.waitFor(() => {
      expect(tray.tooltip).toBe('Construct Browser: Collecting');
    });
    const onIcon = tray.image;
    expect(onIcon).toMatchObject({ sizes: [1, 2], template: true });

    await click('Pause collection');
    expect(tray.tooltip).toBe('Construct Browser: Collection paused');
    expect(tray.image).not.toBe(onIcon);
    expect(tray.menu.map((item) => item.label ?? item.type)).toEqual([
      'Collection paused',
      'Resume collection',
      'separator',
      'Open Construct Browser',
      'Quit Construct Browser',
    ]);

    await click('Resume collection');
    expect(tray.image).toBe(onIcon);
    expect(calls).toEqual(['save false', 'changed', 'save true', 'changed']);
    started.stop();
    expect(tray.destroyed).toBe(true);
  });

  it('opens the window and quits from the menu', async () => {
    const { started, tray, calls } = start('linux', false);
    await vi.waitFor(() => {
      expect(tray.menu.length).toBeGreaterThan(0);
    });
    for (const label of ['Open Construct Browser', 'Quit Construct Browser']) {
      tray.menu.find((item) => item.label === label)?.click?.();
    }
    expect(calls).toEqual(['open', 'quit']);
    started.stop();
  });

  it('uses the template icons only on macOS', async () => {
    const { started, tray } = start('linux', true);
    await vi.waitFor(() => {
      expect(tray.tooltip).toBe('Construct Browser: Collecting');
    });
    expect(tray.image.template).toBe(false);
    started.stop();
  });
});
