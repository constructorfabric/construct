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
    run: { option: 'do_it', status: 'done', message: 'The script is in the study folder.' },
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

/** What the stand-in agent answers: the suggestions, a dismiss, the settings, and its own status. */
function agentAnswer(
  list: () => Fields[],
  asked: string[] = [],
  dismissError: string | null = null,
): (line: string) => string {
  return (line) => {
    if (line === 'suggestions-all') {
      return JSON.stringify({ suggestions: list() });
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
      // Only Dismiss can be chosen from the app so far: the agent has no command for a run yet.
      await expect(request.getByRole('button', { name: 'Do it' })).toBeDisabled();
      await expect(request.getByRole('button', { name: 'Dismiss' })).toBeEnabled();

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
      await expect(groupHeadings(page)).toHaveText([
        'New 3',
        'Running 1',
        'Done 2',
        'Dismissed 1',
      ]);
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
