import { afterEach, describe, expect, it, vi } from 'vitest';
import onTemplate from '../assets/tray/onTemplate.png?inline';
import pausedTemplate from '../assets/tray/pausedTemplate.png?inline';
import onColour from '../assets/tray/on.png?inline';
import pausedColour from '../assets/tray/paused.png?inline';
import type { SettingsResult } from '../src/agent-settings';
import { made } from './electron-stand-in';
import type { StandInTray } from './electron-stand-in';
import { settingsResult } from './settings-result';

vi.mock('electron', async () => (await import('./electron-stand-in')).electron);

const { startCollectionTray } = await import('../src/collection-tray-view');

/** A tray on `platform` whose agent answers `first`; a save waits for `hold` when one is given. */
function start(platform: NodeJS.Platform, first: SettingsResult, hold?: Promise<void>) {
  let current = first;
  const calls: string[] = [];
  const started = startCollectionTray(platform, {
    read: () => Promise.resolve(current),
    save: async ({ enabled }) => {
      calls.push(`save ${enabled}`);
      await hold;
      current = settingsResult(enabled === true);
      return current;
    },
    changed: () => calls.push('changed'),
    open: () => calls.push('open'),
    choose: () => calls.push('choose'),
    quit: () => calls.push('quit'),
  });
  const tray = made.trays.at(-1) as StandInTray;
  const item = (label: string) =>
    [...tray.menu, ...tray.menu.flatMap((entry) => entry.submenu ?? [])].find(
      (entry) => entry.label === label,
    );
  const ready = async (tooltip: string): Promise<void> => {
    await vi.waitFor(() => {
      expect(tray.tooltip).toBe(tooltip);
    });
  };
  return { started, tray, calls, item, ready };
}

afterEach(() => {
  made.reset();
});

describe('startCollectionTray', () => {
  it('pauses and resumes collection from the menu, and the icon follows', async () => {
    const { started, tray, calls, item, ready } = start('darwin', settingsResult(true));
    await ready('Construct Browser: Collecting');
    expect(tray.image.dataUrls.get(1)).toBe(onTemplate);
    expect(tray.image.template).toBe(true);

    item('Until I resume')?.click?.();
    await ready('Construct Browser: Collection paused');
    expect(tray.image.dataUrls.get(1)).toBe(pausedTemplate);
    expect(tray.menu.map((entry) => entry.label ?? entry.type)).toEqual([
      'Collection paused',
      'Resume collection',
      'separator',
      'Open Construct Browser',
      'Quit Construct Browser',
    ]);

    item('Resume collection')?.click?.();
    await ready('Construct Browser: Collecting');
    expect(tray.image.dataUrls.get(1)).toBe(onTemplate);
    expect(calls).toEqual(['save false', 'changed', 'save true', 'changed']);
    started.stop();
    expect(tray.destroyed).toBe(true);
  });

  it('shows the switch disabled while a change is on its way', async () => {
    let release = (): void => undefined;
    const hold = new Promise<void>((resolve) => {
      release = resolve;
    });
    const { started, tray, item, ready } = start('darwin', settingsResult(true), hold);
    await ready('Construct Browser: Collecting');
    const pairs = () => tray.menu.map(({ label, type, enabled }) => [label ?? type, enabled]);
    expect(pairs()).toEqual([
      ['Collecting', false],
      ['Pause collection', undefined],
      ['separator', undefined],
      ['Open Construct Browser', true],
      ['Quit Construct Browser', true],
    ]);
    item('Until I resume')?.click?.();
    await vi.waitFor(() => {
      expect(tray.menu[1]?.submenu?.map(({ enabled }) => enabled)).toEqual([false, false, false]);
    });
    release();
    await ready('Construct Browser: Collection paused');
    expect(pairs()[1]).toEqual(['Resume collection', true]);
    started.stop();
  });

  it('does not pause collection from a Resume item shown before Settings resumed it', async () => {
    const { started, calls, item, ready, tray } = start('darwin', settingsResult(false));
    await ready('Construct Browser: Collection paused');
    const resume = item('Resume collection');
    started.model.seen(settingsResult(true));
    expect(tray.tooltip).toBe('Construct Browser: Collecting');
    resume?.click?.();
    await Promise.resolve();
    expect(calls).toEqual([]);
    started.stop();
  });

  it.each([
    ['Open Construct Browser', 'open'],
    ['Quit Construct Browser', 'quit'],
  ])('%s calls %s', async (label, call) => {
    const { started, calls, item, ready } = start('linux', settingsResult(false));
    await ready('Construct Browser: Collection paused');
    item(label)?.click?.();
    expect(calls).toEqual([call]);
    started.stop();
  });

  it('opens the window at the question before the first-start question is answered', async () => {
    const { started, calls, item, ready } = start('darwin', settingsResult(false, false));
    await ready('Construct Browser: Not collecting until you choose what to collect');
    item('Choose what to collect…')?.click?.();
    expect(calls).toEqual(['choose']);
    started.stop();
  });

  it('uses the blue icons, not templates, on other systems', async () => {
    const { started, tray, item, ready } = start('linux', settingsResult(true));
    await ready('Construct Browser: Collecting');
    expect(tray.image.dataUrls.get(1)).toBe(onColour);
    expect(tray.image.template).toBe(false);
    item('Until I resume')?.click?.();
    await ready('Construct Browser: Collection paused');
    expect(tray.image.dataUrls.get(1)).toBe(pausedColour);
    started.stop();
  });
});
