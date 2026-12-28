import { describe, expect, it } from 'vitest';
import {
  nothingCollected,
  TrayModel,
  trayProblems,
  trayState,
  trayView,
  trayWanted,
} from '../src/collection-tray';
import type { TrayInput, TrayProblem, TrayView } from '../src/collection-tray';
import type { CollectionInput, CollectionSettings, SettingsResult } from '../src/agent-settings';
import type { SetupResult } from '../src/dashboard-setup-protocol';
import { nextMidnight } from '../src/resume-label';
import type { AgentStatus, Connector } from '../src/agent-status';
import type { GrantName } from '../src/screen-grants';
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
      case 'submenu':
        return `${item.label} > ${labels({ ...view, items: item.items }).join(' | ')}`;
    }
  });
}

const problem = (
  kind: TrayProblem['kind'],
  text: string,
  action: TrayProblem['action'],
  actionLabel: string,
): TrayProblem => ({
  kind,
  text,
  action,
  actionLabel,
});

const agent = problem('agent', 'The agent does not answer', 'open-status', 'Open Status');
const unanswered = problem(
  'unanswered',
  'Nothing is collected until you choose',
  'choose',
  'Choose what to collect…',
);
const now = new Date(2026, 11, 15, 14, 0);
const pauseMenu = 'Pause collection > For 1 hour | Until tomorrow | Until I resume';

/** The input of a menu with nothing special: the state, no problems, no first read, no time. */
function input(state: TrayInput['state'], more: Partial<TrayInput> = {}): TrayInput {
  return {
    state,
    settings: null,
    problems: [],
    firstRead: null,
    firstReadCost: null,
    todayMinutes: null,
    idle: null,
    busy: false,
    error: null,
    now,
    ...more,
  };
}

/** A status of a running agent, with the fields a test sets. */
function running(more: Partial<Extract<AgentStatus, { state: 'running' }>> = {}): AgentStatus {
  return { state: 'running', version: '1', pid: 1, startAtLogin: 'registered', ...more };
}

const needs = (missing: GrantName[]) =>
  ({ state: 'needs_permission', samplesToday: 0, missing }) as const;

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
    [{ CONSTRUCT_TEST_RUN: '0' }, true],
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
    const view = trayView(input('on'));
    expect(view.paused).toBe(false);
    expect(view.attention).toBe(false);
    expect(view.tooltip).toBe('Construct: Collecting');
    expect(labels(view)).toEqual([
      '(Collecting)',
      pauseMenu,
      '-',
      'Open Construct',
      'Quit Construct',
    ]);
  });

  it('offers Resume while paused, with the icon paused', () => {
    const view = trayView(input('paused'));
    expect(view.paused).toBe(true);
    expect(labels(view).slice(0, 2)).toEqual(['(Collection paused)', 'Resume collection']);
  });

  it('leads to the window before the first-start question is answered', () => {
    const view = trayView(input('unanswered', { problems: [unanswered] }));
    expect(view.paused).toBe(true);
    expect(view.items[1]).toMatchObject({ kind: 'action', action: 'choose' });
  });

  it('has no switch while the agent does not answer', () => {
    const view = trayView(input('unknown', { problems: [agent] }));
    expect(view.paused).toBe(true);
    expect(view.attention).toBe(true);
    expect(labels(view)).toEqual([
      '(The agent does not answer)',
      'Open Status',
      '-',
      'Open Construct',
      'Quit Construct',
    ]);
  });

  it('keeps the switch from a second press while a change is on its way, and says why one failed', () => {
    expect(labels(trayView(input('on', { busy: true })))[1]).toBe(
      'Pause collection > [For 1 hour] | [Until tomorrow] | [Until I resume]',
    );
    expect(labels(trayView(input('on', { error: 'timeout' }))).slice(0, 3)).toEqual([
      '(Collecting)',
      '(Could not change it: timeout)',
      pauseMenu,
    ]);
  });
});

