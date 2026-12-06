import { rmSync } from 'node:fs';
import type { Locator, Page } from '@playwright/test';
import { agentSocketPath } from '../src/agent-socket';
import { settingsReply } from './dashboard-shared';
import { closeChat, expect, test, withStandIn } from './fixtures';
import { ago, fillOnboarding, newHost, priya, project, withHostAndAgent } from './memory-host';
import { screenshotBothThemes } from './screenshots';

type Fields = Record<string, unknown>;

/** The options of a suggestion, as the agent words them. */
const options = [
  { id: 'do_it', label: 'Do it', does: 'Does the work with your coding agent.' },
  {
    id: 'create_task',
    label: 'Create a task in the tracker',
    does: 'Creates a task in YouTrack, and nothing else.',
  },
  { id: 'add_item', label: 'Add as my item', does: 'Keeps it in Memory as your commitment.' },
  { id: 'dismiss', label: 'Dismiss', does: 'Hides it for good.' },
];

const id = (n: number): string => n.toString(16).padStart(16, '0');

/** What the default suggestion says to do; the tests look for it as a heading. */
const requestWhat = 'Create the deck on time tracking for Anastasia';

function suggestion(n: number, fields: Fields): Fields {
  return {
    id: id(n),
    kind: 'request',
    from: 'Anastasia Berseneva',
    what: requestWhat,
    line: 'Construct would make the deck from your time tracking notes and send it to her.',
    source: 'claude-code',
    session: `session-${n}`,
    time: ago(2 * 3_600_000),
    quote: 'Could you make a short deck on time tracking by Friday?',
    choices: options,
    state: 'open',
    ...fields,
  };
}

const links = [
  { id: project, name: 'Construct Browser onboarding' },
  { id: priya, name: 'Priya Shah' },
];

const fresh = [
  suggestion(1, { links }),
  suggestion(2, {
    kind: 'idea',
    from: 'you',
    what: 'Write the design changes up as a ticket',
    line: 'Construct would create the ticket and a pull request with screenshots.',
    source: 'codex',
    time: ago(3 * 3_600_000),
    quote: 'It would be great to put the count on the rail icon too, let’s do it tomorrow.',
  }),
];

const oneOfEach = [
  ...fresh,
  suggestion(3, {
    from: 'Mikhail Orlov',
    what: 'Answer the review comments on the sidebar pull request',
    line: 'Construct would answer each comment and push the fixes.',
    source: 'chatgpt',
    time: ago(5 * 3_600_000),
    quote: 'Please look at my four comments on the sidebar PR.',
    run: {
      option: 'do_it',
      status: 'failed',
      message: 'Claude Code is not installed on this computer.',
    },
  }),
  suggestion(4, {
    from: 'Tom Hale',
    what: 'Send Tom the Q3 numbers',
    line: 'Construct would collect the numbers and mail them.',
    time: ago(40 * 60_000),
    quote: 'Can you send me the Q3 numbers when you have a minute?',
    run: { option: 'do_it', status: 'running', message: '' },
  }),
  suggestion(5, {
    what: 'Prepare the interview script for the onboarding study',
    line: 'Construct would write the script from the study notes.',
    time: ago(30 * 3_600_000),
    quote: 'We still need the interview script for the onboarding study.',
    run: {
      option: 'do_it',
      status: 'done',
      message:
        'The script is in the study folder.\n\n- Ten questions, about twenty minutes.\n- Saved as `onboarding-study-script.md`.',
    },
  }),
  suggestion(6, {
    from: 'Priya Shah',
    what: 'Book the room for the usability test',
    line: 'Construct would add it to your commitments.',
    source: 'claude-app',
    time: ago(3 * 24 * 3_600_000),
    quote: 'Could you book the room for the usability test?',
    state: 'closed',
  }),
  suggestion(7, {
    from: 'Noah Pierce',
    what: 'Join the vendor call on Monday',
    line: 'Construct would add it to your commitments.',
    time: ago(4 * 24 * 3_600_000),
    quote: 'Will you join the vendor call on Monday?',
    state: 'dismissed',
  }),
];

/** What the run of an option would use, as the agent lists it. */
const usesOfRun = {
  skills: ['review', 'deploy-checklist', 'slides'],
  preferences: [
    'I keep decks to ten slides.',
    'I open a pull request with a short description and screenshots.',
  ],
};

