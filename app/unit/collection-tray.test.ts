import { describe, expect, it } from 'vitest';
import { TrayModel, trayState, trayView, trayWanted } from '../src/collection-tray';
import type { TrayView } from '../src/collection-tray';
import type { SettingsResult } from '../src/agent-settings';
import { refusedSettings as refused, settingsResult as settings } from './settings-result';

/** The labels of a menu, the switched-off ones in brackets, a separator as `-`. */
function labels(view: TrayView): string[] {
  return view.items.map((item) => {
    switch (item.kind) {
      case 'separator':
        return '-';
      case 'text':
        return `(${item.label})`;
      case 'action':
        return item.enabled ? item.label : `[${item.label}]`;
    }
  });
}

/** A promise and the way to settle it from the test. */
function later<T>(): { readonly promise: Promise<T>; readonly settle: (value: T) => void } {
  let settle: (value: T) => void = () => undefined;
  const promise = new Promise<T>((resolve) => {
    settle = resolve;
  });
  return { promise, settle };
}

describe('trayWanted', () => {
  it.each([
    [{}, true],
    [{ CONSTRUCT_TEST_RUN: '1' }, false],
    [{ CONSTRUCT_TEST_RUN: '1', CONSTRUCT_TRAY: '1' }, true],
    [{ CONSTRUCT_TRAY: '0' }, true],
  ])('with %o is %s', (env, wanted) => {
    expect(trayWanted(env)).toBe(wanted);
  });
});

describe('trayState', () => {
  it('is on only when the question is answered and the switch is on', () => {
    expect(trayState(settings(true))).toBe('on');
    expect(trayState(settings(false))).toBe('paused');
    expect(trayState(settings(true, false))).toBe('unanswered');
    expect(trayState(settings(false, false))).toBe('unanswered');
  });

  it('does not know while the agent does not answer', () => {
    expect(trayState(null)).toBe('unknown');
    expect(trayState(refused)).toBe('unknown');
  });
});

describe('trayView', () => {
  it('offers Pause while collecting, with the icon on', () => {
    const view = trayView('on', false, null);
    expect(view.paused).toBe(false);
    expect(view.tooltip).toBe('Construct Browser: Collecting');
    expect(labels(view)).toEqual([
      '(Collecting)',
      'Pause collection',
      '-',
      'Open Construct Browser',
      'Quit Construct Browser',
    ]);
  });

  it('offers Resume while paused, with the icon paused', () => {
    const view = trayView('paused', false, null);
    expect(view.paused).toBe(true);
    expect(labels(view).slice(0, 2)).toEqual(['(Collection paused)', 'Resume collection']);
  });

  it('leads to the window before the first-start question is answered', () => {
    const view = trayView('unanswered', false, null);
    expect(view.paused).toBe(true);
    expect(view.items[1]).toMatchObject({ kind: 'action', action: 'choose' });
  });

  it('has no switch while the agent does not answer', () => {
    const view = trayView('unknown', false, null);
    expect(view.paused).toBe(true);
    expect(labels(view)).toEqual([
      '(The agent does not answer)',
      '-',
      'Open Construct Browser',
      'Quit Construct Browser',
    ]);
  });

  it('keeps the switch from a second press while a change is on its way, and says why one failed', () => {
    expect(labels(trayView('on', true, null))[1]).toBe('[Pause collection]');
    expect(labels(trayView('on', false, 'timeout')).slice(0, 3)).toEqual([
      '(Collecting)',
      '(Could not change it: timeout)',
      'Pause collection',
    ]);
  });
});