describe('trayProblems', () => {
  it('claude code that works is no problem', () => {
    expect(
      trayProblems(
        'on',
        running({
          chat: { harness: 'claude-code', label: 'Claude Code', result: 'works' },
          modelState: 'not_configured',
        }),
      ),
    ).toEqual([]);
  });

  it('lists a missing permission with the item that opens its pane', () => {
    expect(trayProblems('on', running({ screen: needs(['accessibility']) }))).toEqual([
      problem(
        'grant',
        'Accessibility is not allowed',
        'allow-accessibility',
        'Allow Accessibility…',
      ),
    ]);
  });

  it('lists a failed source, and a failed apps and websites collection', () => {
    const connector = { turns: 0, skipped: 0, unreadable: 0, notInstalled: false } as const;
    expect(
      trayProblems(
        'on',
        running({
          connectors: [
            { name: 'codex', state: 'failed', ...connector },
            { name: 'claude-code', state: 'off', ...connector },
          ],
          screen: { state: 'failed', samplesToday: 0, missing: [] },
        }),
      ),
    ).toEqual([
      problem('source', 'Codex cannot be read', 'open-status', 'Open Status'),
      problem('source', 'Apps and websites cannot be read', 'open-status', 'Open Status'),
    ]);
  });

  it.each([
    ['not_configured', false],
    ['key_rejected', true],
    ['configured', false],
    [undefined, false],
  ] as const)('with the own model and model state %s: a problem is %s', (modelState, listed) => {
    const status = running({
      chat: { harness: 'model', label: 'my model' },
      ...(modelState === undefined ? {} : { modelState }),
    });
    expect(trayProblems('on', status)).toEqual(
      listed
        ? [problem('chat', 'The chat has nothing to run on', 'open-settings', 'Set a model…')]
        : [],
    );
  });

  it.each([
    ['not installed', true],
    ['not signed in', true],
    ['does not start', true],
    ['works', false],
  ])('with Claude Code that says %s: a problem is %s', (result, listed) => {
    const status = running({ chat: { harness: 'claude-code', label: 'Claude Code', result } });
    expect(trayProblems('on', status)).toHaveLength(listed ? 1 : 0);
  });

  it('lists the agent that does not answer and the question not answered, first', () => {
    expect(trayProblems('unknown', null)).toEqual([agent]);
    expect(trayProblems('on', { state: 'stopped', reason: 'x', startAtLogin: 'unknown' })).toEqual([
      agent,
    ]);
    expect(trayProblems('unanswered', running({ screen: needs(['automation']) }))).toEqual([
      unanswered,
      problem('grant', 'Automation is not allowed', 'allow-automation', 'Allow Automation…'),
    ]);
  });
});

