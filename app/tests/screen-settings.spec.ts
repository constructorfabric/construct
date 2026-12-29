import type { ElectronApplication, Page } from '@playwright/test';
import { settingsReply as sharedSettingsReply } from './dashboard-shared';
import type { StandInReads } from './dashboard-shared';
import { expect, openSettings, recordOpenedLinks, test, withStandIn } from './fixtures';
import type { Session } from './fixtures';
import { screenshotBothThemes } from './screenshots';

// The page asks for the status every 3 seconds.
const pollDeadlineMs = 10_000;

type GrantState = 'granted' | 'denied' | 'not_asked' | 'browser_not_running';

interface Agent {
  supported: boolean;
  enabled: boolean;
  screen: boolean;
  grants: {
    name: string;
    state: GrantState;
    browsers?: { name: string; state: GrantState }[];
  }[];
  reads: StandInReads;
  readonly lines: string[];
}

function newAgent(overrides: Partial<Agent> = {}): Agent {
  return {
    supported: true,
    enabled: true,
    screen: false,
    grants: [
      { name: 'accessibility', state: 'granted' },
      { name: 'screen_recording', state: 'denied' },
      { name: 'automation', state: 'browser_not_running' },
      { name: 'input_monitoring', state: 'granted' },
    ],
    reads: { apps: [], hosts: [] },
    lines: [],
    ...overrides,
  };
}

function settingsReply(agent: Agent): string {
  return sharedSettingsReply(
    agent.enabled,
    { supported: agent.supported, on: agent.screen },
    false,
    undefined,
    agent.reads,
  );
}

function reply(agent: Agent, line: string): string {
  agent.lines.push(line);
  if (line === 'settings-get') {
    return settingsReply(agent);
  }
  if (line.startsWith('settings-set ')) {
    const change = JSON.parse(line.slice('settings-set '.length)) as {
      collection?: { enabled?: boolean; screen?: boolean };
      reads?: {
        apps?: { bundle_id: string; name?: string; on?: boolean; chats?: string[] }[];
        hosts?: { host: string; on?: boolean; chats?: string[] }[];
      };
    };
    agent.enabled = change.collection?.enabled ?? agent.enabled;
    agent.screen = change.collection?.screen ?? agent.screen;
    for (const update of change.reads?.apps ?? []) {
      const app = agent.reads.apps.find((a) => a.bundle_id === update.bundle_id);
      if (app !== undefined) {
        Object.assign(app, { on: update.on ?? app.on, chats: update.chats ?? app.chats });
      }
    }
    for (const update of change.reads?.hosts ?? []) {
      const host = agent.reads.hosts.find((h) => h.host === update.host);
      if (host !== undefined) {
        Object.assign(host, { on: update.on ?? host.on, chats: update.chats ?? host.chats });
      }
    }
    return settingsReply(agent);
  }
  if (line === 'dashboard-setup-status') {
    return JSON.stringify({ state: 'idle', sessions: 0, text_bytes: 0, sent: 0, received: 0 });
  }
  return JSON.stringify({
    status: 'running',
    version: '0.1.0',
    pid: 42,
    model: 'example-model',
    screen: {
      state: agent.screen ? 'needs_permission' : 'off',
      samples_today: 0,
      grants: agent.grants,
    },
  });
}

/** Answers the window's calls with `agent` and opens the Settings page. */
async function withAgent(
  session: Session,
  agent: Agent,
  check: (page: Page, app: ElectronApplication) => Promise<void>,
): Promise<void> {
  await withStandIn(
    session,
    (line) => reply(agent, line),
    async (page, app) => {
      await openSettings(page, 'Connection');
      await check(page, app);
    },
  );
}

/** Each grant the page knows: its name, its sentence and the pane its button opens. */
const rows = [
  {
    name: 'accessibility',
    title: 'Accessibility',
    sentence: 'Lets the app read and keep the text of the window in front.',
    pane: 'Privacy_Accessibility',
  },
  {
    name: 'screen_recording',
    title: 'Screen recording',
    sentence: 'Lets the app read the titles of the windows of other apps.',
    pane: 'Privacy_ScreenCapture',
  },
  {
    name: 'automation',
    title: 'Automation',
    sentence: 'Lets the app ask your browser for the title and address of the open tab.',
    pane: 'Privacy_Automation',
  },
  {
    name: 'input_monitoring',
    title: 'Input monitoring',
    sentence: 'Lets the app tell when the keyboard or the mouse was last used.',
    pane: 'Privacy_ListenEvent',
  },
] as const;