describe('TrayModel', () => {
  function model(
    read: () => Promise<SettingsResult>,
    save: (enabled: boolean) => Promise<SettingsResult> = () => Promise.resolve(refused),
  ) {
    const views: TrayView[] = [];
    const saves: boolean[] = [];
    let changed = 0;
    const tray = new TrayModel({
      read,
      save: (enabled) => {
        saves.push(enabled);
        return save(enabled);
      },
      render: (view) => views.push(view),
      changed: () => {
        changed += 1;
      },
    });
    return { tray, views, saves, changed: () => changed };
  }

  it('pauses collection that is on, and tells the window', async () => {
    const { tray, views, saves, changed } = model(
      () => Promise.resolve(settings(true)),
      () => Promise.resolve(settings(false)),
    );
    await tray.refresh();
    await tray.switchTo(false);
    expect(saves).toEqual([false]);
    expect(tray.state).toBe('paused');
    expect(changed()).toBe(1);
    expect(views.map((view) => labels(view)[1])).toEqual([
      'Pause collection',
      '[Pause collection]',
      'Resume collection',
    ]);
  });

  it('resumes collection that is paused', async () => {
    const { tray, saves } = model(
      () => Promise.resolve(settings(false)),
      () => Promise.resolve(settings(true)),
    );
    await tray.refresh();
    await tray.switchTo(true);
    expect(saves).toEqual([true]);
    expect(tray.state).toBe('on');
  });

  it('sends nothing when collection is already as the item clicked says', async () => {
    // The menu was made while collecting; Settings paused collection while it was open.
    const { tray, saves } = model(() => Promise.resolve(settings(true)));
    await tray.refresh();
    tray.seen(settings(false));
    await tray.switchTo(false);
    expect(saves).toEqual([]);
    expect(tray.state).toBe('paused');
  });

  it('keeps the state and shows the error when the agent refuses the change', async () => {
    const { tray, views, changed } = model(() => Promise.resolve(settings(true)));
    await tray.refresh();
    await tray.switchTo(false);
    expect(tray.state).toBe('on');
    expect(changed()).toBe(0);
    expect(labels(views.at(-1) as TrayView)[1]).toBe(
      '(Could not change it: the agent is not running)',
    );
  });

  it.each([
    ['before the question is answered', settings(true, false)],
    ['while the agent does not answer', refused],
  ])('switches nothing %s', async (_when, read) => {
    const { tray, saves } = model(() => Promise.resolve(read));
    await tray.refresh();
    await tray.switchTo(true);
    await tray.switchTo(false);
    expect(saves).toEqual([]);
  });

  it('sends one change for two quick presses', async () => {
    const reply = later<SettingsResult>();
    const { tray, saves } = model(
      () => Promise.resolve(settings(true)),
      () => reply.promise,
    );
    await tray.refresh();
    const first = tray.switchTo(false);
    await tray.switchTo(false);
    reply.settle(settings(false));
    await first;
    expect(saves).toEqual([false]);
  });

  it('drops a read that started before a change the window made', async () => {
    const read = later<SettingsResult>();
    const { tray } = model(() => read.promise);
    const refreshing = tray.refresh();
    tray.seen(settings(false));
    read.settle(settings(true));
    await refreshing;
    expect(tray.state).toBe('paused');
  });

  it('drops a read that started before a change from the menu', async () => {
    let read = later<SettingsResult>();
    const { tray } = model(
      () => read.promise,
      () => Promise.resolve(settings(false)),
    );
    const first = tray.refresh();
    read.settle(settings(true));
    await first;
    read = later<SettingsResult>();
    const stale = tray.refresh();
    await tray.switchTo(false);
    read.settle(settings(true));
    await stale;
    expect(tray.state).toBe('paused');
  });

  it('takes what the window saved, but not a failed call', async () => {
    const { tray } = model(() => Promise.resolve(settings(true)));
    await tray.refresh();
    tray.seen(settings(false));
    expect(tray.state).toBe('paused');
    tray.seen(refused);
    expect(tray.state).toBe('paused');
  });

  it('does not show the same menu twice', async () => {
    const { tray, views } = model(() => Promise.resolve(settings(true)));
    await tray.refresh();
    await tray.refresh();
    expect(views).toHaveLength(1);
  });
});