/** What the stand-in agent answers: the suggestions, a dismiss, the settings, and its own status. */
function agentAnswer(
  list: () => Fields[],
  asked: string[] = [],
  dismissError: string | null = null,
  reply: (line: string) => string | Promise<string> = () =>
    JSON.stringify({ error: 'no finished run to reply to' }),
  choose: (line: string) => string | Promise<string> = () =>
    JSON.stringify({ error: 'no open suggestion has this id' }),
  /** When given, a Close is answered only after it has settled. */
  closeHeld: Promise<void> | null = null,
  uses: unknown = usesOfRun,
  /** What else the preview says: where the run would work. */
  place: Fields = {},
): (line: string) => string | Promise<string> {
  return (line) => {
    if (line === 'suggestions-all') {
      return JSON.stringify({ suggestions: list() });
    }
    if (line.startsWith('suggestion-preview ')) {
      return JSON.stringify({ uses, ...place });
    }
    if (line.startsWith('suggestion-run ') || line.startsWith('suggestion-add-item ')) {
      asked.push(line);
      return choose(line);
    }
    if (line.startsWith('suggestion-close ')) {
      asked.push(line);
      const found = list().find((s) => `suggestion-close ${String(s.id)}` === line);
      if (found === undefined) {
        return JSON.stringify({ error: 'no open suggestion has this id' });
      }
      found.state = 'closed';
      const answer = JSON.stringify({ suggestion: found });
      return closeHeld === null ? answer : closeHeld.then(() => answer);
    }
    if (line.startsWith('suggestion-reply ')) {
      asked.push(line);
      return reply(line);
    }
    if (line.startsWith('suggestion-dismiss ')) {
      asked.push(line);
      if (dismissError !== null) {
        return JSON.stringify({ error: dismissError });
      }
      const found = list().find((s) => `suggestion-dismiss ${String(s.id)}` === line);
      if (found === undefined) {
        return JSON.stringify({ error: 'no open suggestion has this id' });
      }
      found.state = 'dismissed';
      return JSON.stringify({ suggestion: found });
    }
    return line.startsWith('settings-get')
      ? settingsReply(true)
      : JSON.stringify({ status: 'running', version: '0.1.0', pid: 42 });
  };
}

const openSuggestions = (page: Page) => page.getByRole('button', { name: /^Suggestions/ });

/**
 * Opens the page and closes the chat that comes beside it, as the other pages' specs do, so a
 * screenshot shows the page and not the page squeezed by a column.
 */
async function showSuggestions(page: Page): Promise<void> {
  await openSuggestions(page).click();
  await closeChat(page);
}

/** The number beside Suggestions in the sidebar. */
const sidebarCount = (page: Page) => openSuggestions(page).locator('[data-row-count]');

const group = (page: Page, name: string) => page.locator(`section[data-group="${name}"]`);

/**
 * The headings of the groups on the page. Not `main h2`: the chat is mounted inside `main` even
 * when it is closed, and its empty state has an h2 of its own.
 */
const groupHeadings = (page: Page) => page.locator('section[data-group] > h2');

const card = (page: Page, n: number) => page.locator(`[data-suggestion="${id(n)}"]`);

/** The ids of the options of a card, in the order shown. */
const optionIds = (target: Locator) =>
  target
    .locator('li[data-option]')
    .evaluateAll((items) => items.map((item) => item.getAttribute('data-option')));

/** Shows a group from its heading down, so a screenshot has the group and its cards. */
async function showGroup(page: Page, name: string): Promise<void> {
  await group(page, name).evaluate((section) => {
    section.scrollIntoView({ block: 'start' });
  });
}

test('with no suggestion the page says so, and the sidebar shows no count', async ({ session }) => {
  await withStandIn(
    session,
    agentAnswer(() => []),
    async (page) => {
      await showSuggestions(page);
      await expect(page.getByRole('heading', { name: 'Suggestions', level: 1 })).toBeVisible();
      await expect(page.locator('#suggestions-empty')).toContainText('No suggestions');
      await expect(groupHeadings(page)).toHaveCount(0);
      await expect(sidebarCount(page)).toHaveCount(0);
      await screenshotBothThemes(page, 'suggestions-empty');
    },
  );
});