const screen = (page: Page) => page.getByRole('switch', { name: 'Apps and websites' });
const grantState = (page: Page, name: string) => page.locator(`#screen-grant-${name}-state`);

test('the screen switch follows the local agent’s capability and starts off', async ({ page }) => {
  // A macOS worker can supply screen signals. The stand-in below always covers unsupported hosts.
  const result = await page.evaluate(() => window.constructAgent.getSettings());
  if (!result.ok) throw new Error(result.error);
  await openSettings(page, 'Connection');
  await expect(page.getByRole('switch', { name: 'Claude Code' })).toBeVisible();
  if (result.supportsScreen) {
    await expect(screen(page)).toBeVisible();
    await expect(screen(page)).not.toBeChecked();
  } else {
    await expect(screen(page)).toHaveCount(0);
    await expect(page.getByText('Apps and websites')).toHaveCount(0);
  }
  await expect(page.locator('#screen-grants')).toHaveCount(0);
});

test('a stand-in agent that does not support it shows nothing of it either', async ({
  session,
}) => {
  await withAgent(session, newAgent({ supported: false, screen: true }), async (page) => {
    await expect(page.getByRole('switch', { name: 'Codex' })).toBeVisible();
    await expect(screen(page)).toHaveCount(0);
    await expect(page.locator('#screen-grants')).toHaveCount(0);
  });
});

test('the switch is off by default and shows no permissions until it is turned on', async ({
  session,
}) => {
  const agent = newAgent();
  await withAgent(session, agent, async (page) => {
    await expect(screen(page)).toBeVisible();
    await expect(screen(page)).not.toBeChecked();
    await expect(page.locator('#screen-grants')).toHaveCount(0);

    await screen(page).click();
    await expect(screen(page)).toBeChecked();
    expect(agent.lines).toContain('settings-set {"collection":{"screen":true}}');
    await expect(page.locator('#screen-grants')).toBeVisible();

    await screen(page).click();
    await expect(screen(page)).not.toBeChecked();
    await expect(page.locator('#screen-grants')).toHaveCount(0);
  });
});

test('the switch follows the master switch: off under it, and kept for when it is on again', async ({
  session,
}) => {
  await withAgent(session, newAgent({ screen: true }), async (page) => {
    await expect(screen(page)).toBeChecked();
    await page.getByRole('switch', { name: 'Collect from my coding tools' }).click();
    await expect(screen(page)).not.toBeChecked();
    await expect(screen(page)).toBeDisabled();
    await expect(page.locator('#screen-grants')).toHaveCount(0);

    await page.getByRole('switch', { name: 'Collect from my coding tools' }).click();
    await expect(screen(page)).toBeChecked();
    await expect(page.locator('#screen-grants')).toBeVisible();
  });
});

test('each grant shows its state in words, one sentence on what it reads and a button', async ({
  session,
}) => {
  await withAgent(session, newAgent({ screen: true }), async (page) => {
    await expect(grantState(page, 'accessibility')).toHaveText('Allowed');
    await expect(grantState(page, 'screen_recording')).toHaveText('Not allowed');
    await expect(grantState(page, 'automation')).toHaveText('Browser not running');
    for (const row of rows) {
      await expect(page.locator(`#screen-grant-${row.name}`)).toContainText(row.sentence);
      await expect(page.locator(`#screen-grant-${row.name}-open`)).toHaveText(
        'Open System Settings',
      );
      await expect(
        page.getByRole('button', { name: `Open System Settings: ${row.title}` }),
      ).toBeVisible();
    }
    // The section at the top of the window, so the screenshot shows the section and not the form above it.
    await page.locator('#collection-section-title').evaluate((heading) => {
      heading.scrollIntoView({ block: 'start' });
    });
    await screenshotBothThemes(page, 'screen-settings-grants');
  });
});