describe('trayView problems', () => {
  const many = [
    problem('grant', 'A is not allowed', 'allow-accessibility', 'Allow A…'),
    problem('grant', 'B is not allowed', 'allow-automation', 'Allow B…'),
    problem('source', 'C cannot be read', 'open-status', 'Open Status'),
    problem('source', 'D cannot be read', 'open-status', 'Open Status'),
    problem('source', 'E cannot be read', 'open-status', 'Open Status'),
  ];

  it('shows each problem as a line and its action', () => {
    const view = trayView(input('on', { problems: many.slice(0, 1) }));
    expect(labels(view).slice(0, 3)).toEqual(['(Collecting)', '(A is not allowed)', 'Allow A…']);
    expect(view.tooltip).toBe('Construct: Collecting. A is not allowed');
  });

  it('shows three problems and then how many more, leading to Status', () => {
    const view = trayView(input('on', { problems: many }));
    expect(labels(view).slice(0, 8)).toEqual([
      '(Collecting)',
      '(A is not allowed)',
      'Allow A…',
      '(B is not allowed)',
      'Allow B…',
      '(C cannot be read)',
      'Open Status',
      'and 2 more',
    ]);
    expect(view.items[7]).toMatchObject({ action: 'open-status' });
  });

  it('marks the icon while there is a problem, and only then', () => {
    expect(trayView(input('on', { problems: many.slice(0, 1) })).attention).toBe(true);
    expect(trayView(input('on')).attention).toBe(false);
    expect(trayView(input('paused')).attention).toBe(false);
    expect(trayView(input('paused', { problems: many.slice(0, 1) })).attention).toBe(true);
  });

  it('gives a problem the state line says no place among the three, and does not count it', () => {
    const view = trayView(input('unanswered', { problems: [unanswered, ...many.slice(0, 3)] }));
    expect(labels(view).slice(0, 8)).toEqual([
      '(Not collecting until you choose what to collect)',
      '(A is not allowed)',
      'Allow A…',
      '(B is not allowed)',
      'Allow B…',
      '(C cannot be read)',
      'Open Status',
      'Choose what to collect…',
    ]);
    expect(labels(view).join()).not.toContain('more');
    const unknown = trayView(input('unknown', { problems: [agent, ...many] }));
    expect(labels(unknown).slice(0, 9)).toEqual([
      '(The agent does not answer)',
      'Open Status',
      '(A is not allowed)',
      'Allow A…',
      '(B is not allowed)',
      'Allow B…',
      '(C cannot be read)',
      'Open Status',
      'and 2 more',
    ]);
  });

  it('tells a problem the state line says by its kind, not by its words', () => {
    const view = trayView(
      input('unknown', { problems: [{ ...agent, text: 'The agent is silent' }] }),
    );
    expect(labels(view).slice(0, 2)).toEqual(['(The agent does not answer)', 'Open Status']);
  });

  it('says what the state line says only once, and still marks the icon', () => {
    const view = trayView(input('unanswered', { problems: [unanswered] }));
    expect(labels(view).slice(0, 2)).toEqual([
      '(Not collecting until you choose what to collect)',
      'Choose what to collect…',
    ]);
    expect(view.attention).toBe(true);
    expect(view.tooltip).toBe('Construct: Not collecting until you choose what to collect');
  });
});

describe('trayView of a pause', () => {
  const timed = (resumeAt: number, refused: string | null = null) =>
    ({
      ...settings(false),
      collection: { ...settings(false).collection, resumeAt },
      resumeRefused: refused,
    }) as SettingsResult;

  it('says until when a timed pause lasts, with the other pauses still offered', () => {
    const at = new Date(2026, 11, 15, 15, 0).getTime();
    const view = trayView(input('paused', { settings: timed(at) }));
    expect(labels(view).slice(0, 3)).toEqual([
      '(Collection paused until 15:00)',
      'Resume collection',
      'Pause collection > Until tomorrow | Until I resume',
    ]);
  });

  it('offers no pause until tomorrow while paused until tomorrow', () => {
    const at = new Date(2026, 11, 16, 0, 0).getTime();
    const view = trayView(input('paused', { settings: timed(at) }));
    expect(labels(view).slice(0, 3)).toEqual([
      '(Collection paused until tomorrow at 00:00)',
      'Resume collection',
      'Pause collection > For 1 hour | Until I resume',
    ]);
  });

  it('says only that it is paused when there is no time', () => {
    const view = trayView(input('paused', { settings: settings(false) }));
    expect(labels(view).slice(0, 3)).toEqual(['(Collection paused)', 'Resume collection', '-']);
  });

  it('says it is resuming once the time passed, with the reason when refused', () => {
    const at = new Date(2026, 11, 15, 13, 0).getTime();
    expect(labels(trayView(input('resuming', { settings: timed(at) }))).slice(0, 2)).toEqual([
      '(Resuming collection…)',
      'Resume collection',
    ]);
    const refusedView = trayView(
      input('resuming', { settings: timed(at, 'the key is rejected'), now: new Date(at + 90_000) }),
    );
    expect(labels(refusedView)[0]).toBe('(Resuming collection… the key is rejected)');
    expect(refusedView.paused).toBe(true);
  });

  it('lets the person cancel a resume that is overdue, by pausing until they resume', () => {
    const at = new Date(2026, 11, 15, 13, 0).getTime();
    expect(labels(trayView(input('resuming', { settings: timed(at) }))).slice(0, 3)).toEqual([
      '(Resuming collection…)',
      'Resume collection',
      'Pause collection > Until I resume',
    ]);
  });

  it('says the day of a pause that ends after tomorrow', () => {
    const at = new Date(2026, 11, 21, 9, 0).getTime();
    expect(labels(trayView(input('paused', { settings: timed(at) })))[0]).toBe(
      '(Collection paused until Mon 21 Dec at 09:00)',
    );
  });

  it('keeps the reason back until the resume is a minute overdue', () => {
    const at = new Date(2026, 11, 15, 13, 0).getTime();
    const early = trayView(
      input('resuming', { settings: timed(at, 'the key is rejected'), now: new Date(at + 30_000) }),
    );
    expect(labels(early)[0]).toBe('(Resuming collection…)');
  });
});