test('new suggestions show who, what, where, their links and their options with Dismiss last, and the sidebar counts them', async ({
  session,
}) => {
  await withStandIn(
    session,
    agentAnswer(() => structuredClone(fresh)),
    async (page) => {
      // The count is there before the page is opened, and no system notification is made for it.
      await expect(sidebarCount(page)).toHaveText('2');
      await showSuggestions(page);
      await expect(groupHeadings(page)).toHaveText(['New 2']);

      const request = card(page, 1);
      await expect(request.getByRole('heading', { name: requestWhat })).toBeVisible();
      await expect(request).toContainText('From Anastasia Berseneva');
      await expect(request).toContainText('Seen in Claude Code, 2 h ago');
      await expect(request.locator('blockquote')).toHaveText(
        'Could you make a short deck on time tracking by Friday?',
      );
      await expect(request).toContainText('Construct would make the deck');
      await expect(
        request.getByRole('button', { name: 'Construct Browser onboarding' }),
      ).toBeVisible();
      await expect(request.getByRole('button', { name: 'Priya Shah' })).toBeVisible();
      expect(await optionIds(request)).toEqual(['do_it', 'create_task', 'add_item', 'dismiss']);
      for (const option of options) {
        await expect(request.locator(`li[data-option="${option.id}"]`)).toContainText(option.does);
      }
      // Every option can be chosen.
      for (const option of options) {
        await expect(request.locator(`li[data-option="${option.id}"] button`)).toBeEnabled();
      }

      const idea = card(page, 2);
      await expect(idea).toContainText('Your idea');
      await expect(idea).toContainText('Seen in Codex, 3 h ago');
      await expect(idea.getByText('Linked to')).toHaveCount(0);
      await screenshotBothThemes(page, 'suggestions-new');
    },
  );
});

test('one of each state: new first, then running, done and dismissed, and a failed run is new again', async ({
  session,
}) => {
  await withStandIn(
    session,
    agentAnswer(() => structuredClone(oneOfEach)),
    async (page) => {
      // The failed run is new again, so three are new: the two found and the one that failed.
      await expect(sidebarCount(page)).toHaveText('3');
      await showSuggestions(page);
      await expect(groupHeadings(page)).toHaveText(['New 3', 'Running 1', 'Done 2', 'Dismissed 1']);
      await expect(group(page, 'new').locator('[data-suggestion]')).toHaveCount(3);
      await expect(group(page, 'running').locator('[data-suggestion]')).toHaveCount(1);
      await expect(group(page, 'done').locator('[data-suggestion]')).toHaveCount(2);
      await expect(group(page, 'dismissed').locator('[data-suggestion]')).toHaveCount(1);

      // A failed run says so in one line and offers its options again.
      const failed = card(page, 3);
      await expect(failed).toContainText(
        'The last run failed: Claude Code is not installed on this computer.',
      );
      expect(await optionIds(failed)).toEqual(['do_it', 'create_task', 'add_item', 'dismiss']);
      await showGroup(page, 'new');
      await screenshotBothThemes(page, 'suggestions-new-with-failed-run');

      // A run that goes on has no options to choose.
      const running = card(page, 4);
      await expect(running).toContainText('Construct is working on it.');
      await expect(running.locator('li[data-option]')).toHaveCount(0);
      await showGroup(page, 'running');
      await screenshotBothThemes(page, 'suggestions-running');

      // Done: the run that ended, and the suggestion the person closed.
      await expect(card(page, 5).locator('li[data-option]')).toHaveCount(0);
      await expect(card(page, 6).locator('li[data-option]')).toHaveCount(0);
      await showGroup(page, 'done');
      await screenshotBothThemes(page, 'suggestions-done');

      await expect(card(page, 7).locator('li[data-option]')).toHaveCount(0);
      await showGroup(page, 'dismissed');
      await screenshotBothThemes(page, 'suggestions-dismissed');
    },
  );
});

test('the sidebar rail keeps the count on the icon of Suggestions', async ({ session }) => {
  await withStandIn(
    session,
    agentAnswer(() => structuredClone(oneOfEach)),
    async (page) => {
      await expect(sidebarCount(page)).toHaveText('3');
      await page.locator('#sidebar-toggle').click();
      await expect(page.locator('#sidebar-toggle')).toHaveAccessibleName('Expand sidebar');
      // In the rail the name is for a screen reader and the number sits on the icon's corner.
      await expect(page.getByRole('button', { name: 'Suggestions, 3' })).toBeVisible();
      await expect(sidebarCount(page)).toBeVisible();
      await screenshotBothThemes(page, 'suggestions-rail');
    },
  );
});

test('Dismiss sends one command, moves the suggestion to Dismissed and lowers the count', async ({
  session,
}) => {
  const asked: string[] = [];
  const all = structuredClone(fresh);
  await withStandIn(
    session,
    agentAnswer(() => all, asked),
    async (page) => {
      await expect(sidebarCount(page)).toHaveText('2');
      await showSuggestions(page);
      await card(page, 1).getByRole('button', { name: 'Dismiss' }).click();
      await expect(groupHeadings(page)).toHaveText(['New 1', 'Dismissed 1']);
      await expect(group(page, 'dismissed').locator(`[data-suggestion="${id(1)}"]`)).toBeVisible();
      await expect(sidebarCount(page)).toHaveText('1');
      expect(asked).toEqual([`suggestion-dismiss ${id(1)}`]);
    },
  );
});