test('a permission row wraps in a narrow place and keeps its text wide', async ({ session }) => {
  await withAgent(session, newAgent({ screen: true }), async (page) => {
    const row = page.locator('#screen-grant-accessibility');
    // The place the rows get when the chat dock takes the side of the window.
    await row.evaluate((element) => {
      (element.parentElement as HTMLElement).style.maxWidth = '22rem';
    });
    const box = await row.evaluate((element) => {
      const text = element.firstElementChild as HTMLElement;
      const button = element.querySelector('button') as HTMLElement;
      const bounds = element.getBoundingClientRect();
      return {
        row: bounds.width,
        text: text.getBoundingClientRect().width,
        buttonRight: button.getBoundingClientRect().right,
        rowRight: bounds.right,
      };
    });
    // The text keeps most of the row, and the button stays inside it.
    expect(box.text).toBeGreaterThan(box.row * 0.6);
    expect(box.buttonRight).toBeLessThanOrEqual(box.rowRight + 1);
  });
});

test('the browsers of the automation grant are listed in its row, under its state', async ({
  session,
}) => {
  const grants = [
    { name: 'accessibility', state: 'granted' as const },
    {
      name: 'automation',
      state: 'granted' as const,
      browsers: [
        { name: 'Chrome', state: 'granted' as const },
        { name: 'Safari', state: 'denied' as const },
      ],
    },
  ];
  await withAgent(session, newAgent({ screen: true, grants }), async (page) => {
    const list = page.locator('#screen-grant-automation-browsers');
    await expect(grantState(page, 'automation')).toHaveText('Allowed');
    await expect(list.locator('li')).toHaveText(['ChromeAllowed', 'SafariNot allowed']);
    for (const width of ['none', '22rem']) {
      const box = await page.locator('#screen-grant-automation').evaluate((row, maxWidth) => {
        (row.parentElement as HTMLElement).style.maxWidth = maxWidth;
        const bounds = (selector: string) =>
          (row.querySelector(selector) as HTMLElement).getBoundingClientRect();
        return {
          row: row.getBoundingClientRect(),
          name: bounds('p'),
          state: bounds('#screen-grant-automation-state'),
          list: bounds('#screen-grant-automation-browsers'),
          browser: bounds('#screen-grant-automation-browsers li'),
        };
      }, width);
      // The row's own state stays on the line of its name, and the browsers come after it.
      expect(box.state.bottom).toBeLessThanOrEqual(box.list.top);
      expect(box.browser.left).toBeGreaterThan(box.name.left);
      expect(box.list.right).toBeLessThanOrEqual(box.row.right + 1);
      expect(box.list.bottom).toBeLessThanOrEqual(box.row.bottom + 1);
    }
    const row = page.locator('#screen-grant-automation');
    await row.evaluate((element) => {
      (element.parentElement as HTMLElement).style.maxWidth = 'none';
    });
    // The section opens with an animation, so the row is scrolled to again until it shows whole.
    await expect(async () => {
      await row.scrollIntoViewIfNeeded();
      await expect(row).toBeInViewport({ ratio: 1, timeout: 500 });
    }).toPass();
    await screenshotBothThemes(page, 'screen-settings-automation-browsers');
  });
});

test('a grant that was not asked yet says so, and has no button while its pane is empty', async ({
  session,
}) => {
  const grants = [
    { name: 'accessibility', state: 'not_asked' as const },
    {
      name: 'automation',
      state: 'not_asked' as const,
      browsers: [
        { name: 'Chrome', state: 'not_asked' as const },
        { name: 'Safari', state: 'not_asked' as const },
      ],
    },
  ];
  await withAgent(session, newAgent({ screen: true, grants }), async (page) => {
    await expect(grantState(page, 'accessibility')).toHaveText('Not asked yet');
    await expect(grantState(page, 'accessibility')).toHaveAttribute('data-state', 'not_asked');
    await expect(page.locator('#screen-grant-accessibility')).toContainText(
      'In System Settings, turn on "construct-agent" in the list.',
    );
    await expect(
      page.getByRole('button', { name: 'Open System Settings: Accessibility' }),
    ).toBeVisible();
    // macOS lists the agent under Automation only once it asked for a browser.
    await expect(grantState(page, 'automation')).toHaveText('Not asked yet');
    await expect(page.locator('#screen-grant-automation')).toContainText(
      'macOS asks when Chrome or Safari is next in front, once Accessibility is allowed. Choose Allow.',
    );
    await expect(page.locator('#screen-grant-automation-open')).toHaveCount(0);
    await expect(page.locator('#screen-grant-automation-browsers li')).toHaveText([
      'ChromeNot asked yet',
      'SafariNot asked yet',
    ]);
    const row = page.locator('#screen-grant-automation');
    // The section opens with an animation, so the row is scrolled to again until it shows whole.
    await expect(async () => {
      await row.scrollIntoViewIfNeeded();
      await expect(row).toBeInViewport({ ratio: 1, timeout: 500 });
    }).toPass();
    await screenshotBothThemes(page, 'screen-settings-not-asked');
  });
});