describe('trayView first read and today', () => {
  const read = (state: 'writing_files' | 'reading_and_building' | 'idle' | 'done') => ({
    state,
    sessions: 0,
    textBytes: 0,
    sent: 0,
    received: 0,
  });

  it('shows the first read and hides today while it runs', () => {
    const view = trayView(
      input('on', { firstRead: read('reading_and_building'), todayMinutes: 200 }),
    );
    expect(labels(view)).toContain('(Reading your history: 66%)');
    expect(labels(view).some((label) => label.startsWith('Today'))).toBe(false);
    expect(labels(trayView(input('on', { firstRead: read('writing_files') })))).toContain(
      '(Reading your history: 33%)',
    );
  });

  it('shows what the first read has used under its progress, and only while it runs', () => {
    const firstReadCost = {
      kind: 'used',
      phase: 'running',
      tokensIn: 1200,
      tokensOut: 30,
      usd: 0.07,
    } as const;
    const view = trayView(input('on', { firstRead: read('reading_and_building'), firstReadCost }));
    expect(labels(view)).toContain('(Used so far: 1,200 tokens in, 30 out, $0.07 at API prices.)');
    const idle = trayView(input('on', { firstRead: read('idle'), firstReadCost }));
    expect(labels(idle).some((label) => label.includes('Used so far'))).toBe(false);
  });

  it.each([
    { kind: 'nothing' },
    { kind: 'estimate', prompts: 126, tokensIn: 3_024_000, tokensOut: 56_700, usd: 7.56 },
  ] as const)(
    'says nothing of the $kind of the earlier prompts while the setup reads the sessions',
    (firstReadCost) => {
      const view = trayView(input('on', { firstRead: read('writing_files'), firstReadCost }));
      expect(labels(view)).toContain('(Reading your history: 33%)');
      expect(labels(view).some((label) => /costs nothing|Estimate/.test(label))).toBe(false);
    },
  );

  it.each(['idle', 'done'] as const)('shows nothing of a first read that is %s', (state) => {
    const view = trayView(input('on', { firstRead: read(state), todayMinutes: 200 }));
    expect(labels(view).some((label) => label.includes('history'))).toBe(false);
    expect(labels(view)).toContain('Today: 3 h 20 min tracked');
  });

  it('shows today when there is time, as an item that opens My tracker', () => {
    const view = trayView(input('on', { todayMinutes: 200 }));
    expect(view.items).toContainEqual({
      kind: 'action',
      action: 'open-tracker',
      label: 'Today: 3 h 20 min tracked',
      enabled: true,
    });
    for (const none of [0, null]) {
      expect(labels(trayView(input('on', { todayMinutes: none }))).join()).not.toContain('Today');
    }
  });

  it('offers the three pauses while collecting', () => {
    const menu = trayView(input('on')).items.find((item) => item.kind === 'submenu');
    expect(menu).toMatchObject({ label: 'Pause collection' });
    expect(
      menu?.kind === 'submenu' &&
        menu.items.map((item) => (item.kind === 'action' ? item.action : item.kind)),
    ).toEqual(['pause-hour', 'pause-tomorrow', 'pause']);
  });
});