test('a Dismiss the agent refuses says why on the suggestion and leaves it new, until it is not new', async ({
  session,
}) => {
  const all = structuredClone(fresh);
  await withStandIn(
    session,
    agentAnswer(() => all, [], 'suggestions are not available'),
    async (page) => {
      await showSuggestions(page);
      await card(page, 1).getByRole('button', { name: 'Dismiss' }).click();
      await expect(card(page, 1).getByRole('alert')).toHaveText(
        'The suggestion could not be dismissed: suggestions are not available',
      );
      await expect(groupHeadings(page)).toHaveText(['New 2']);
      await expect(sidebarCount(page)).toHaveText('2');

      // The person did it another way: the next read finds it closed and the alert goes with it.
      const [first] = all;
      if (first === undefined) {
        throw new Error('the list has no first suggestion');
      }
      first.state = 'closed';
      await expect(groupHeadings(page)).toHaveText(['New 1', 'Done 1'], { timeout: 15_000 });
      await expect(card(page, 1).getByRole('alert')).toHaveCount(0);
    },
  );
});

test('with the agent stopped the page drops its list and its count and says so', async ({
  session,
}) => {
  await withStandIn(
    session,
    agentAnswer(() => structuredClone(fresh)),
    async (page) => {
      await expect(sidebarCount(page)).toHaveText('2');
      await showSuggestions(page);
      await expect(groupHeadings(page)).toHaveText(['New 2']);

      // Nobody is on the socket any more: the next connection finds no file.
      rmSync(agentSocketPath(session.env, process.platform), { force: true });
      // The window learns that the agent stopped within its status poll.
      await expect(page.locator('#suggestions-absent')).toContainText('The agent is not running', {
        timeout: 20_000,
      });
      await expect(page.locator('#suggestions-reading')).toHaveCount(0);
      await expect(groupHeadings(page)).toHaveCount(0);
      await expect(sidebarCount(page)).toHaveCount(0);
    },
  );
});

test('one status call that cannot tell keeps the list and the count, and the page reads again when the status is back', async ({
  session,
}) => {
  const all = structuredClone(fresh);
  const answer = agentAnswer(() => all);
  let statusBroken = false;
  await withStandIn(
    session,
    (line) => (statusBroken && line === 'status' ? 'not a status' : answer(line)),
    async (page) => {
      await expect(sidebarCount(page)).toHaveText('2');
      await showSuggestions(page);
      await expect(groupHeadings(page)).toHaveText(['New 2']);

      // The agent still answers, but its status reply cannot be read: the window says `unknown`,
      // which is not a claim that the agent stopped.
      statusBroken = true;
      await expect(page.locator('#sidebar-agent-state-word')).toHaveText('unknown', {
        timeout: 20_000,
      });
      await expect(page.locator('#suggestions-absent')).toHaveCount(0);
      await expect(groupHeadings(page)).toHaveText(['New 2']);
      await expect(sidebarCount(page)).toHaveText('2');

      // The person dismissed one meanwhile; the page reads again once the status says which.
      const [first] = all;
      if (first === undefined) {
        throw new Error('the list has no first suggestion');
      }
      first.state = 'dismissed';
      statusBroken = false;
      await expect(groupHeadings(page)).toHaveText(['New 1', 'Dismissed 1'], { timeout: 20_000 });
      await expect(sidebarCount(page)).toHaveText('1');
    },
  );
});

test('a suggestion the agent cannot give says so, with no count', async ({ session }) => {
  await withStandIn(
    session,
    (line) =>
      line === 'suggestions-all'
        ? JSON.stringify({ error: 'suggestions are not available' })
        : agentAnswer(() => [])(line),
    async (page) => {
      await showSuggestions(page);
      await expect(page.locator('#suggestions-failed')).toContainText(
        'Suggestions are not available: suggestions are not available',
      );
      await expect(sidebarCount(page)).toHaveCount(0);
    },
  );
});

test('a link of a suggestion opens its page in Memory', async ({ session }) => {
  const host = newHost(session);
  fillOnboarding(host);
  await withHostAndAgent(
    session,
    host,
    agentAnswer(() => structuredClone(fresh)),
    async (page) => {
      host.announce();
      await showSuggestions(page);
      await card(page, 1).getByRole('button', { name: 'Priya Shah' }).click();
      await expect(
        page.locator('#memory-thing').getByRole('heading', { name: 'Priya Shah', level: 1 }),
      ).toBeVisible();
      await expect(page.locator('#memory-thing')).toContainText('Designs the onboarding screens.');
    },
  );
});

const finalOf = (page: Page, n: number) => card(page, n).locator(`#suggestion-${id(n)}-final`);
const replyBox = (page: Page, n: number) => card(page, n).getByRole('textbox', { name: 'Reply' });