test('the state changes by itself when the person gives or takes a grant', async ({ session }) => {
  const agent = newAgent({ screen: true });
  await withAgent(session, agent, async (page) => {
    await expect(grantState(page, 'screen_recording')).toHaveText('Not allowed');
    await expect(grantState(page, 'accessibility')).toHaveText('Allowed');

    agent.grants = [
      { name: 'accessibility', state: 'denied' },
      { name: 'screen_recording', state: 'granted' },
      { name: 'automation', state: 'granted' },
    ];
    await expect(grantState(page, 'screen_recording')).toHaveText('Allowed', {
      timeout: pollDeadlineMs,
    });
    await expect(grantState(page, 'accessibility')).toHaveText('Not allowed');
    await expect(grantState(page, 'automation')).toHaveText('Allowed');
  });
});

test('a grant the app does not know is not shown', async ({ session }) => {
  const grants = [
    { name: 'accessibility', state: 'granted' as const },
    { name: 'something_new', state: 'granted' as const },
  ];
  await withAgent(session, newAgent({ screen: true, grants }), async (page) => {
    await expect(page.locator('#screen-grants li')).toHaveCount(1);
  });
});

test('the button of each grant asks the main process to open its pane, by name', async ({
  session,
}) => {
  await withAgent(session, newAgent({ screen: true }), async (page, app) => {
    const opened = await recordOpenedLinks(app);
    await expect(grantState(page, 'screen_recording')).toBeVisible();

    for (const [index, row] of rows.entries()) {
      await page.locator(`#screen-grant-${row.name}-open`).click();
      await expect.poll(opened).toHaveLength(index + 1);
      expect((await opened())[index]).toBe(
        `x-apple.systempreferences:com.apple.preference.security?${row.pane}`,
      );
    }
  });
});

test('the main process opens nothing for an address or a name that is not on its list', async ({
  session,
}) => {
  await withAgent(session, newAgent({ screen: true }), async (page, app) => {
    const opened = await recordOpenedLinks(app);
    const answers = await page.evaluate(() =>
      Promise.all(
        [
          'https://example.com',
          'x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility',
          'nothing',
        ].map((pane) => window.constructAgent.openPane(pane)),
      ),
    );
    expect(answers).toEqual([false, false, false]);
    expect(await opened()).toEqual([]);
  });
});

test('a pane that cannot be opened is said, not thrown', async ({ session }) => {
  await withAgent(session, newAgent({ screen: true }), async (page, app) => {
    await app.evaluate(({ shell }) => {
      shell.openExternal = () => Promise.reject(new Error('refused'));
    });
    await page.locator('#screen-grant-accessibility-open').click();
    await expect(page.locator('#screen-grants-open-failed')).toHaveText(
      'System Settings could not be opened.',
    );
  });
});

test('an empty list of grants says the state is not known', async ({ session }) => {
  await withAgent(session, newAgent({ screen: true, grants: [] }), async (page) => {
    await expect(page.locator('#screen-grants-unknown')).toHaveText(
      'The state of the permissions is not known right now.',
    );
    await expect(page.locator('#screen-grants')).toHaveCount(0);
  });
});

test('a pane call that is rejected says so instead of leaving an unhandled error', async ({
  session,
}) => {
  await withAgent(session, newAgent({ screen: true }), async (page, app) => {
    // The main process answers the call with an error, so the invoke rejects in the window.
    await app.evaluate(({ ipcMain }) => {
      ipcMain.removeHandler('external:open-pane');
      ipcMain.handle('external:open-pane', () => {
        throw new Error('the call failed');
      });
    });
    const unhandled: string[] = [];
    page.on('pageerror', (error) => unhandled.push(error.message));
    await page.locator('#screen-grant-accessibility-open').click();
    await expect(page.locator('#screen-grants-open-failed')).toBeVisible();
    expect(unhandled).toEqual([]);
  });
});

const seenReads: StandInReads = {
  apps: [
    { bundle_id: 'com.example.Zulip', name: 'Zulip', on: true, chats: [] },
    { bundle_id: 'com.example.Mail', name: 'Mail', on: true, chats: [] },
    { bundle_id: 'com.example.Notes', name: 'Notes', on: false, chats: [] },
    { bundle_id: 'com.example.Slack', name: 'Slack', on: true, chats: [] },
  ],
  hosts: [
    { host: 'chat.example.com', on: true, chats: [] },
    { host: 'docs.example.org', on: true, chats: [] },
    { host: 'news.example.net', on: false, chats: [] },
  ],
};