describe('nothingCollected', () => {
  /** Settings with collection on and only the switches given on. */
  const only = (on: Partial<CollectionSettings>, supportsScreen = true): SettingsResult => {
    const base = settings(true);
    return {
      ...base,
      supportsScreen,
      collection: {
        enabled: true,
        claudeCode: false,
        codex: false,
        chatgpt: false,
        claudeApp: false,
        screen: false,
        ...on,
      },
    };
  };
  const tool = (name: string, notInstalled: boolean): Connector => ({
    name,
    state: 'collecting',
    turns: 0,
    skipped: 0,
    unreadable: 0,
    notInstalled,
  });

  it('says every source is off when no switch is on, whatever the status', () => {
    expect(nothingCollected(only({}), null)).toBe('all_off');
    expect(nothingCollected(only({}), running())).toBe('all_off');
  });

  it('takes apps and websites as off where this system cannot collect them', () => {
    expect(nothingCollected(only({ screen: true }, false), null)).toBe('all_off');
    expect(nothingCollected(only({ screen: true }), null)).toBeNull();
  });

  it('says no chosen app is installed when every tool switched on is missing', () => {
    const status = running({
      connectors: [tool('chatgpt', true), tool('claude-code', false), tool('codex', false)],
    });
    expect(nothingCollected(only({ chatgpt: true }), status)).toBe('none_installed');
    expect(
      nothingCollected(
        only({ chatgpt: true, claudeApp: true }),
        running({ connectors: [tool('chatgpt', true), tool('claude-app', true)] }),
      ),
    ).toBe('none_installed');
  });

  it('says nothing while one source switched on can collect', () => {
    const status = running({ connectors: [tool('chatgpt', true), tool('claude-code', false)] });
    expect(nothingCollected(only({ chatgpt: true, claudeCode: true }), status)).toBeNull();
    // Apps and websites need no app installed; a missing permission is a problem of its own.
    expect(nothingCollected(only({ chatgpt: true, screen: true }), status)).toBeNull();
  });

  it('does not guess what is installed without a status that names the tool', () => {
    expect(nothingCollected(only({ chatgpt: true }), null)).toBeNull();
    expect(nothingCollected(only({ chatgpt: true }), running())).toBeNull();
    expect(nothingCollected(only({ chatgpt: true }), running({ connectors: [] }))).toBeNull();
    expect(
      nothingCollected(only({ chatgpt: true }), {
        state: 'stopped',
        reason: 'no socket',
        startAtLogin: 'unknown',
      }),
    ).toBeNull();
  });

  it('says nothing without settings', () => {
    expect(nothingCollected(null, null)).toBeNull();
    expect(nothingCollected(refused, null)).toBeNull();
  });
});

describe('trayView of collection that collects nothing', () => {
  it('says why, leads to the switches in Settings, and shows the icon paused', () => {
    const view = trayView(input('on', { idle: 'all_off' }));
    expect(view.paused).toBe(true);
    expect(view.attention).toBe(false);
    expect(view.tooltip).toBe('Construct: Nothing is collected: every source is off');
    expect(labels(view)).toEqual([
      '(Nothing is collected: every source is off)',
      'Choose what to collect…',
      pauseMenu,
      '-',
      'Open Construct',
      'Quit Construct',
    ]);
    expect(view.items[1]).toEqual({
      kind: 'action',
      action: 'open-settings',
      label: 'Choose what to collect…',
      enabled: true,
    });
  });

  it('says when no app switched on is installed', () => {
    const view = trayView(input('on', { idle: 'none_installed' }));
    expect(labels(view)[0]).toBe('(Nothing is collected: no app you chose is installed)');
    expect(view.paused).toBe(true);
  });

  it('keeps the problems and today, after the way to the switches', () => {
    const failed = problem('source', 'Codex cannot be read', 'open-status', 'Open Status');
    const view = trayView(input('on', { idle: 'all_off', problems: [failed], todayMinutes: 30 }));
    expect(view.attention).toBe(true);
    expect(labels(view).slice(0, 5)).toEqual([
      '(Nothing is collected: every source is off)',
      'Choose what to collect…',
      '(Codex cannot be read)',
      'Open Status',
      'Today: 30 min tracked',
    ]);
  });

  it.each(['paused', 'resuming', 'unanswered', 'unknown'] as const)(
    'says what it says without it while %s',
    (state) => {
      expect(trayView(input(state, { idle: 'all_off' }))).toEqual(trayView(input(state)));
    },
  );
});