/** A done suggestion, open: it has the final message, one reply field and Close. */
const finished = (n: number, message: string, fields: Fields = {}): Fields =>
  suggestion(n, {
    what: 'Prepare the interview script for the onboarding study',
    run: { option: 'do_it', status: 'done', message },
    ...fields,
  });

test('a done run shows its final message, one reply field and Close, and no steps', async ({
  session,
}) => {
  const all = [
    finished(5, 'The script is in the study folder.\n\n- Ten questions.\n- About twenty minutes.'),
    suggestion(4, { run: { option: 'do_it', status: 'running', message: 'step: reading files' } }),
    suggestion(6, {
      state: 'closed',
      run: { option: 'do_it', status: 'done', message: 'Sent to Priya.' },
    }),
  ];
  await withStandIn(
    session,
    agentAnswer(() => structuredClone(all)),
    async (page) => {
      await showSuggestions(page);
      const done = card(page, 5);
      await expect(finalOf(page, 5)).toContainText('The script is in the study folder.');
      await expect(finalOf(page, 5).locator('li')).toHaveCount(2);
      await expect(replyBox(page, 5)).toBeVisible();
      await expect(done.getByRole('textbox')).toHaveCount(1);
      await expect(done.getByRole('button', { name: 'Close' })).toBeVisible();
      await expect(done.locator('li[data-option]')).toHaveCount(0);
      // A run that goes on shows its status alone: no message, no reply field, no Close.
      const running = card(page, 4);
      await expect(running).toContainText('Construct is working on it.');
      await expect(running).not.toContainText('reading files');
      await expect(running.getByRole('textbox')).toHaveCount(0);
      await expect(running.getByRole('button', { name: 'Close' })).toHaveCount(0);
      // A closed suggestion keeps its message to read, and cannot be replied to.
      await expect(finalOf(page, 6)).toHaveText('Sent to Priya.');
      await expect(card(page, 6).getByRole('textbox')).toHaveCount(0);
      await showGroup(page, 'done');
      await screenshotBothThemes(page, 'suggestions-final-message');
    },
  );
});

test('Close sends one command and keeps the final message to read, with no reply field', async ({
  session,
}) => {
  const asked: string[] = [];
  const all = [finished(5, 'The script is ready.')];
  await withStandIn(
    session,
    agentAnswer(() => all, asked),
    async (page) => {
      await showSuggestions(page);
      await card(page, 5).getByRole('button', { name: 'Close' }).click();
      await expect(card(page, 5).getByRole('button', { name: 'Close' })).toHaveCount(0);
      await expect(card(page, 5).getByRole('textbox')).toHaveCount(0);
      await expect(finalOf(page, 5)).toHaveText('The script is ready.');
      expect(asked).toEqual([`suggestion-close ${id(5)}`]);
    },
  );
});

test('a second click on Close while the first is answered sends nothing more', async ({
  session,
}) => {
  const asked: string[] = [];
  const all = [finished(5, 'The script is ready.')];
  let release: () => void = () => undefined;
  const held = new Promise<void>((resolve) => {
    release = resolve;
  });
  await withStandIn(
    session,
    agentAnswer(() => all, asked, null, undefined, undefined, held),
    async (page) => {
      await showSuggestions(page);
      const close = card(page, 5).getByRole('button', { name: 'Close' });
      await close.click();
      await expect.poll(() => asked.length).toBe(1);
      // The agent has not answered, so the button is still there for the second click.
      await close.click();
      release();
      await expect(close).toHaveCount(0);
      expect(asked).toEqual([`suggestion-close ${id(5)}`]);
    },
  );
});

test('Do it shows the status at once, then the final message with its reply field and Close', async ({
  session,
}) => {
  const asked: string[] = [];
  const all = structuredClone(fresh);
  let finish: () => void = () => undefined;
  const ended = new Promise<void>((resolve) => {
    finish = resolve;
  });
  await withStandIn(
    session,
    agentAnswer(
      () => all,
      asked,
      null,
      undefined,
      async () => {
        // The agent keeps the suggestion Running while the coding agent works.
        all[0] = { ...(all[0] as Fields), run: { status: 'running', message: '' } };
        await ended;
        all[0] = finished(1, 'The deck is in the shared folder.');
        return JSON.stringify({ suggestion: all[0] });
      },
    ),
    async (page) => {
      await expect(sidebarCount(page)).toHaveText('2');
      await showSuggestions(page);
      await card(page, 1).getByRole('button', { name: 'Do it' }).click();
      await expect(groupHeadings(page)).toHaveText(['New 1', 'Running 1']);
      await expect(card(page, 1)).toContainText('Construct is working on it.');
      await expect(sidebarCount(page)).toHaveText('1');
      finish();
      await expect(groupHeadings(page)).toHaveText(['New 1', 'Done 1']);
      await expect(finalOf(page, 1)).toHaveText('The deck is in the shared folder.');
      expect(asked).toEqual([`suggestion-run {"id":"${id(1)}","option":"do_it"}`]);
    },
  );
});