/** Closes the chat beside the page, so the page has the whole width of the window. */
async function closeChat(page: Page): Promise<void> {
  const close = page.getByRole('button', { name: 'Close the chat' }).first();
  if (await close.isVisible()) {
    await close.click();
    await expect(close).toBeHidden();
  }
}

/**
 * The section of the lists at the top of the window, so a screenshot shows it and not the form
 * above it. The groups of tools open with an animation that moves the section, so the scroll waits
 * until the section stands still. The chat is closed first: beside it the page is too narrow.
 */
async function scrollToReads(page: Page, target = '#screen-reads'): Promise<void> {
  await closeChat(page);
  await page.locator(target).evaluate(async (section) => {
    let last = Number.NaN;
    for (let still = 0; still < 3; ) {
      await new Promise((resolve) => requestAnimationFrame(resolve));
      const top = section.getBoundingClientRect().top;
      still = top === last ? still + 1 : 0;
      last = top;
    }
    section.scrollIntoView({ block: 'start' });
  });
}

const readSwitch = (page: Page, name: string) => page.getByRole('switch', { name, exact: true });

test('the lists show nothing of the screen while its switch is off', async ({ session }) => {
  await withAgent(session, newAgent({ reads: structuredClone(seenReads) }), async (page) => {
    await expect(screen(page)).not.toBeChecked();
    await expect(page.locator('#screen-reads')).toHaveCount(0);
    await closeChat(page);
    await screen(page).scrollIntoViewIfNeeded();
    await screenshotBothThemes(page, 'screen-reads-off');
  });
});

test('nothing seen yet reads as an empty list', async ({ session }) => {
  await withAgent(session, newAgent({ screen: true }), async (page) => {
    await expect(page.locator('#screen-reads-empty')).toContainText('Nothing seen yet.');
    await expect(page.locator('#screen-reads-apps')).toHaveCount(0);
    await expect(page.locator('#screen-reads-hosts')).toHaveCount(0);
    await scrollToReads(page);
    await screenshotBothThemes(page, 'screen-reads-empty');
  });
});

test('the applications and the websites each have a switch, and a browser has none of its own', async ({
  session,
}) => {
  const reads = structuredClone(seenReads);
  reads.apps.push({ bundle_id: 'com.google.Chrome', name: 'Google Chrome', on: true, chats: [] });
  await withAgent(session, newAgent({ screen: true, reads }), async (page) => {
    await expect(readSwitch(page, 'Zulip')).toBeChecked();
    await expect(readSwitch(page, 'Mail')).toBeChecked();
    await expect(readSwitch(page, 'Notes')).not.toBeChecked();
    await expect(readSwitch(page, 'Slack')).toBeChecked();
    await expect(readSwitch(page, 'chat.example.com')).toBeChecked();
    await expect(readSwitch(page, 'docs.example.org')).toBeChecked();
    await expect(readSwitch(page, 'news.example.net')).not.toBeChecked();
    await expect(page.getByRole('switch', { name: 'Google Chrome' })).toHaveCount(0);
    await expect(page.locator('#screen-reads')).toContainText('Websites in Chrome and Safari');
    await scrollToReads(page, '#screen-reads-apps-title');
    await screenshotBothThemes(page, 'screen-reads-apps');
  });
});

test('the websites of Chrome and Safari are listed by host, each with its switch', async ({
  session,
}) => {
  await withAgent(
    session,
    newAgent({ screen: true, reads: structuredClone(seenReads) }),
    async (page) => {
      await expect(page.locator('#screen-reads-hosts')).toContainText('news.example.net');
      await expect(readSwitch(page, 'news.example.net')).not.toBeChecked();
      await scrollToReads(page, '#screen-reads-hosts-title');
      await screenshotBothThemes(page, 'screen-reads-hosts');
    },
  );
});