describe('TrayModel', () => {
  const stopped: AgentStatus = { state: 'stopped', reason: 'no socket', startAtLogin: 'unknown' };

  function model(
    read: () => Promise<SettingsResult>,
    save: (input: CollectionInput) => Promise<SettingsResult> = () => Promise.resolve(refused),
    more: {
      readStatus?: () => Promise<AgentStatus>;
      readSetup?: () => Promise<SetupResult>;
      readToday?: () => Promise<number | null>;
    } = {},
  ) {
    const views: TrayView[] = [];
    const saves: CollectionInput[] = [];
    let changed = 0;
    const tray = new TrayModel({
      read,
      readStatus: more.readStatus ?? (() => Promise.resolve(running())),
      readSetup: more.readSetup ?? (() => Promise.resolve({ ok: false, error: 'none' })),
      readFirstReadCost: () => Promise.resolve({ ok: false, error: 'none' }),
      readToday: more.readToday ?? (() => Promise.resolve(null)),
      save: (input) => {
        saves.push(input);
        return save(input);
      },
      render: (view) => views.push(view),
      changed: () => {
        changed += 1;
      },
      now: () => now,
    });
    return { tray, views, saves, changed: () => changed };
  }

  const withResume = (resumeAt?: number): SettingsResult => {
    const base = settings(false);
    return {
      ...base,
      collection: { ...base.collection, ...(resumeAt !== undefined && { resumeAt }) },
    };
  };

  it('pauses collection that is on until resumed, and tells the window', async () => {
    const { tray, views, saves, changed } = model(
      () => Promise.resolve(settings(true)),
      () => Promise.resolve(settings(false)),
    );
    await tray.refresh();
    await tray.pause('indefinitely');
    expect(saves).toEqual([{ enabled: false }]);
    expect(tray.state).toBe('paused');
    expect(changed()).toBe(1);
    expect(views.map((view) => labels(view)[1])).toEqual([
      pauseMenu,
      'Pause collection > [For 1 hour] | [Until tomorrow] | [Until I resume]',
      'Resume collection',
    ]);
  });

  it('pauses for an hour from now', async () => {
    const { tray, saves } = model(
      () => Promise.resolve(settings(true)),
      () => Promise.resolve(withResume(now.getTime() + 3_600_000)),
    );
    await tray.refresh();
    await tray.pause('hour');
    expect(saves).toEqual([{ enabled: false, resumeAt: new Date(2026, 11, 15, 15, 0).getTime() }]);
    expect(tray.state).toBe('paused');
  });

  it('pauses until the next midnight', async () => {
    const { tray, saves } = model(
      () => Promise.resolve(settings(true)),
      () => Promise.resolve(withResume(nextMidnight(now))),
    );
    await tray.refresh();
    await tray.pause('tomorrow');
    expect(saves).toEqual([{ enabled: false, resumeAt: nextMidnight(now) }]);
  });

  it('changes a timed pause to one until resumed', async () => {
    const { tray, saves } = model(
      () => Promise.resolve(withResume(now.getTime() + 3_600_000)),
      () => Promise.resolve(withResume()),
    );
    await tray.refresh();
    await tray.pause('indefinitely');
    expect(saves).toEqual([{ enabled: false }]);
  });

  it('resumes collection that is paused, or is resuming', async () => {
    const { tray, saves } = model(
      () => Promise.resolve(withResume(now.getTime() - 1000)),
      () => Promise.resolve(settings(true)),
    );
    await tray.refresh();
    expect(tray.state).toBe('resuming');
    await tray.resume();
    expect(saves).toEqual([{ enabled: true }]);
    expect(tray.state).toBe('on');
  });

  it('sends no timed pause from a menu made while collecting, once collection is paused without a time', async () => {
    // The menu was made while collecting; Delete everything paused collection while it was open.
    const { tray, saves } = model(() => Promise.resolve(settings(true)));
    await tray.refresh();
    tray.seen(settings(false));
    await tray.pause('hour');
    await tray.pause('tomorrow');
    expect(saves).toEqual([]);
    expect(tray.state).toBe('paused');
  });

  it('sends no resume from a menu made while paused, once collection is on', async () => {
    const { tray, saves } = model(() => Promise.resolve(settings(false)));
    await tray.refresh();
    tray.seen(settings(true));
    await tray.resume();
    expect(saves).toEqual([]);
  });

  it('changes a timed pause to another time', async () => {
    const { tray, saves } = model(
      () => Promise.resolve(withResume(now.getTime() + 3_600_000)),
      () => Promise.resolve(withResume(nextMidnight(now))),
    );
    await tray.refresh();
    await tray.pause('tomorrow');
    expect(saves).toEqual([{ enabled: false, resumeAt: nextMidnight(now) }]);
  });

  it('cancels an overdue resume by pausing until resumed, and offers no timed pause then', async () => {
    const { tray, saves } = model(
      () => Promise.resolve(withResume(now.getTime() - 1000)),
      () => Promise.resolve(withResume()),
    );
    await tray.refresh();
    expect(tray.state).toBe('resuming');
    await tray.pause('hour');
    expect(saves).toEqual([]);
    await tray.pause('indefinitely');
    expect(saves).toEqual([{ enabled: false }]);
  });

  it('keeps the state and shows the error when the agent refuses the change', async () => {
    const { tray, views, changed } = model(() => Promise.resolve(settings(true)));
    await tray.refresh();
    await tray.pause('indefinitely');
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
    await tray.resume();
    await tray.pause('indefinitely');
    expect(saves).toEqual([]);
  });

  it('sends one change for two quick presses', async () => {
    const reply = later<SettingsResult>();
    const { tray, saves } = model(
      () => Promise.resolve(settings(true)),
      () => reply.promise,
    );
    await tray.refresh();
    const first = tray.pause('indefinitely');
    await tray.pause('indefinitely');
    reply.settle(settings(false));
    await first;
    expect(saves).toEqual([{ enabled: false }]);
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
    await tray.pause('indefinitely');
    read.settle(settings(true));
    await stale;
    expect(tray.state).toBe('paused');
  });

  it('takes what the window saved', async () => {
    const { tray } = model(() => Promise.resolve(settings(true)));
    await tray.refresh();
    tray.seen(settings(false));
    expect(tray.state).toBe('paused');
  });

  it('does not show the same menu twice', async () => {
    const { tray, views } = model(() => Promise.resolve(settings(true)));
    await tray.refresh();
    await tray.refresh();
    expect(views).toHaveLength(1);
  });

  it('a status read that fails twice in a row shows the agent problem, once does not', async () => {
    let fail = true;
    const { tray, views } = model(() => Promise.resolve(settings(true)), undefined, {
      readStatus: () => (fail ? Promise.reject(new Error('boom')) : Promise.resolve(running())),
    });
    await tray.refresh();
    expect(labels(views.at(-1) as TrayView)).not.toContain('(The agent does not answer)');
    await tray.refresh();
    expect(labels(views.at(-1) as TrayView).slice(0, 3)).toEqual([
      '(Collecting)',
      '(The agent does not answer)',
      'Open Status',
    ]);
    fail = false;
    await tray.refresh();
    expect(labels(views.at(-1) as TrayView)).not.toContain('(The agent does not answer)');
    fail = true;
    await tray.refresh();
    expect(labels(views.at(-1) as TrayView)).not.toContain('(The agent does not answer)');
  });

  it('keeps what the last status said through one slow status read', async () => {
    const reads = [running({ screen: needs(['accessibility']) }), stopped];
    const { tray, views } = model(() => Promise.resolve(settings(true)), undefined, {
      readStatus: () => Promise.resolve(reads.shift() ?? stopped),
    });
    await tray.refresh();
    await tray.refresh();
    expect(labels(views.at(-1) as TrayView).slice(0, 3)).toEqual([
      '(Collecting)',
      '(Accessibility is not allowed)',
      'Allow Accessibility…',
    ]);
  });

  it('a status of an agent that is not running shows the agent problem from the second read', async () => {
    const { tray, views } = model(() => Promise.resolve(settings(true)), undefined, {
      readStatus: () => Promise.resolve(stopped),
    });
    await tray.refresh();
    await tray.refresh();
    expect(labels(views.at(-1) as TrayView)).toContain('(The agent does not answer)');
  });

  it('shows the agent problem at once when the settings read fails as well', async () => {
    const { tray, views } = model(() => Promise.resolve(refused), undefined, {
      readStatus: () => Promise.resolve(stopped),
    });
    await tray.refresh();
    const view = views.at(-1) as TrayView;
    expect(labels(view).slice(0, 2)).toEqual(['(The agent does not answer)', 'Open Status']);
    expect(view.attention).toBe(true);
  });

  it('shows the progress of the first read', async () => {
    const { tray, views } = model(() => Promise.resolve(settings(true)), undefined, {
      readSetup: () =>
        Promise.resolve({
          ok: true,
          status: {
            state: 'reading_and_building',
            sessions: 0,
            textBytes: 0,
            sent: 0,
            received: 0,
          },
        } as unknown as SetupResult),
    });
    await tray.refresh();
    expect(labels(views.at(-1) as TrayView).some((label) => label.startsWith('(Reading'))).toBe(
      true,
    );
  });

  it('shows today from its own read', async () => {
    const { tray, views } = model(() => Promise.resolve(settings(true)), undefined, {
      readToday: () => Promise.resolve(95),
    });
    await tray.refresh();
    expect(labels(views.at(-1) as TrayView).some((label) => label.startsWith('Today'))).toBe(false);
    await tray.refreshToday();
    expect(labels(views.at(-1) as TrayView).some((label) => label.startsWith('Today'))).toBe(true);
  });

  it('says nothing is collected when the only tool switched on is not installed', async () => {
    const base = settings(true);
    const chatgptOnly: SettingsResult = {
      ...base,
      collection: { ...base.collection, claudeCode: false, codex: false, chatgpt: true },
    };
    const chatgpt: Connector = {
      name: 'chatgpt',
      state: 'collecting',
      turns: 0,
      skipped: 0,
      unreadable: 0,
      notInstalled: true,
    };
    const { tray, views } = model(() => Promise.resolve(chatgptOnly), undefined, {
      readStatus: () => Promise.resolve(running({ connectors: [chatgpt] })),
    });
    await tray.refresh();
    const view = views.at(-1) as TrayView;
    expect(labels(view)[0]).toBe('(Nothing is collected: no app you chose is installed)');
    expect(view.paused).toBe(true);
  });

  it('tells the window when a refresh finds collection back on by itself', async () => {
    let next = withResume(now.getTime() - 1000);
    const { tray, changed } = model(() => Promise.resolve(next));
    await tray.refresh();
    expect(changed()).toBe(0);
    next = settings(true);
    await tray.refresh();
    expect(changed()).toBe(1);
  });

  it('tells the window when a refresh finds the resume refused, or no longer refused', async () => {
    const overdue = withResume(now.getTime() - 120_000);
    let next: SettingsResult = overdue;
    const { tray, changed } = model(() => Promise.resolve(next));
    await tray.refresh();
    next = { ...overdue, resumeRefused: 'the Construct host is not ready yet' } as SettingsResult;
    await tray.refresh();
    expect(changed()).toBe(1);
    next = overdue;
    await tray.refresh();
    expect(changed()).toBe(2);
  });

  it('tells the window of a resume that happened while a read failed', async () => {
    let next: SettingsResult = withResume(now.getTime() - 1000);
    const { tray, changed } = model(() => Promise.resolve(next));
    await tray.refresh();
    next = refused;
    await tray.refresh();
    next = settings(true);
    await tray.refresh();
    expect(changed()).toBe(1);
  });

  it('does not tell the window when a refresh finds nothing changed', async () => {
    const { tray, changed } = model(() => Promise.resolve(withResume(now.getTime() + 1000)));
    await tray.refresh();
    await tray.refresh();
    expect(changed()).toBe(0);
  });
});