test('a run the agent cannot start says why on the suggestion and leaves its options', async ({
  session,
}) => {
  await withStandIn(
    session,
    agentAnswer(
      () => structuredClone(fresh),
      [],
      null,
      undefined,
      () => JSON.stringify({ error: 'no folder to work in' }),
    ),
    async (page) => {
      await showSuggestions(page);
      await card(page, 1).getByRole('button', { name: 'Do it' }).click();
      await expect(card(page, 1).getByRole('alert')).toHaveText(
        'That did not work: no folder to work in',
      );
      await expect(card(page, 1).getByRole('button', { name: 'Do it' })).toBeEnabled();
      await expect(groupHeadings(page)).toHaveText(['New 2']);
    },
  );
});

test('Add as my item is its own command and moves the suggestion to Done', async ({ session }) => {
  const asked: string[] = [];
  const all = structuredClone(fresh);
  await withStandIn(
    session,
    agentAnswer(
      () => all,
      asked,
      null,
      undefined,
      () => {
        all[0] = { ...(all[0] as Fields), state: 'closed' };
        return JSON.stringify({ suggestion: all[0] });
      },
    ),
    async (page) => {
      await showSuggestions(page);
      await card(page, 1).getByRole('button', { name: 'Add as my item' }).click();
      await expect(groupHeadings(page)).toHaveText(['New 1', 'Done 1']);
      await expect(sidebarCount(page)).toHaveText('1');
      expect(asked).toEqual([`suggestion-add-item ${id(1)}`]);
    },
  );
});

test('a reply shows the status at once, then the new final message in place of the old one', async ({
  session,
}) => {
  const asked: string[] = [];
  const all = [finished(5, 'The script is ready.')];
  let finish: () => void = () => undefined;
  const ended = new Promise<void>((resolve) => {
    finish = resolve;
  });
  await withStandIn(
    session,
    agentAnswer(
      () => all,
      asked,
      null,
      async () => {
        // The agent keeps the run Running while the session goes on.
        const run = all[0]?.run as { status: string };
        run.status = 'running';
        await ended;
        all[0] = finished(5, 'The script now has twelve questions.');
        return JSON.stringify({ suggestion: all[0] });
      },
    ),
    async (page) => {
      await showSuggestions(page);
      await replyBox(page, 5).fill('Please make it twelve questions.\nKeep it short.');
      await replyBox(page, 5).press('Enter');
      // The status again: no old message, no field, no Close, no steps.
      await expect(page.locator('section[data-group] h2')).toHaveText(['Running 1']);
      const running = card(page, 5);
      await expect(running).toContainText('Construct is working on it.');
      await expect(running).not.toContainText('The script is ready.');
      await expect(running.getByRole('textbox')).toHaveCount(0);
      await expect(running.getByRole('button', { name: 'Close' })).toHaveCount(0);
      await screenshotBothThemes(page, 'suggestions-reply-running');
      finish();
      await expect(page.locator('section[data-group] h2')).toHaveText(['Done 1']);
      await expect(finalOf(page, 5)).toHaveText('The script now has twelve questions.');
      await expect(page.getByText('The script is ready.')).toHaveCount(0);
      await expect(replyBox(page, 5)).toHaveValue('');
      expect(asked).toHaveLength(1);
      expect(JSON.parse((asked[0] as string).slice('suggestion-reply '.length))).toEqual({
        id: id(5),
        reply: 'Please make it twelve questions.\nKeep it short.',
      });
    },
  );
});

test('a reply that fails says so and keeps the earlier final message with its field', async ({
  session,
}) => {
  const all = [finished(5, 'The script is ready.')];
  await withStandIn(
    session,
    agentAnswer(
      () => all,
      [],
      null,
      () => JSON.stringify({ error: 'Claude Code is not installed on this computer.' }),
    ),
    async (page) => {
      await showSuggestions(page);
      await replyBox(page, 5).fill('Please add a closing question.');
      await card(page, 5).getByRole('button', { name: 'Send' }).click();
      await expect(card(page, 5).getByRole('alert')).toHaveText(
        'That did not work: Claude Code is not installed on this computer.',
      );
      await expect(finalOf(page, 5)).toHaveText('The script is ready.');
      await expect(replyBox(page, 5)).toBeVisible();
      // The text comes back with the field, to send again.
      await expect(replyBox(page, 5)).toHaveValue('Please add a closing question.');
      await showGroup(page, 'done');
      await screenshotBothThemes(page, 'suggestions-reply-failed');
    },
  );
});