test('a switch of an application or a website sends its own update and shows the answer', async ({
  session,
}) => {
  const agent = newAgent({ screen: true, reads: structuredClone(seenReads) });
  await withAgent(session, agent, async (page) => {
    await readSwitch(page, 'Notes').click();
    await expect(readSwitch(page, 'Notes')).toBeChecked();
    expect(agent.lines).toContain(
      'settings-set {"reads":{"apps":[{"bundle_id":"com.example.Notes","name":"Notes","on":true}]}}',
    );

    await readSwitch(page, 'Zulip').click();
    await expect(readSwitch(page, 'Zulip')).not.toBeChecked();
    expect(agent.lines).toContain(
      'settings-set {"reads":{"apps":[{"bundle_id":"com.example.Zulip","name":"Zulip","on":false}]}}',
    );

    await readSwitch(page, 'news.example.net').click();
    await expect(readSwitch(page, 'news.example.net')).toBeChecked();
    expect(agent.lines).toContain(
      'settings-set {"reads":{"hosts":[{"host":"news.example.net","on":true}]}}',
    );
  });
});

test('the chats of an application are typed and removed one by one', async ({ session }) => {
  const reads = structuredClone(seenReads);
  const zulip = reads.apps[0];
  if (zulip === undefined) {
    throw new Error('the stand-in has no first application');
  }
  zulip.chats = ['Ann', 'Bob'];
  const agent = newAgent({ screen: true, reads });
  await withAgent(session, agent, async (page) => {
    const toggle = page.locator('#screen-read-app-com\\.example\\.Zulip-chats-toggle');
    const chats = page.locator('#screen-read-app-com\\.example\\.Zulip-chats');
    await expect(toggle).toHaveText('Chats: 2');
    await expect(chats).toHaveCount(0);
    await toggle.click();
    await expect(toggle).toHaveAttribute('aria-expanded', 'true');
    await expect(chats.getByText('Ann', { exact: true })).toBeVisible();
    await expect(chats.getByText('Bob', { exact: true })).toBeVisible();
    await scrollToReads(page, '#screen-reads-apps-title');
    await screenshotBothThemes(page, 'screen-reads-chats');

    const input = chats.getByRole('textbox', { name: 'Chat name' });
    const add = chats.getByRole('button', { name: 'Add', exact: true });
    await expect(add).toBeDisabled();
    await input.fill('Carl');
    await add.click();
    await expect(toggle).toHaveText('Chats: 3');
    await expect(input).toHaveValue('');
    expect(agent.lines).toContain(
      'settings-set {"reads":{"apps":[{"bundle_id":"com.example.Zulip","name":"Zulip","chats":["Ann","Bob","Carl"]}]}}',
    );

    await chats.getByRole('button', { name: 'Remove Ann' }).click();
    await expect(toggle).toHaveText('Chats: 2');
    expect(agent.lines).toContain(
      'settings-set {"reads":{"apps":[{"bundle_id":"com.example.Zulip","name":"Zulip","chats":["Bob","Carl"]}]}}',
    );
  });
});

test('a chat website with no chats says every chat is read', async ({ session }) => {
  await withAgent(
    session,
    newAgent({ screen: true, reads: structuredClone(seenReads) }),
    async (page) => {
      const toggle = page.locator('#screen-read-host-chat\\.example\\.com-chats-toggle');
      await expect(toggle).toHaveText('Chats: all');
      await toggle.click();
      await expect(page.locator('#screen-read-host-chat\\.example\\.com-chats')).toContainText(
        'every chat is read',
      );
    },
  );
});

test('only messengers and chat websites have chats, and the AI apps are not listed', async ({
  session,
}) => {
  const reads = structuredClone(seenReads);
  reads.apps.push(
    { bundle_id: 'com.anthropic.claudefordesktop', name: 'Claude', on: true, chats: [] },
    { bundle_id: 'com.openai.chat', name: 'ChatGPT', on: true, chats: [] },
  );
  await withAgent(session, newAgent({ screen: true, reads }), async (page) => {
    await expect(page.locator('#screen-read-app-com\\.example\\.Slack-chats-toggle')).toBeVisible();
    await expect(page.locator('#screen-read-app-com\\.example\\.Mail-chats-toggle')).toHaveCount(0);
    await expect(page.locator('#screen-read-host-docs\\.example\\.org-chats-toggle')).toHaveCount(
      0,
    );
    await expect(
      page.locator('#screen-reads').getByRole('switch', { name: 'Claude', exact: true }),
    ).toHaveCount(0);
    await expect(
      page.locator('#screen-reads').getByRole('switch', { name: 'ChatGPT', exact: true }),
    ).toHaveCount(0);
  });
});