test('an empty reply cannot be sent', async ({ session }) => {
  const asked: string[] = [];
  const all = [finished(5, 'The script is ready.')];
  await withStandIn(
    session,
    agentAnswer(() => all, asked),
    async (page) => {
      await showSuggestions(page);
      await expect(card(page, 5).getByRole('button', { name: 'Send' })).toBeDisabled();
      await replyBox(page, 5).fill('   ');
      await replyBox(page, 5).press('Enter');
      await expect(card(page, 5).getByRole('button', { name: 'Send' })).toBeDisabled();
      expect(asked).toEqual([]);
    },
  );
});

test('the preview lists the skills and the preferences the run will use, or says there are none', async ({
  session,
}) => {
  const none = { skills: [], preferences: [] };
  for (const [uses, name] of [
    [usesOfRun, 'suggestions-preview'],
    [none, 'suggestions-preview-none'],
  ] as const) {
    await withStandIn(
      session,
      agentAnswer(() => structuredClone(fresh), [], null, undefined, undefined, null, uses),
      async (page) => {
        await showSuggestions(page);
        const request = card(page, 1);
        const preview = request.locator('[data-preview]');
        await expect(preview).toContainText('Construct runs it with your coding agent');
        if (uses === none) {
          await expect(preview).toContainText('No skills found.');
          await expect(preview).toContainText('No preferences saved yet.');
          await expect(preview.locator('li')).toHaveCount(0);
        } else {
          await expect(preview.locator('[data-preview-list="skills"] li')).toHaveText(
            usesOfRun.skills,
          );
          await expect(preview.locator('[data-preview-list="preferences"] li')).toHaveText(
            usesOfRun.preferences,
          );
        }
        await preview.evaluate((element) => {
          element.scrollIntoView({ block: 'center' });
        });
        await screenshotBothThemes(page, name);
      },
    );
  }
});

/** What Construct knows of the work behind the first card. */
const knownFacts = [
  {
    kind: 'project',
    name: 'Construct Browser onboarding',
    link: 'https://github.com/acme/onboarding',
  },
  { kind: 'person', name: 'Priya Shah' },
  { kind: 'activity', name: 'Interview script review' },
];

const taskPage = 'https://tracker.example/issue/PRJ-9';
const workFolder = '/Users/anna/work/onboarding';

/** The options once a task exists: Implement it stands where Create a task was. */
const optionsWithTask = options.map((option) =>
  option.id === 'create_task'
    ? {
        id: 'implement',
        label: 'Implement it',
        does: 'Does the work of the task PRJ-9 in the folder of the work.',
      }
    : option,
);

test('a card shows what Construct knows of the work, and nothing it does not know', async ({
  session,
}) => {
  const all = [
    suggestion(1, {
      facts: knownFacts,
      task: { id: 'PRJ-9', link: taskPage },
      choices: optionsWithTask,
      links,
    }),
    suggestion(2, { kind: 'idea', from: 'you', what: 'Write the design changes up as a ticket' }),
  ];
  await withStandIn(
    session,
    agentAnswer(() => all),
    async (page) => {
      await showSuggestions(page);
      const knows = card(page, 1).locator('[data-knows]');
      await expect(knows).toContainText('What Construct knows about the work');
      await expect(knows.locator('[data-fact="task"]')).toContainText('Task PRJ-9');
      await expect(knows.locator('[data-fact="task"] button')).toHaveText('PRJ-9');
      await expect(knows.locator('[data-fact="project"]')).toContainText(
        'project Construct Browser onboarding',
      );
      // A fact with a link is a button; one without is text.
      await expect(knows.locator('[data-fact="project"] button')).toHaveCount(1);
      await expect(knows.locator('[data-fact="person"]')).toContainText('person Priya Shah');
      await expect(knows.locator('[data-fact="person"] button')).toHaveCount(0);
      await expect(knows.locator('[data-fact="activity"]')).toContainText(
        'activity Interview script review',
      );
      // With the task seen, Create a task is not offered; Implement it stands where it was.
      expect(await optionIds(card(page, 1))).toEqual(['do_it', 'implement', 'add_item', 'dismiss']);
      // Nothing known, nothing shown.
      await expect(card(page, 2).locator('[data-knows]')).toHaveCount(0);
      await card(page, 1).evaluate((element) => {
        element.scrollIntoView({ block: 'start' });
      });
      await screenshotBothThemes(page, 'suggestions-knows');
    },
  );
});

test('Create a task puts the task on the card and offers Implement it, which runs on that task', async ({
  session,
}) => {
  const asked: string[] = [];
  const all = [suggestion(1, { facts: knownFacts, links })];
  let finish: () => void = () => undefined;
  const ended = new Promise<void>((resolve) => {
    finish = resolve;
  });
  const withRun = (run: Fields): Fields =>
    suggestion(1, {
      facts: knownFacts,
      links,
      task: { id: 'PRJ-9', link: taskPage },
      choices: optionsWithTask,
      run,
    });
  await withStandIn(
    session,
    agentAnswer(
      () => all,
      asked,
      null,
      undefined,
      async (line) => {
        if (line.includes('"create_task"')) {
          all[0] = withRun({
            option: 'create_task',
            status: 'done',
            message: 'I made the task and put the interview questions in it.',
            folder: workFolder,
          });
          return JSON.stringify({ suggestion: all[0] });
        }
        all[0] = withRun({
          option: 'create_task',
          status: 'running',
          message: '',
          folder: workFolder,
        });
        await ended;
        all[0] = withRun({
          option: 'implement',
          status: 'done',
          message: 'The interview script is in the study folder; it follows the task.',
          folder: workFolder,
        });
        return JSON.stringify({ suggestion: all[0] });
      },
      null,
      usesOfRun,
      { folder: workFolder, generic: false },
    ),
    async (page) => {
      await showSuggestions(page);
      const request = card(page, 1);
      // Before: the facts, no task, Create a task offered, no Implement it.
      await expect(request.locator('[data-fact="task"]')).toHaveCount(0);
      expect(await optionIds(request)).toEqual(['do_it', 'create_task', 'add_item', 'dismiss']);
      await expect(request.locator('[data-preview-folder]')).toContainText(
        `It works in ${workFolder}.`,
      );
      await screenshotBothThemes(page, 'suggestions-before-task');

      await request.getByRole('button', { name: 'Create a task in the tracker' }).click();
      // After: done, the task is on the card, Create a task is gone, Implement it is there.
      await expect(groupHeadings(page)).toHaveText(['Done 1']);
      await expect(request.locator('[data-fact="task"]')).toContainText('Task PRJ-9');
      await expect(request.locator('[data-fact="folder"]')).toContainText(workFolder);
      await expect(finalOf(page, 1)).toContainText('I made the task');
      expect(await optionIds(request)).toEqual(['implement']);
      await expect(
        request.getByRole('button', { name: 'Create a task in the tracker' }),
      ).toHaveCount(0);
      await expect(request.locator('li[data-option="implement"]')).toContainText(
        'Does the work of the task PRJ-9',
      );
      await expect(request.locator('[data-preview-folder]')).toContainText(workFolder);
      await expect(replyBox(page, 1)).toBeVisible();
      await screenshotBothThemes(page, 'suggestions-task-made');

      await request.getByRole('button', { name: 'Implement it' }).click();
      await expect(groupHeadings(page)).toHaveText(['Running 1']);
      await expect(request).toContainText('Construct is working on it.');
      finish();
      await expect(groupHeadings(page)).toHaveText(['Done 1']);
      await expect(finalOf(page, 1)).toContainText('The interview script is in the study folder');
      // It is done: Implement it is not offered a second time, and the task stays.
      await expect(request.locator('li[data-option]')).toHaveCount(0);
      await expect(request.locator('[data-fact="task"]')).toContainText('Task PRJ-9');
      await screenshotBothThemes(page, 'suggestions-implemented');
      expect(asked).toEqual([
        `suggestion-run {"id":"${id(1)}","option":"create_task"}`,
        `suggestion-run {"id":"${id(1)}","option":"implement"}`,
      ]);
    },
  );
});

test('the preview says where the run works, and when that is the default folder', async ({
  session,
}) => {
  for (const [place, text] of [
    [{ folder: workFolder, generic: false }, `It works in ${workFolder}.`],
    [
      { folder: '/Users/anna', generic: true },
      'Nothing points to a project, so it works in your default folder, /Users/anna.',
    ],
    [{}, null],
  ] as const) {
    await withStandIn(
      session,
      agentAnswer(
        () => structuredClone(fresh),
        [],
        null,
        undefined,
        undefined,
        null,
        usesOfRun,
        place,
      ),
      async (page) => {
        await showSuggestions(page);
        const preview = card(page, 1).locator('[data-preview]');
        await expect(preview).toContainText('Construct runs it with your coding agent');
        if (text === null) {
          await expect(preview.locator('[data-preview-folder]')).toHaveCount(0);
        } else {
          await expect(preview.locator('[data-preview-folder]')).toHaveText(text);
        }
      },
    );
  }
});
