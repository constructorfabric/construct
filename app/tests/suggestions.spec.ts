import { mkdirSync, rmSync } from 'node:fs';
import path from 'node:path';
import type { ElectronApplication, Locator, Page } from '@playwright/test';
import { USER_NAME_CHANNEL } from '../src/agent-status';
import { agentSocketPath } from '../src/agent-socket';
import { settingsReply } from './dashboard-shared';
import { closeChat, expect, gate, recordOpenedLinks, test, withStandIn } from './fixtures';
import type { Session } from './fixtures';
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

const finished = (n: number, message: string, fields: Fields = {}): Fields =>
  suggestion(n, {
    what: 'Prepare the interview script for the onboarding study',
    run: { option: 'do_it', status: 'done', message },
    ...fields,
  });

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

/** The tabs of the page with their numbers. */
const tabLine = (page: Page) => page.locator('[data-tab]');

type Tab = 'new' | 'running' | 'done';

/** What the tabs say: each name and its number, which the badge sets right after it. */
const counts = (fresh: number, running = 0, done = 0): string[] => [
  `New${String(fresh)}`,
  `In progress${String(running)}`,
  `Done${String(done)}`,
];

const showTab = (page: Page, name: Tab) => page.locator(`[data-tab="${name}"]`).click();

/** The row of a suggestion in the list, and its detail view once opened. */
const row = (page: Page, n: number) => page.locator(`li[data-suggestion="${id(n)}"]`);
const card = (page: Page, n: number) => page.locator(`article[data-suggestion="${id(n)}"]`);

/** Opens a suggestion from the tab it is in, and waits for its detail view. */
async function openCard(page: Page, n: number, tab: Tab = 'new'): Promise<Locator> {
  await showTab(page, tab);
  await row(page, n).locator('[data-suggestion-open]').click();
  await expect(card(page, n)).toBeVisible();
  return card(page, n);
}

const back = (page: Page) => page.locator('#suggestions-back');

/** The turning loader of a row or a detail view, and the line of counts at the top of In progress. */
const loader = (target: Page | Locator) => target.locator('[data-run-loader]');
const progressLine = (page: Page) => page.locator('[data-progress-summary]');

/** The animations that run on the loaders of the page right now, by name. */
const turning = (page: Page) =>
  loader(page).evaluateAll((items) =>
    items.map((item) =>
      item
        .getAnimations()
        .filter((animation) => animation.playState === 'running')
        .map((animation) => (animation as CSSAnimation).animationName),
    ),
  );

/** The ids of the options of a row or a detail view, in the order shown. */
const optionIds = (target: Locator) =>
  target
    .locator('li[data-option]')
    .evaluateAll((items) => items.map((item) => item.getAttribute('data-option')));

test('with no suggestion the page says so, and the sidebar shows no count', async ({ session }) => {
  await withStandIn(
    session,
    agentAnswer(() => []),
    async (page) => {
      await showSuggestions(page);
      await expect(page.getByRole('heading', { name: 'Suggestions', level: 1 })).toBeVisible();
      await expect(page.locator('#suggestions-empty')).toContainText('No suggestions');
      await expect(tabLine(page)).toHaveText(counts(0));
      await expect(page.locator('#suggestions-list')).toHaveCount(0);
      await expect(sidebarCount(page)).toHaveCount(0);
      await screenshotBothThemes(page, 'suggestions-empty');
      for (const tab of ['running', 'done'] as const) {
        await showTab(page, tab);
        await expect(page.locator('#suggestions-empty')).toContainText('No suggestions');
        await screenshotBothThemes(page, `suggestions-empty-${tab}`);
      }
    },
  );
});

test('new suggestions are short rows with their options, and a click on a row opens everything the suggestion holds', async ({
  session,
}) => {
  await withStandIn(
    session,
    agentAnswer(() => structuredClone(fresh)),
    async (page) => {
      // The count is there before the page is opened, and no system notification is made for it.
      await expect(sidebarCount(page)).toHaveText('2');
      await showSuggestions(page);
      await expect(tabLine(page)).toHaveText(counts(2));

      // A row: the title, where it was seen under it, and the options by name at its end.
      const first = row(page, 1);
      await expect(first).toContainText(requestWhat);
      await expect(first).toContainText('Seen in Claude Code, 2 h ago');
      await expect(first.locator('blockquote')).toHaveCount(0);
      expect(await optionIds(first)).toEqual(['do_it', 'create_task', 'add_item', 'dismiss']);
      for (const option of options) {
        await expect(first.getByRole('button', { name: option.label, exact: true })).toBeEnabled();
      }
      await expect(row(page, 2)).toContainText('Seen in Codex, 3 h ago');
      await screenshotBothThemes(page, 'suggestions-new');

      // A click on the row opens the detail view with everything the card held.
      const request = await openCard(page, 1);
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
        await expect(request.locator(`li[data-option="${option.id}"] button`)).toBeEnabled();
      }
      await expect(page.locator('#suggestions-list')).toHaveCount(0);
      await screenshotBothThemes(page, 'suggestions-detail-new');

      // Back is an arrow in the header, beside the title, named Back and not by where it goes.
      await expect(back(page)).toHaveAccessibleName('Back');
      await expect(back(page)).toHaveText('');
      await expect(
        page.locator('header').getByRole('heading', { name: requestWhat }),
      ).toBeVisible();
      // Back returns to the list, on the tab it came from.
      await back(page).click();
      await expect(page.locator('[data-tab="new"]')).toHaveAttribute('aria-selected', 'true');
      await expect(tabLine(page)).toHaveText(counts(2));
      await expect(row(page, 1)).toBeVisible();

      const idea = await openCard(page, 2);
      await expect(idea).toContainText('Your idea');
      await expect(idea.getByText('Linked to')).toHaveCount(0);
    },
  );
});

/** Gives the window this content size and waits until the page reports the width. */
async function resize(
  app: ElectronApplication,
  page: Page,
  width: number,
  height: number,
): Promise<void> {
  await app.evaluate(
    ({ BrowserWindow }, size) => {
      BrowserWindow.getAllWindows()[0]?.setContentSize(size.width, size.height);
    },
    { width, height },
  );
  await expect.poll(() => page.evaluate(() => window.innerWidth)).toBe(width);
  // The list reads its own width: let it lay the rows out again.
  await page.waitForTimeout(300);
}

/** What the rows of the list show: whether anything is cut, and where the actions stand. */
interface RowLayout {
  readonly id: string;
  readonly cut: boolean;
  readonly lines: number;
  readonly titleLeft: number;
  readonly rowLeft: number;
  readonly rowRight: number;
  readonly actions: readonly {
    readonly left: number;
    readonly right: number;
    readonly top: number;
    readonly cut: boolean;
  }[];
}

const rowLayouts = (page: Page): Promise<RowLayout[]> =>
  page.evaluate(() =>
    [...document.querySelectorAll<HTMLElement>('#suggestions-list li[data-suggestion]')].map(
      (row) => {
        const title = row.querySelector<HTMLElement>('[data-row-title]');
        const where = title?.nextElementSibling;
        if (title === null || !(where instanceof HTMLElement)) {
          throw new Error('a row has no title or no source line');
        }
        const lineHeight = parseFloat(getComputedStyle(title).lineHeight);
        const box = row.getBoundingClientRect();
        const cut = (node: HTMLElement): boolean =>
          node.scrollWidth > node.clientWidth + 1 || node.scrollHeight > node.clientHeight + 1;
        return {
          id: row.dataset.suggestion ?? '',
          cut: cut(title) || cut(where),
          lines: Math.round(title.getBoundingClientRect().height / lineHeight),
          titleLeft: title.getBoundingClientRect().left,
          rowLeft: box.left,
          rowRight: box.right,
          actions: [...row.querySelectorAll<HTMLElement>('li[data-option] button')].map(
            (button) => {
              const rect = button.getBoundingClientRect();
              return { left: rect.left, right: rect.right, top: rect.top, cut: cut(button) };
            },
          ),
        };
      },
    ),
  );

test('with 30 suggestions every row shows its whole title, where it was seen and all its actions, laid out the same wide or narrow', async ({
  session,
}) => {
  const longTitle =
    'Prepare the long interview script for the onboarding study and send it to every person who took part in the first round of the usability tests this quarter';
  // Rows with four, two and one action, as the agent gives them.
  const many = Array.from({ length: 30 }, (_, n) =>
    suggestion(n + 1, {
      what: n === 0 ? longTitle : `Answer request number ${String(n + 1)}`,
      choices: n % 3 === 0 ? options : n % 3 === 1 ? [options[1], options[3]] : [options[3]],
    }),
  );
  await withStandIn(
    session,
    agentAnswer(() => structuredClone(many)),
    async (page, app) => {
      await showSuggestions(page);
      await expect(tabLine(page)).toHaveText(counts(30));
      // All of them were seen at the same time, so they stand in one step of age, with its count.
      await expect(page.locator('section[data-age]')).toHaveCount(1);
      await expect(page.locator('section[data-age] h2')).toContainText('30');
      await expect(page.locator('#suggestions-list li[data-suggestion]')).toHaveCount(30);
      const title = row(page, 1).locator('[data-row-title]');
      await expect(title).toHaveText(longTitle);

      // Narrow: the actions stand under the text, from its left edge, and nothing is cut.
      await resize(app, page, 760, 900);
      let layouts = await rowLayouts(page);
      expect(layouts).toHaveLength(30);
      expect(layouts[0]?.lines).toBeGreaterThan(1);
      for (const layout of layouts) {
        expect(layout.cut, `row ${layout.id} cuts its text`).toBe(false);
        expect(layout.actions.length).toBeGreaterThan(0);
        for (const action of layout.actions) {
          expect(action.cut).toBe(false);
          expect(action.left).toBeGreaterThanOrEqual(layout.rowLeft);
          expect(action.right).toBeLessThanOrEqual(layout.rowRight);
          expect(action.right).toBeLessThanOrEqual(760);
        }
        expect(layout.actions[0]?.left).toBeCloseTo(layout.titleLeft, 0);
      }
      await screenshotBothThemes(page, 'suggestions-many');

      // Wide: the actions stand at the end of the row, all ending at one edge.
      await resize(app, page, 1400, 900);
      layouts = await rowLayouts(page);
      const ends = new Set<number>();
      for (const layout of layouts) {
        expect(layout.cut, `row ${layout.id} cuts its text`).toBe(false);
        for (const action of layout.actions) {
          expect(action.cut).toBe(false);
          expect(action.right).toBeLessThanOrEqual(layout.rowRight);
        }
        // One line of buttons: they all stand at the same height.
        expect(new Set(layout.actions.map((action) => action.top)).size).toBe(1);
        ends.add(Math.round(layout.actions.at(-1)?.right ?? 0));
      }
      expect([...ends]).toHaveLength(1);
      await screenshotBothThemes(page, 'suggestions-many-wide');
    },
  );
});

test('the list is cut by how long ago a suggestion was seen, newest step first', async ({
  session,
}) => {
  await withStandIn(
    session,
    agentAnswer(() => [
      suggestion(1, { time: ago(3 * 24 * 3_600_000), what: 'Answer the first request' }),
      suggestion(2, { time: ago(20 * 60_000), what: 'Answer the second request' }),
      suggestion(3, { time: ago(4 * 24 * 3_600_000), what: 'Answer the third request' }),
    ]),
    async (page) => {
      await showSuggestions(page);
      const steps = page.locator('section[data-age]');
      await expect(steps).toHaveCount(2);
      await expect(steps.nth(0)).toHaveAttribute('data-age', 'hour');
      await expect(steps.nth(0).getByRole('heading')).toHaveText('Last hour1');
      await expect(steps.nth(0).locator('li[data-suggestion]')).toHaveCount(1);
      await expect(steps.nth(1)).toHaveAttribute('data-age', 'earlier');
      await expect(steps.nth(1).getByRole('heading')).toHaveText('Earlier2');
      await expect(steps.nth(1).locator('li[data-suggestion]')).toHaveCount(2);
      await screenshotBothThemes(page, 'suggestions-steps');
    },
  );
});

test('a click on an option does only the option, and back returns to the same place of the list', async ({
  session,
}) => {
  const asked: string[] = [];
  const many = Array.from({ length: 30 }, (_, n) =>
    suggestion(n + 1, { what: `Answer request number ${String(n + 1)}` }),
  );
  await withStandIn(
    session,
    agentAnswer(() => many, asked),
    async (page) => {
      await showSuggestions(page);
      await row(page, 1).getByRole('button', { name: 'Dismiss' }).click();
      await expect(tabLine(page)).toHaveText(counts(29));
      await expect(page.locator('article[data-suggestion]')).toHaveCount(0);
      expect(asked).toEqual([`suggestion-dismiss ${id(1)}`]);

      // The window scrolls the page, as the frame has no height of its own. The row is put in the
      // middle of the window, so the click that follows does not scroll it again.
      const scrolled = await row(page, 12).evaluate((item) => {
        item.scrollIntoView({ block: 'center' });
        return window.scrollY;
      });
      expect(scrolled).toBeGreaterThan(100);
      await row(page, 12).locator('[data-suggestion-open]').click();
      await expect(card(page, 12)).toBeVisible();
      await back(page).click();
      await expect(row(page, 12)).toBeVisible();
      const after = await page.evaluate(() => window.scrollY);
      expect(Math.abs(after - scrolled)).toBeLessThan(4);
    },
  );
});

test('one of each state: new, in progress and done tabs, a failed run is new again, and a dismissed one is nowhere', async ({
  session,
}) => {
  await withStandIn(
    session,
    agentAnswer(() => structuredClone(oneOfEach)),
    async (page) => {
      // The failed run is new again, so three are new: the two found and the one that failed.
      await expect(sidebarCount(page)).toHaveText('3');
      await showSuggestions(page);
      await expect(tabLine(page)).toHaveText(counts(3, 1, 2));
      await expect(page.getByText('Dismissed')).toHaveCount(0);
      await expect(page.locator('#suggestions-list li[data-suggestion]')).toHaveCount(3);
      await screenshotBothThemes(page, 'suggestions-new-with-failed-run');

      // A failed run is told in its detail view, which offers its options again.
      const failed = await openCard(page, 3);
      await expect(failed).toContainText(
        'The last run failed: Claude Code is not installed on this computer.',
      );
      expect(await optionIds(failed)).toEqual(['do_it', 'create_task', 'add_item', 'dismiss']);
      await screenshotBothThemes(page, 'suggestions-detail-failed');
      await back(page).click();

      // No loader anywhere among the new ones.
      await expect(loader(page)).toHaveCount(0);
      await expect(progressLine(page)).toHaveCount(0);

      // A run that goes on has no options to choose, a turning loader, and the line of counts.
      await showTab(page, 'running');
      await expect(page.locator('#suggestions-list li[data-suggestion]')).toHaveCount(1);
      await expect(row(page, 4).locator('li[data-option]')).toHaveCount(0);
      await expect(row(page, 4)).toContainText('Working on it');
      await expect(loader(row(page, 4))).toBeVisible();
      await expect(loader(page)).toHaveCount(1);
      expect(await turning(page)).toEqual([['_spin_1avxn_6']]);
      await expect(progressLine(page)).toHaveText('1 working now · 2 done');
      await screenshotBothThemes(page, 'suggestions-running');
      const running = await openCard(page, 4, 'running');
      await expect(running).toContainText('Construct is working on it.');
      await expect(running.locator('li[data-option]')).toHaveCount(0);
      await expect(loader(running)).toBeVisible();
      await expect(running.locator('[data-run-status="running"]')).toBeVisible();
      await screenshotBothThemes(page, 'suggestions-detail-running');
      await expect(back(page)).toHaveAccessibleName('Back');
      await back(page).click();
      await expect(page.locator('[data-tab="running"]')).toHaveAttribute('aria-selected', 'true');

      // Done: the run that ended, and the suggestion the person closed.
      await showTab(page, 'done');
      await expect(page.locator('#suggestions-list li[data-suggestion]')).toHaveCount(2);
      await expect(row(page, 5).locator('li[data-option]')).toHaveCount(0);
      await expect(row(page, 6).locator('li[data-option]')).toHaveCount(0);
      await expect(loader(page)).toHaveCount(0);
      await expect(progressLine(page)).toHaveCount(0);
      await screenshotBothThemes(page, 'suggestions-done');
      await expect(page.locator(`[data-suggestion="${id(7)}"]`)).toHaveCount(0);
      const done = await openCard(page, 5, 'done');
      await expect(loader(done)).toHaveCount(0);
      await expect(done.locator('[data-run-status]')).toHaveCount(0);
      await screenshotBothThemes(page, 'suggestions-detail-done');
    },
  );
});

/** A running suggestion among new and done ones, as the agent lists them. */
const progressList = [
  suggestion(1, { what: 'Reply to the vendor about the invoice', time: ago(25 * 60_000) }),
  suggestion(2, {
    kind: 'idea',
    from: 'you',
    what: 'Write the design changes up as a ticket',
    time: ago(3 * 3_600_000),
  }),
  suggestion(3, {
    from: 'Tom Hale',
    what: 'Send Tom the Q3 numbers',
    time: ago(40 * 60_000),
    run: { option: 'do_it', status: 'running', message: '' },
  }),
  suggestion(4, {
    what: 'Prepare the long interview script for the onboarding study and send it to every person who took part in the first round of the usability tests',
    time: ago(2 * 3_600_000),
    run: { option: 'do_it', status: 'running', message: '' },
  }),
  finished(5, 'The script is in the study folder.', { time: ago(5 * 3_600_000) }),
  finished(6, 'Sent to Priya.', {
    what: 'Book the room for the usability test',
    time: ago(30 * 3_600_000),
  }),
  suggestion(7, {
    what: 'Join the vendor call on Monday',
    time: ago(4 * 24 * 3_600_000),
    state: 'closed',
  }),
];

test('a suggestion that is being worked on shows a turning loader and the count of working and done ones, in both widths and themes', async ({
  session,
}) => {
  await withStandIn(
    session,
    agentAnswer(() => structuredClone(progressList)),
    async (page, app) => {
      await showSuggestions(page);
      await expect(tabLine(page)).toHaveText(counts(2, 2, 3));
      for (const width of [1280, 760]) {
        await resize(app, page, width, 900);
        await showTab(page, 'new');
        await expect(loader(page)).toHaveCount(0);
        await screenshotBothThemes(page, `suggestions-progress-new-${String(width)}`);

        await showTab(page, 'running');
        await expect(progressLine(page)).toHaveText('2 working now · 3 done');
        await expect(page.locator('#suggestions-list li[data-suggestion]')).toHaveCount(2);
        await expect(loader(page)).toHaveCount(2);
        expect(await turning(page)).toEqual([['_spin_1avxn_6'], ['_spin_1avxn_6']]);
        await screenshotBothThemes(page, `suggestions-progress-${String(width)}`);

        await showTab(page, 'done');
        await expect(loader(page)).toHaveCount(0);
        await screenshotBothThemes(page, `suggestions-progress-done-${String(width)}`);
      }
      await resize(app, page, 1280, 900);
      const detail = await openCard(page, 3, 'running');
      await expect(detail.locator('[data-run-status="running"]')).toContainText(
        'Construct is working on it.',
      );
      await expect(loader(detail)).toBeVisible();
      await screenshotBothThemes(page, 'suggestions-progress-detail');
      await resize(app, page, 760, 900);
      await screenshotBothThemes(page, 'suggestions-progress-detail-760');
    },
  );
});

test('only a run that is running shows a loader: a failed run, a done one and a closed suggestion do not', async ({
  session,
}) => {
  const all = [
    suggestion(1, {}),
    suggestion(2, { run: { option: 'do_it', status: 'failed', message: 'It did not start.' } }),
    finished(3, 'Done.'),
    // A suggestion the person closed is Done.
    suggestion(4, {
      state: 'closed',
      run: { option: 'do_it', status: 'done', message: 'Sent.' },
    }),
    suggestion(5, { run: { option: 'do_it', status: 'running', message: '' } }),
  ];
  await withStandIn(
    session,
    agentAnswer(() => structuredClone(all)),
    async (page) => {
      await showSuggestions(page);
      await expect(tabLine(page)).toHaveText(counts(2, 1, 2));
      for (const tab of ['new', 'done'] as const) {
        await showTab(page, tab);
        await expect(loader(page)).toHaveCount(0);
        await expect(page.locator('[data-row-status]')).toHaveCount(0);
      }
      await showTab(page, 'running');
      await expect(progressLine(page)).toHaveText('1 working now · 2 done');
      await expect(loader(page)).toHaveCount(1);
      await expect(loader(row(page, 5))).toBeVisible();
      const closed = await openCard(page, 4, 'done');
      await expect(loader(closed)).toHaveCount(0);
      await expect(closed.locator('[data-run-status]')).toHaveCount(0);
    },
  );
});

test('with nothing running the In progress tab says so, with the number of done ones and no loader', async ({
  session,
}) => {
  await withStandIn(
    session,
    agentAnswer(() => structuredClone([suggestion(1, {}), finished(5, 'Done.')])),
    async (page) => {
      await showSuggestions(page);
      await showTab(page, 'running');
      await expect(page.locator('#suggestions-empty')).toContainText('Nothing in progress');
      await expect(progressLine(page)).toHaveText('0 working now · 1 done');
      await expect(loader(page)).toHaveCount(0);
    },
  );
});

test('the loader turns slower when the person asks for less motion', async ({ session }) => {
  await withStandIn(
    session,
    agentAnswer(() => structuredClone(progressList)),
    async (page) => {
      await showSuggestions(page);
      await showTab(page, 'running');
      const duration = () =>
        loader(page)
          .first()
          .evaluate((item) => getComputedStyle(item).animationDuration);
      await expect.poll(duration).toBe('1s');
      // The DevTools protocol sets the preference; `page.emulateMedia` does not reach an Electron window.
      const cdp = await page.context().newCDPSession(page);
      await cdp.send('Emulation.setEmulatedMedia', {
        features: [{ name: 'prefers-reduced-motion', value: 'reduce' }],
      });
      await expect.poll(duration).toBe('2.4s');
      await expect(loader(page)).toHaveCount(2);
    },
  );
});

test('the sidebar rail keeps the count on the icon of Suggestions', async ({ session }) => {
  await withStandIn(
    session,
    agentAnswer(() => structuredClone(oneOfEach)),
    async (page) => {
      // The app starts on the Browser page with the sidebar as a rail already; New chat opens it.
      await page.locator('#chat-new').click();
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

test('Dismiss sends one command, removes the suggestion from every tab and lowers the count', async ({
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
      await row(page, 1).getByRole('button', { name: 'Dismiss' }).click();
      await expect(tabLine(page)).toHaveText(counts(1));
      await expect(sidebarCount(page)).toHaveText('1');
      for (const tab of ['new', 'running', 'done'] as const) {
        await showTab(page, tab);
        await expect(page.locator(`[data-suggestion="${id(1)}"]`)).toHaveCount(0);
      }
      expect(asked).toEqual([`suggestion-dismiss ${id(1)}`]);
    },
  );
});

test('a Dismiss the agent refuses is marked on the row and says why in the detail view, until it is not new', async ({
  session,
}) => {
  const all = structuredClone(fresh);
  await withStandIn(
    session,
    agentAnswer(() => all, [], 'suggestions are not available'),
    async (page) => {
      await showSuggestions(page);
      await row(page, 1).getByRole('button', { name: 'Dismiss' }).click();
      await expect(row(page, 1).locator('[data-row-problem]')).toHaveText('Needs a look');
      await expect(tabLine(page)).toHaveText(counts(2));
      await expect(sidebarCount(page)).toHaveText('2');
      await screenshotBothThemes(page, 'suggestions-dismiss-failed');
      const detail = await openCard(page, 1);
      await expect(detail.getByRole('alert')).toHaveText(
        'The suggestion could not be dismissed: suggestions are not available',
      );
      await screenshotBothThemes(page, 'suggestions-detail-dismiss-failed');
      await back(page).click();

      // The person did it another way: the next read finds it closed and the alert goes with it.
      const [first] = all;
      if (first === undefined) {
        throw new Error('the list has no first suggestion');
      }
      first.state = 'closed';
      await expect(tabLine(page)).toHaveText(counts(1, 0, 1), { timeout: 15_000 });
      await expect(page.locator('[data-row-problem]')).toHaveCount(0);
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
      await expect(tabLine(page)).toHaveText(counts(2));

      // Nobody is on the socket any more: the next connection finds no file.
      rmSync(agentSocketPath(session.env, process.platform), { force: true });
      // The window learns that the agent stopped within its status poll.
      await expect(page.locator('#suggestions-absent')).toContainText('The agent is not running', {
        timeout: 20_000,
      });
      await expect(page.locator('#suggestions-reading')).toHaveCount(0);
      await expect(tabLine(page)).toHaveCount(0);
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
      await expect(tabLine(page)).toHaveText(counts(2));

      // The agent still answers, but its status reply cannot be read: the window says `unknown`,
      // which is not a claim that the agent stopped.
      statusBroken = true;
      await expect(page.locator('#sidebar-agent-state-word')).toHaveText('unknown', {
        timeout: 20_000,
      });
      await expect(page.locator('#suggestions-absent')).toHaveCount(0);
      await expect(tabLine(page)).toHaveText(counts(2));
      await expect(sidebarCount(page)).toHaveText('2');

      // The person dismissed one meanwhile; the page reads again once the status says which.
      const [first] = all;
      if (first === undefined) {
        throw new Error('the list has no first suggestion');
      }
      first.state = 'dismissed';
      statusBroken = false;
      await expect(tabLine(page)).toHaveText(counts(1), { timeout: 20_000 });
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
      const detail = await openCard(page, 1);
      await detail.getByRole('button', { name: 'Priya Shah' }).click();
      await expect(page.getByRole('heading', { name: 'Priya Shah', level: 1 })).toBeVisible();
      await expect(page.locator('#memory-thing')).toContainText('Designs the onboarding screens.');
    },
  );
});

const finalOf = (page: Page, n: number) => card(page, n).locator(`#suggestion-${id(n)}-final`);
const replyBox = (page: Page, n: number) =>
  card(page, n).getByRole('textbox', { name: 'Tell Construct what to change' });

/** A done suggestion, open: it has the final message, one reply field and Close. */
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
      const done = await openCard(page, 5, 'done');
      await expect(finalOf(page, 5)).toContainText('The script is in the study folder.');
      await expect(finalOf(page, 5).locator('li')).toHaveCount(2);
      await expect(replyBox(page, 5)).toBeVisible();
      await expect(done.getByRole('textbox')).toHaveCount(1);
      await expect(done.getByRole('button', { name: 'Close' })).toBeVisible();
      await expect(done.locator('li[data-option]')).toHaveCount(0);
      await screenshotBothThemes(page, 'suggestions-final-message');
      await back(page).click();
      // A run that goes on shows its status alone: no message, no reply field, no Close.
      const running = await openCard(page, 4, 'running');
      await expect(running).toContainText('Construct is working on it.');
      await expect(running).not.toContainText('reading files');
      await expect(running.getByRole('textbox')).toHaveCount(0);
      await expect(running.getByRole('button', { name: 'Close' })).toHaveCount(0);
      await back(page).click();
      // A closed suggestion keeps its message to read, and takes a reply: it is closed already,
      // so there is no Close.
      const closed = await openCard(page, 6, 'done');
      await expect(finalOf(page, 6)).toHaveText('Sent to Priya.');
      await expect(replyBox(page, 6)).toBeVisible();
      await expect(closed.getByRole('button', { name: 'Close' })).toHaveCount(0);
    },
  );
});

test('the detail view of a done suggestion lists exactly the skills its run used, or says it used none', async ({
  session,
}) => {
  const all = [
    finished(5, 'The script is ready.', {
      run: {
        option: 'do_it',
        status: 'done',
        message: 'The script is ready.',
        skills: ['interview-script', 'slides'],
      },
    }),
    finished(6, 'Sent to Priya.'),
    finished(7, 'An older agent says nothing of skills.', {
      run: { option: 'do_it', status: 'done', message: 'An older agent says nothing of skills.' },
    }),
  ];
  await withStandIn(
    session,
    agentAnswer(() => structuredClone(all)),
    async (page) => {
      await showSuggestions(page);
      const used = await openCard(page, 5, 'done');
      await expect(used.locator('[data-run-skills]')).toContainText('Skills the run used');
      await expect(used.locator('[data-run-skills-list] li')).toHaveText([
        'interview-script',
        'slides',
      ]);
      await expect(used.locator('[data-run-skills-none]')).toHaveCount(0);
      await screenshotBothThemes(page, 'suggestions-detail-done-skills');
      await back(page).click();
      for (const n of [6, 7]) {
        const none = await openCard(page, n, 'done');
        await expect(none.locator('[data-run-skills-none]')).toHaveText('It used no skills.');
        await expect(none.locator('[data-run-skills-list]')).toHaveCount(0);
        await back(page).click();
      }
    },
  );
});

test('Close sends one command and keeps the final message to read, with the reply field to go on', async ({
  session,
}) => {
  const asked: string[] = [];
  const all = [finished(5, 'The script is ready.')];
  await withStandIn(
    session,
    agentAnswer(() => all, asked),
    async (page) => {
      await showSuggestions(page);
      await openCard(page, 5, 'done');
      await card(page, 5).getByRole('button', { name: 'Close' }).click();
      await expect(card(page, 5).getByRole('button', { name: 'Close' })).toHaveCount(0);
      // Closed is not the end: the person can still say what to change.
      await expect(replyBox(page, 5)).toBeVisible();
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
      await openCard(page, 5, 'done');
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
      await row(page, 1).getByRole('button', { name: 'Do it' }).click();
      await expect(tabLine(page)).toHaveText(counts(1, 1));
      await expect(sidebarCount(page)).toHaveText('1');
      await showTab(page, 'running');
      await expect(row(page, 1)).toContainText('Working on it');
      await expect(loader(row(page, 1))).toBeVisible();
      await expect(progressLine(page)).toHaveText('1 working now · 0 done');
      const detail = await openCard(page, 1, 'running');
      await expect(detail).toContainText('Construct is working on it.');
      await expect(loader(detail)).toBeVisible();
      finish();
      // The detail view stays on the suggestion while it moves to Done, and the loader stops with the run.
      await expect(detail).toHaveAttribute('data-group', 'done');
      await expect(loader(page)).toHaveCount(0);
      await expect(finalOf(page, 1)).toHaveText('The deck is in the shared folder.');
      expect(asked).toEqual([`suggestion-run {"id":"${id(1)}","option":"do_it"}`]);
      await back(page).click();
      await expect(tabLine(page)).toHaveText(counts(1, 0, 1));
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
      await row(page, 1).getByRole('button', { name: 'Do it' }).click();
      await expect(row(page, 1).locator('[data-row-problem]')).toHaveText('Needs a look');
      await expect(tabLine(page)).toHaveText(counts(2));
      const detail = await openCard(page, 1);
      await expect(detail.getByRole('alert')).toHaveText('That did not work: no folder to work in');
      await expect(detail.getByRole('button', { name: 'Do it' })).toBeEnabled();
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
      await row(page, 1).getByRole('button', { name: 'Add as my item' }).click();
      await expect(tabLine(page)).toHaveText(counts(1, 0, 1));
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
      await openCard(page, 5, 'done');
      await replyBox(page, 5).fill('Please make it twelve questions.\nKeep it short.');
      await replyBox(page, 5).press('Enter');
      // The status again: no old message, no field, no Close, no steps.
      const running = card(page, 5);
      await expect(running).toHaveAttribute('data-group', 'running');
      await expect(running).toContainText('Construct is working on it.');
      await expect(loader(running)).toBeVisible();
      await expect(running).not.toContainText('The script is ready.');
      await expect(running.getByRole('textbox')).toHaveCount(0);
      await expect(running.getByRole('button', { name: 'Close' })).toHaveCount(0);
      await screenshotBothThemes(page, 'suggestions-reply-running');
      finish();
      await expect(running).toHaveAttribute('data-group', 'done');
      await expect(loader(running)).toHaveCount(0);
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
      await openCard(page, 5, 'done');
      await replyBox(page, 5).fill('Please add a closing question.');
      await card(page, 5).getByRole('button', { name: 'Send' }).click();
      await expect(card(page, 5).getByRole('alert')).toHaveText(
        'That did not work: Claude Code is not installed on this computer.',
      );
      await expect(finalOf(page, 5)).toHaveText('The script is ready.');
      await expect(replyBox(page, 5)).toBeVisible();
      // The text comes back with the field, to send again.
      await expect(replyBox(page, 5)).toHaveValue('Please add a closing question.');
      await expect(replyBox(page, 5)).toBeFocused();
      await screenshotBothThemes(page, 'suggestions-reply-failed');
    },
  );
});

/** Shows another name than the account's in the sidebar, so that a screenshot shows nobody real. */
async function showAccountName(app: ElectronApplication, page: Page, name: string): Promise<void> {
  await app.evaluate(
    ({ ipcMain }, { channel, shown }) => {
      ipcMain.removeHandler(channel);
      ipcMain.handle(channel, () => shown);
    },
    { channel: USER_NAME_CHANNEL, shown: name },
  );
  await page.reload();
}

test('a closed suggestion with a finished run takes a reply: in progress while it runs, Done again with the new message', async ({
  session,
}) => {
  const asked: string[] = [];
  const all = [
    finished(5, 'The script is ready.', { state: 'closed' }),
    suggestion(6, {
      state: 'closed',
      from: 'Priya Shah',
      what: 'Book the room for the usability test',
    }),
  ];
  const ended = gate();
  await withStandIn(
    session,
    agentAnswer(
      () => all,
      asked,
      null,
      async () => {
        // The agent keeps the suggestion closed while the session goes on with its run.
        const run = all[0]?.run as { status: string };
        run.status = 'running';
        await ended.promise;
        all[0] = finished(5, 'The script now has twelve questions.', { state: 'closed' });
        return JSON.stringify({ suggestion: all[0] });
      },
    ),
    async (page, app) => {
      await showAccountName(app, page, 'Anna');
      await showSuggestions(page);
      await expect(tabLine(page)).toHaveText(counts(0, 0, 2));
      const closed = await openCard(page, 5, 'done');
      await expect(closed).toHaveAttribute('data-group', 'done');
      await expect(finalOf(page, 5)).toHaveText('The script is ready.');
      // Closed already: the field to say what to change, and no Close. A closed suggestion that
      // Construct did not run has no field.
      await expect(replyBox(page, 5)).toBeVisible();
      await expect(closed.getByRole('button', { name: 'Close' })).toHaveCount(0);
      // The end of the card, above the chat bar that floats over the page.
      await page.mouse.wheel(0, 600);
      await expect(closed.getByText('Construct carries on in the same session')).toBeInViewport();
      await screenshotBothThemes(page, 'suggestions-closed-reply');
      await replyBox(page, 5).fill('Please make it twelve questions.');
      await replyBox(page, 5).press('Enter');
      // Back among those in progress: the status, no old message, no field.
      await expect(closed).toHaveAttribute('data-group', 'running');
      await expect(closed).toContainText('Construct is working on it.');
      await expect(loader(closed)).toBeVisible();
      await expect(closed).not.toContainText('The script is ready.');
      await expect(closed.getByRole('textbox')).toHaveCount(0);
      expect(asked).toHaveLength(1);
      expect(JSON.parse((asked[0] as string).slice('suggestion-reply '.length))).toEqual({
        id: id(5),
        reply: 'Please make it twelve questions.',
      });
      ended.release();
      await expect(closed).toHaveAttribute('data-group', 'done');
      await expect(loader(closed)).toHaveCount(0);
      await expect(finalOf(page, 5)).toHaveText('The script now has twelve questions.');
      await expect(replyBox(page, 5)).toHaveValue('');
      await back(page).click();
      await expect(tabLine(page)).toHaveText(counts(0, 0, 2));
      const bare = await openCard(page, 6, 'done');
      await expect(bare.getByRole('textbox')).toHaveCount(0);
    },
  );
});

test('a reply to a closed suggestion that fails says so and leaves the card closed and done, with its field', async ({
  session,
}) => {
  const all = [finished(5, 'The script is ready.', { state: 'closed' })];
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
      const closed = await openCard(page, 5, 'done');
      await replyBox(page, 5).fill('Please add a closing question.');
      await closed.getByRole('button', { name: 'Send' }).click();
      await expect(closed.getByRole('alert')).toHaveText(
        'That did not work: Claude Code is not installed on this computer.',
      );
      await expect(closed).toHaveAttribute('data-group', 'done');
      await expect(finalOf(page, 5)).toHaveText('The script is ready.');
      await expect(replyBox(page, 5)).toHaveValue('Please add a closing question.');
      await back(page).click();
      await expect(tabLine(page)).toHaveText(counts(0, 0, 1));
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
      await openCard(page, 5, 'done');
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
        const request = await openCard(page, 1);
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
      const knows = (await openCard(page, 1)).locator('[data-knows]');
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
      await screenshotBothThemes(page, 'suggestions-knows');
      // Nothing known, nothing shown.
      await back(page).click();
      await expect((await openCard(page, 2)).locator('[data-knows]')).toHaveCount(0);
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
      const request = await openCard(page, 1);
      // Before: the facts, no task, Create a task offered, no Implement it.
      await expect(request.locator('[data-fact="task"]')).toHaveCount(0);
      expect(await optionIds(request)).toEqual(['do_it', 'create_task', 'add_item', 'dismiss']);
      await expect(request.locator('[data-preview-folder]')).toContainText(
        `It works in ${workFolder}.`,
      );
      await screenshotBothThemes(page, 'suggestions-before-task');

      await request.getByRole('button', { name: 'Create a task in the tracker' }).click();
      // After: done, the task is on the card, Create a task is gone, Implement it is there.
      await expect(request).toHaveAttribute('data-group', 'done');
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
      await expect(request).toHaveAttribute('data-group', 'running');
      await expect(request).toContainText('Construct is working on it.');
      finish();
      await expect(request).toHaveAttribute('data-group', 'done');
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
        const preview = (await openCard(page, 1)).locator('[data-preview]');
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

/** What the stand-in agent says of one run's steps. */
interface Transcript {
  running: boolean;
  session: string;
  entries: { seq: number; kind: 'text' | 'tool' | 'reply'; text: string }[];
}

/** Adds one step to a transcript, with the next number. */
function step(transcript: Transcript, kind: 'text' | 'tool' | 'reply', text: string): void {
  transcript.entries.push({ seq: (transcript.entries.at(-1)?.seq ?? 0) + 1, kind, text });
}

/** The steps of a made-up run, as a coding agent leaves them. */
function sixSteps(running: boolean): Transcript {
  const transcript: Transcript = { running, session: 'session-4', entries: [] };
  step(transcript, 'text', 'I will read the study notes and the template of the script first.');
  step(transcript, 'tool', 'Reading notes/onboarding-study.md');
  step(transcript, 'tool', 'Reading templates/interview-script.md');
  step(transcript, 'text', 'The template has ten questions. I will adapt them for the first week.');
  step(transcript, 'tool', 'Writing onboarding-study-script.md');
  step(transcript, 'tool', 'Running git status --short');
  return transcript;
}

/**
 * Wraps the stand-in's answers with the steps of the runs and the way to open one in the Claude
 * desktop app. `asked` gets every line of those two commands, as the agent receives it.
 */
function withProgress(
  base: (line: string) => string | Promise<string>,
  transcripts: Record<string, Transcript>,
  asked: string[] = [],
  session: (line: string) => string = () =>
    JSON.stringify({ error: 'this run has no session to continue' }),
): (line: string) => string | Promise<string> {
  return (line) => {
    if (line.startsWith('suggestion-progress ')) {
      asked.push(line);
      const { id: wanted, after } = JSON.parse(line.slice('suggestion-progress '.length)) as {
        id: string;
        after: number;
      };
      const transcript = transcripts[wanted];
      if (transcript === undefined) {
        return JSON.stringify({ error: 'no suggestion has this id' });
      }
      return JSON.stringify({
        running: transcript.running,
        session: transcript.session,
        last: transcript.entries.at(-1)?.seq ?? 0,
        entries: transcript.entries.filter((entry) => entry.seq > after),
      });
    }
    if (line.startsWith('suggestion-session ')) {
      asked.push(line);
      return session(line);
    }
    return base(line);
  };
}

const stepsOf = (target: Locator) => target.locator('[data-run-steps] li');

/** How far the list of steps is from its end, in pixels. */
const fromEnd = (target: Locator) =>
  target
    .locator('[data-run-steps]')
    .evaluate((list) => list.scrollHeight - list.scrollTop - list.clientHeight);

const waited = { timeout: 15_000 };

test('a running suggestion shows what the agent does as it goes, and its row shows the latest step', async ({
  session,
}) => {
  const asked: string[] = [];
  const transcript = sixSteps(true);
  const all = [suggestion(4, { run: { option: 'do_it', status: 'running', message: '' } })];
  await withStandIn(
    session,
    withProgress(
      agentAnswer(() => structuredClone(all)),
      { [id(4)]: transcript },
      asked,
    ),
    async (page, app) => {
      await showSuggestions(page);
      await showTab(page, 'running');
      // The row shows the latest step under its title, in one line.
      const latest = row(page, 4).locator('[data-row-latest]');
      await expect(latest).toHaveText('Running git status --short', waited);
      const style = await latest.evaluate((node) => getComputedStyle(node).whiteSpace);
      expect(style).toBe('nowrap');
      step(transcript, 'tool', 'Using skill create-ticket');
      await expect(latest).toHaveText('Using skill create-ticket', waited);

      // The detail view shows every step, in order: the agent's words and a line for each tool.
      const detail = await openCard(page, 4, 'running');
      await expect(detail).toContainText('Construct is working on it.');
      await expect(stepsOf(detail)).toHaveCount(7, waited);
      await expect(stepsOf(detail).nth(0)).toHaveAttribute('data-step', 'text');
      await expect(stepsOf(detail).nth(1)).toHaveText('Reading notes/onboarding-study.md');
      await expect(stepsOf(detail).nth(1)).toHaveAttribute('data-step', 'tool');
      await expect(stepsOf(detail).nth(6)).toHaveText('Using skill create-ticket');
      await expect(detail.getByRole('button', { name: 'Show the steps' })).toHaveCount(0);
      await expect(detail.getByRole('textbox')).toHaveCount(0);
      await screenshotBothThemes(page, 'run-progress-running');

      // A new step appears in place, and the list follows it while the person has not scrolled up.
      for (let n = 0; n < 30; n += 1) {
        step(transcript, 'tool', `Reading src/file-${String(n)}.ts`);
      }
      await expect(stepsOf(detail)).toHaveCount(37, waited);
      await expect.poll(() => fromEnd(detail), waited).toBeLessThan(24);
      step(transcript, 'text', 'Everything is read, now the changes.');
      await expect(stepsOf(detail)).toHaveCount(38, waited);
      await expect.poll(() => fromEnd(detail), waited).toBeLessThan(24);

      // Once the person scrolls up to read, the list stays where they are.
      await detail.locator('[data-run-steps]').evaluate((list) => {
        list.scrollTop = 0;
        list.dispatchEvent(new Event('scroll'));
      });
      step(transcript, 'tool', 'Editing src/lib.rs');
      await expect(stepsOf(detail)).toHaveCount(39, waited);
      expect(await detail.locator('[data-run-steps]').evaluate((list) => list.scrollTop)).toBe(0);

      // Each ask is for what came after the last step it has.
      const afters = asked.map((line) => JSON.parse(line.slice(line.indexOf('{'))).after as number);
      expect(afters[0]).toBe(0);
      expect(afters.at(-1)).toBeGreaterThan(30);
      expect(afters).toEqual([...afters].sort((a, b) => a - b));

      // At 760 wide nothing sticks out of the page.
      await resize(app, page, 760, 900);
      const width = await detail.evaluate((node) => ({
        scroll: document.documentElement.scrollWidth,
        inner: window.innerWidth,
        node: node.getBoundingClientRect().right,
      }));
      expect(width.scroll).toBeLessThanOrEqual(width.inner);
      expect(width.node).toBeLessThanOrEqual(width.inner);
    },
  );
});

test('when the run ends the page stops asking, and the steps stay under Show the steps, above the final message', async ({
  session,
}) => {
  const asked: string[] = [];
  const transcript = sixSteps(true);
  const all = [suggestion(4, { run: { option: 'do_it', status: 'running', message: '' } })];
  await withStandIn(
    session,
    withProgress(
      agentAnswer(() => structuredClone(all)),
      { [id(4)]: transcript },
      asked,
    ),
    async (page) => {
      await showSuggestions(page);
      const detail = await openCard(page, 4, 'running');
      await expect(stepsOf(detail)).toHaveCount(6, waited);
      // The run ends with one more step, which the page has not asked for yet.
      step(transcript, 'tool', 'Running git push');
      transcript.running = false;
      all[0] = suggestion(4, {
        what: 'Prepare the interview script for the onboarding study',
        run: {
          option: 'do_it',
          status: 'done',
          message: 'The script is in the study folder.',
          began: true,
        },
      });
      await expect(detail).toHaveAttribute('data-group', 'done', waited);
      await expect(loader(page)).toHaveCount(0);
      // Collapsed: the line that opens them, and no list.
      const toggle = detail.getByRole('button', { name: 'Show the steps' });
      await expect(toggle).toHaveAttribute('aria-expanded', 'false');
      await expect(stepsOf(detail)).toHaveCount(0);
      // Above the final message.
      const above = await toggle.evaluate(
        (button, final) => {
          const message = document.querySelector(final);
          return message !== null && !!(button.compareDocumentPosition(message) & 4);
        },
        `#suggestion-${id(4)}-final`,
      );
      expect(above).toBe(true);
      await screenshotBothThemes(page, 'run-progress-done-collapsed');
      await toggle.click();
      await expect(detail.getByRole('button', { name: 'Hide the steps' })).toHaveAttribute(
        'aria-expanded',
        'true',
      );
      await expect(stepsOf(detail)).toHaveCount(7);
      await expect(stepsOf(detail).last()).toHaveText('Running git push');
      await detail.locator('[data-steps-toggle]').evaluate((button) => {
        button.scrollIntoView({ block: 'start' });
      });
      await screenshotBothThemes(page, 'run-progress-done-expanded');
      // The reply field stays, with its label, and the page asks no more.
      await expect(replyBox(page, 4)).toBeVisible();
      await expect(detail.getByText('Tell Construct what to change')).toBeVisible();
      const count = asked.length;
      await page.waitForTimeout(4500);
      expect(asked.length).toBe(count);
    },
  );
});

test('the steps of a finished run show for a run the page was not open for', async ({
  session,
}) => {
  const all = [finished(5, 'The script is ready.', { session: 'session-5' })];
  const transcript = sixSteps(false);
  await withStandIn(
    session,
    withProgress(
      agentAnswer(() => structuredClone(all)),
      { [id(5)]: transcript },
    ),
    async (page) => {
      await showSuggestions(page);
      const detail = await openCard(page, 5, 'done');
      await detail.getByRole('button', { name: 'Show the steps' }).click();
      await expect(stepsOf(detail)).toHaveCount(6);
    },
  );
});

test('a reply is offered to a run that failed after it began, and not to one that never began', async ({
  session,
}) => {
  const asked: string[] = [];
  const stopped = 'Interrupted: the agent was restarted';
  const all = [
    suggestion(1, {
      what: 'Answer the review comments on the sidebar pull request',
      run: { option: 'do_it', status: 'failed', message: stopped, began: true },
    }),
    suggestion(2, {
      what: 'Send Tom the Q3 numbers',
      run: { option: 'do_it', status: 'failed', message: 'Claude Code is not installed.' },
    }),
  ];
  await withStandIn(
    session,
    withProgress(
      agentAnswer(
        () => structuredClone(all),
        asked,
        null,
        () =>
          JSON.stringify({
            suggestion: { ...all[0], run: { ...(all[0]?.run as Fields), status: 'running' } },
          }),
      ),
      {},
    ),
    async (page) => {
      await showSuggestions(page);
      const began = await openCard(page, 1);
      await expect(began.getByText('Tell Construct what to change')).toBeVisible();
      await expect(began).toContainText('The run stopped before it was done');
      await expect(began).toContainText(stopped);
      await expect(replyBox(page, 1)).toBeVisible();
      await expect(began.getByRole('button', { name: 'Close' })).toHaveCount(0);
      // The options of the card are still there: the person can start again from scratch.
      expect(await optionIds(began)).toEqual(['do_it', 'create_task', 'add_item', 'dismiss']);
      await screenshotBothThemes(page, 'run-progress-failed-reply');
      await replyBox(page, 1).fill('Pick it up from the second comment.');
      await replyBox(page, 1).press('Enter');
      await expect.poll(() => asked.length, waited).toBe(1);
      expect(JSON.parse(asked[0]?.slice('suggestion-reply '.length) ?? '{}')).toEqual({
        id: id(1),
        reply: 'Pick it up from the second comment.',
      });
      await back(page).click();

      const never = await openCard(page, 2);
      await expect(never.getByRole('textbox')).toHaveCount(0);
      await expect(never.getByText('Tell Construct what to change')).toHaveCount(0);
      await expect(never).toContainText('Claude Code is not installed.');
    },
  );
});

const runSession = '0f8c2d1e-7b44-4c8a-9a51-3d2e6b7c9a10';

/** The Claude desktop app, as far as the page can tell: a folder in the person's own Applications. */
const withDesktopApp = (session: Session): void => {
  mkdirSync(path.join(session.homeDir, 'Applications', 'Claude.app'), { recursive: true });
};

test('Continue in Claude opens the run’s own session by its link, and never clicks it for a check', async ({
  session,
}) => {
  withDesktopApp(session);
  const asked: string[] = [];
  const all = [
    finished(5, 'The script is ready.', {
      run: { option: 'do_it', status: 'done', message: 'The script is ready.', began: true },
    }),
  ];
  await withStandIn(
    session,
    withProgress(
      agentAnswer(() => structuredClone(all)),
      { [id(5)]: sixSteps(false) },
      asked,
      () =>
        JSON.stringify({
          session: runSession,
          kept: true,
          folder: '/Users/anna/work/study',
          last: 'The script is ready.',
        }),
    ),
    async (page, app) => {
      const opened = await recordOpenedLinks(app);
      await showSuggestions(page);
      const detail = await openCard(page, 5, 'done');
      const button = detail.getByRole('button', { name: 'Continue in Claude' });
      await expect(button).toBeVisible();
      await expect(detail).toContainText('Opens this session in the Claude desktop app.');
      expect(await opened()).toEqual([]);
      await detail.locator('[data-continue]').evaluate((block) => {
        block.scrollIntoView({ block: 'center' });
      });
      await screenshotBothThemes(page, 'run-progress-continue');
      await button.click();
      await expect.poll(opened, waited).toEqual([`claude://resume?session=${runSession}`]);
      await expect(detail.locator('[data-continue-failed]')).toHaveCount(0);
      // The agent was asked about the suggestion and nothing more.
      expect(new Set(asked.filter((line) => line.startsWith('suggestion-session')))).toEqual(
        new Set([`suggestion-session {"id":"${id(5)}"}`]),
      );
    },
  );
});

test('Continue in Claude starts a new session in the run’s folder when Claude Code has lost its session', async ({
  session,
}) => {
  withDesktopApp(session);
  const all = [
    finished(5, 'The script is ready.', {
      run: { option: 'do_it', status: 'done', message: 'The script is ready.', began: true },
    }),
  ];
  await withStandIn(
    session,
    withProgress(
      agentAnswer(() => structuredClone(all)),
      { [id(5)]: sixSteps(false) },
      [],
      () =>
        JSON.stringify({
          session: runSession,
          kept: false,
          folder: '/Users/anna/work/study',
          last: 'The script is ready.',
        }),
    ),
    async (page, app) => {
      const opened = await recordOpenedLinks(app);
      await showSuggestions(page);
      const detail = await openCard(page, 5, 'done');
      await expect(detail).toContainText('no longer has this session');
      await detail.getByRole('button', { name: 'Continue in Claude' }).click();
      await expect.poll(async () => (await opened()).length, waited).toBe(1);
      const link = new URL((await opened())[0] ?? '');
      expect(`${link.protocol}//${link.host}${link.pathname}`).toBe('claude://code/new');
      expect(link.searchParams.get('folder')).toBe('/Users/anna/work/study');
      expect(link.searchParams.get('q')).toContain('The script is ready.');
    },
  );
});

test('Continue in Claude says why when the link is not taken, and is not offered when the agent has no session', async ({
  session,
}) => {
  withDesktopApp(session);
  const all = [
    finished(5, 'The script is ready.', {
      run: { option: 'do_it', status: 'done', message: 'The script is ready.', began: true },
    }),
  ];
  await withStandIn(
    session,
    withProgress(
      agentAnswer(() => structuredClone(all)),
      { [id(5)]: sixSteps(false) },
      [],
      () =>
        JSON.stringify({
          session: runSession,
          kept: true,
          folder: '/w',
          last: 'The script is ready.',
        }),
    ),
    async (page, app) => {
      await app.evaluate(({ shell }) => {
        shell.openExternal = () => Promise.reject(new Error('no program takes this link'));
      });
      await showSuggestions(page);
      const detail = await openCard(page, 5, 'done');
      await detail.getByRole('button', { name: 'Continue in Claude' }).click();
      await expect(detail.locator('[data-continue-failed]')).toHaveText(
        'Claude did not open the session: no program takes this link',
        waited,
      );
    },
  );

  // An older agent, a run with no session, an answer that is none: no button at all.
  for (const answer of [
    JSON.stringify({ error: 'unknown command' }),
    JSON.stringify({ error: 'this run has no session to continue' }),
    'not json',
  ]) {
    await withStandIn(
      session,
      withProgress(
        agentAnswer(() => structuredClone(all)),
        { [id(5)]: sixSteps(false) },
        [],
        () => answer,
      ),
      async (page) => {
        await showSuggestions(page);
        const detail = await openCard(page, 5, 'done');
        await expect(replyBox(page, 5)).toBeVisible();
        await page.waitForTimeout(500);
        await expect(detail.getByRole('button', { name: 'Continue in Claude' })).toHaveCount(0);
      },
    );
  }
});

test('an agent without the steps leaves the page as it was: one status, no list, no extra asks', async ({
  session,
}) => {
  const asked: string[] = [];
  const all = [suggestion(4, { run: { option: 'do_it', status: 'running', message: '' } })];
  await withStandIn(
    session,
    (line) => {
      if (line.startsWith('suggestion-progress ') || line.startsWith('suggestion-session ')) {
        asked.push(line);
        return JSON.stringify({ error: 'unknown command', command: line.split(' ')[0] });
      }
      return agentAnswer(() => structuredClone(all))(line);
    },
    async (page) => {
      await showSuggestions(page);
      await showTab(page, 'running');
      await expect(row(page, 4)).toContainText('Working on it');
      await expect(row(page, 4).locator('[data-row-latest]')).toHaveCount(0);
      const detail = await openCard(page, 4, 'running');
      await expect(detail).toContainText('This page updates when the run ends.');
      await expect(detail.locator('[data-run-steps]')).toHaveCount(0);
      await expect(detail.locator('[data-run-steps-starting]')).toHaveCount(0);
      const progressAsks = (): number =>
        asked.filter((l) => l.startsWith('suggestion-progress ')).length;
      await expect.poll(progressAsks, waited).toBeGreaterThan(0);
      const count = progressAsks();
      await page.waitForTimeout(4500);
      expect(progressAsks()).toBe(count);
    },
  );
});

test('a run with no step yet says it is starting', async ({ session }) => {
  const all = [suggestion(4, { run: { option: 'do_it', status: 'running', message: '' } })];
  await withStandIn(
    session,
    withProgress(
      agentAnswer(() => structuredClone(all)),
      { [id(4)]: { running: true, session: 'session-4', entries: [] } },
    ),
    async (page) => {
      await showSuggestions(page);
      await showTab(page, 'running');
      await expect(row(page, 4).locator('[data-row-latest]')).toHaveText('Starting up…', waited);
      const detail = await openCard(page, 4, 'running');
      await expect(detail.locator('[data-run-steps-starting]')).toBeVisible();
    },
  );
});

/** The bar over the tabs: the whole bar, and what it says. */
const runningBar = (page: Page) => page.locator('[data-running-bar]');
const barHead = (page: Page) => page.locator('[data-bar-head]');
const barLatest = (page: Page) => page.locator('[data-bar-latest]');

const going = { option: 'do_it', status: 'running', message: '' };

test('a bar over every tab tells that a run goes on and what it does, and a click opens In progress', async ({
  session,
}) => {
  const transcript = sixSteps(true);
  const all = [
    suggestion(1, {}),
    suggestion(4, { what: 'Send Tom the Q3 numbers', run: going }),
    finished(5, 'The script is ready.'),
  ];
  await withStandIn(
    session,
    withProgress(
      agentAnswer(() => structuredClone(all)),
      { [id(4)]: transcript },
    ),
    async (page) => {
      await showSuggestions(page);
      for (const tab of ['new', 'done'] as const) {
        await showTab(page, tab);
        await expect(runningBar(page)).toHaveAttribute('data-running-bar', 'one');
        await expect(barHead(page)).toHaveText('Working on: Send Tom the Q3 numbers');
        await expect(barLatest(page)).toHaveText('Running git status --short', waited);
        await expect(page.locator('[data-bar-loader]')).toBeVisible();
        await screenshotBothThemes(page, `running-bar-${tab}`);
      }
      // The steps go on: the bar follows them on a tab that has no row of the run.
      step(transcript, 'tool', 'Using skill create-ticket');
      await expect(barLatest(page)).toHaveText('Using skill create-ticket', waited);

      // The bar opens In progress, where it stays as a status with nothing left to open.
      await showTab(page, 'new');
      await expect(page.locator('#suggestions-list li[data-suggestion]')).toHaveCount(1);
      await page.locator('button[data-running-bar]').click();
      await expect(page.locator('[data-tab="running"]')).toHaveAttribute('aria-selected', 'true');
      await expect(row(page, 4)).toBeVisible();
      await expect(row(page, 1)).toHaveCount(0);
      await expect(page.locator('button[data-running-bar]')).toHaveCount(0);
      await expect(runningBar(page)).toHaveCount(1);
      await expect(barLatest(page)).toHaveText('Using skill create-ticket');
      await expect(row(page, 4).locator('[data-row-latest]')).toHaveText(
        'Using skill create-ticket',
      );
      await screenshotBothThemes(page, 'running-bar-running');

      // A suggestion's own page has its own panel, and no bar over it.
      await openCard(page, 4, 'running');
      await expect(runningBar(page)).toHaveCount(0);
      await back(page).click();
      await expect(runningBar(page)).toHaveCount(1);
    },
  );
});

test('with several runs the bar says how many and shows the latest step of the first that has one', async ({
  session,
}) => {
  const first: Transcript = { running: true, session: 'session-3', entries: [] };
  const second = sixSteps(true);
  const all = [
    suggestion(3, { what: 'Send Tom the Q3 numbers', run: going }),
    suggestion(4, { what: 'Prepare the interview script for the onboarding study', run: going }),
    suggestion(6, { run: going, what: 'Book the room for the usability test' }),
    finished(5, 'The script is ready.'),
  ];
  await withStandIn(
    session,
    withProgress(
      agentAnswer(() => structuredClone(all)),
      {
        [id(3)]: first,
        [id(4)]: second,
        [id(6)]: { running: true, session: 'session-6', entries: [] },
      },
    ),
    async (page) => {
      await showSuggestions(page);
      await expect(runningBar(page)).toHaveAttribute('data-running-bar', 'many');
      await expect(barHead(page)).toHaveText('Working on 3 suggestions');
      await expect(barLatest(page)).toHaveText(
        'Prepare the interview script for the onboarding study: Running git status --short',
        waited,
      );
      await screenshotBothThemes(page, 'running-bar-several');
      // The first of the list speaks as soon as it has a step.
      step(first, 'text', 'Collecting the numbers.');
      await expect(barLatest(page)).toHaveText(
        'Send Tom the Q3 numbers: Collecting the numbers.',
        waited,
      );
    },
  );

  // No run has a step yet.
  await withStandIn(
    session,
    withProgress(
      agentAnswer(() => structuredClone(all)),
      {
        [id(3)]: { running: true, session: 'session-3', entries: [] },
        [id(4)]: { running: true, session: 'session-4', entries: [] },
        [id(6)]: { running: true, session: 'session-6', entries: [] },
      },
    ),
    async (page) => {
      await showSuggestions(page);
      await expect(barLatest(page)).toHaveText('Starting up…', waited);
    },
  );
});

test('the bar is there only while a run goes on, and an agent without the steps leaves its title alone', async ({
  session,
}) => {
  const all: Fields[] = [suggestion(1, {}), finished(5, 'The script is ready.')];
  await withStandIn(
    session,
    withProgress(
      agentAnswer(() => structuredClone(all)),
      { [id(4)]: sixSteps(true) },
    ),
    async (page) => {
      await showSuggestions(page);
      for (const tab of ['new', 'running', 'done'] as const) {
        await showTab(page, tab);
        await expect(runningBar(page)).toHaveCount(0);
      }
      // A run starts: the next read of the list brings the bar, over the tab the person is on.
      await showTab(page, 'new');
      all.push(suggestion(4, { what: 'Send Tom the Q3 numbers', run: going }));
      await expect(runningBar(page)).toHaveCount(1, waited);
      await expect(barLatest(page)).toHaveText('Running git status --short', waited);
      // It ends: the bar goes, and the person stays on the tab.
      all[2] = finished(4, 'Sent.', { what: 'Send Tom the Q3 numbers' });
      await expect(runningBar(page)).toHaveCount(0, waited);
      await expect(page.locator('[data-tab="new"]')).toHaveAttribute('aria-selected', 'true');
    },
  );

  // An agent that cannot tell the steps: the bar has the title and no line of steps.
  const asked: string[] = [];
  const old = [suggestion(4, { what: 'Send Tom the Q3 numbers', run: going })];
  await withStandIn(
    session,
    (line) => {
      if (line.startsWith('suggestion-progress ')) {
        asked.push(line);
        return JSON.stringify({ error: 'unknown command', command: 'suggestion-progress' });
      }
      return agentAnswer(() => structuredClone(old))(line);
    },
    async (page) => {
      await showSuggestions(page);
      await showTab(page, 'done');
      await expect(barHead(page)).toHaveText('Working on: Send Tom the Q3 numbers');
      await expect.poll(() => asked.length, waited).toBeGreaterThan(0);
      await expect(barLatest(page)).toHaveCount(0);
    },
  );
});

test('the bar at 1280, 760 and 720 wide, with long titles, in both themes', async ({ session }) => {
  const long =
    'Prepare the long interview script for the onboarding study and send it to every person who took part in the first round of the usability tests';
  const all = [
    suggestion(1, {}),
    suggestion(4, { what: long, run: going }),
    finished(5, 'The script is ready.'),
  ];
  const transcript = sixSteps(true);
  step(
    transcript,
    'text',
    'Checking every address of the first round of the usability tests against the list of the people who took part in the study and in the interviews that came after it.',
  );
  await withStandIn(
    session,
    withProgress(
      agentAnswer(() => structuredClone(all)),
      { [id(4)]: transcript },
    ),
    async (page, app) => {
      await showSuggestions(page);
      await expect(barLatest(page)).toContainText('Checking every address', waited);
      for (const width of [1280, 760, 720]) {
        await resize(app, page, width, 900);
        for (const tab of ['new', 'running', 'done'] as const) {
          await showTab(page, tab);
          await expect(runningBar(page)).toHaveCount(1);
          await screenshotBothThemes(page, `running-bar-${tab}-${String(width)}`);
          const fit = await page.evaluate(() => {
            const bar = document.querySelector('[data-running-bar]')?.getBoundingClientRect();
            const tabs = document.querySelector('[role="tablist"]')?.getBoundingClientRect();
            const head = document.querySelector('[data-bar-head]');
            const latest = document.querySelector('[data-bar-latest]');
            return {
              scroll: document.documentElement.scrollWidth,
              inner: window.innerWidth,
              right: bar?.right ?? Number.POSITIVE_INFINITY,
              height: bar?.height ?? Number.POSITIVE_INFINITY,
              // The room between the bar and the tabs under it.
              gap: tabs !== undefined && bar !== undefined ? tabs.top - bar.bottom : -1,
              // A title or a step that is too long is cut, not left to run over the bar.
              cut: [head, latest].map(
                (node) => (node?.scrollWidth ?? 0) > (node?.clientWidth ?? 0),
              ),
            };
          });
          expect(fit.scroll).toBeLessThanOrEqual(fit.inner);
          expect(fit.right).toBeLessThanOrEqual(fit.inner);
          expect(
            fit.gap,
            `the gap between the bar and the tabs on ${tab} at ${String(width)}`,
          ).toBeGreaterThanOrEqual(12);
          if (width > 720) {
            // One line each, cut at the end: the title always, the step where it does not fit.
            expect(fit.height).toBeLessThan(100);
            expect(fit.cut[0]).toBe(true);
            if (width === 760) {
              expect(fit.cut[1]).toBe(true);
            }
          }
        }
      }
      // The narrowest window the app allows: the words of the button give way to its arrow, and
      // the title and the step may take a second line.
      await showTab(page, 'new');
      await expect(page.locator('[data-bar-show] span')).toBeHidden();
      await expect(page.locator('[data-bar-show]')).toBeVisible();
      const narrow = await page.evaluate(() => ({
        // The title keeps room to be read, over two lines at most.
        head: document.querySelector('[data-bar-head]')?.getBoundingClientRect().width ?? 0,
        lines: [...document.querySelectorAll('[data-bar-head], [data-bar-latest]')].map((node) =>
          Math.round(
            node.getBoundingClientRect().height / parseFloat(getComputedStyle(node).lineHeight),
          ),
        ),
      }));
      expect(narrow.head).toBeGreaterThan(100);
      expect(Math.max(...narrow.lines)).toBeLessThanOrEqual(2);
    },
  );
});

/** The room between the row of tabs and what stands next to it: the nearest element under it and over it. */
const roomAroundTabs = (page: Page) =>
  page.evaluate(() => {
    const row = document.querySelector('[role="tablist"]');
    if (row === null) {
      return null;
    }
    const box = row.getBoundingClientRect();
    let below = Number.POSITIVE_INFINITY;
    let above = Number.POSITIVE_INFINITY;
    for (const node of document.body.querySelectorAll('*')) {
      if (node.contains(row) || row.contains(node)) {
        continue;
      }
      const rect = node.getBoundingClientRect();
      // Only what stands in the column of the tabs: the sidebar and the composer are not near them.
      if (rect.width === 0 || rect.height === 0 || rect.left > box.right || rect.right < box.left) {
        continue;
      }
      if (rect.top >= box.bottom - 0.5) {
        below = Math.min(below, rect.top - box.bottom);
      }
      if (rect.bottom <= box.top + 0.5) {
        above = Math.min(above, box.top - rect.bottom);
      }
    }
    const summary = document.querySelector('[data-progress-summary]')?.getBoundingClientRect();
    return { below, above, summary: summary === undefined ? null : summary.top - box.bottom };
  });

test('the row of tabs keeps room from the title, the bar and the lines under it, on every tab and width', async ({
  session,
}) => {
  const states: Record<string, Fields[]> = {
    runs: [suggestion(1, {}), suggestion(4, { run: going }), finished(5, 'The script is ready.')],
    quiet: [suggestion(1, {}), finished(5, 'The script is ready.')],
    nothing: [],
  };
  for (const [state, all] of Object.entries(states)) {
    await withStandIn(
      session,
      withProgress(
        agentAnswer(() => structuredClone(all)),
        { [id(4)]: sixSteps(true) },
      ),
      async (page, app) => {
        await showSuggestions(page);
        for (const width of [1280, 760, 720]) {
          await resize(app, page, width, 900);
          for (const tab of ['new', 'running', 'done'] as const) {
            await showTab(page, tab);
            if (state === 'runs') {
              await expect(row(page, 4).or(runningBar(page)).first()).toBeVisible();
              await screenshotBothThemes(page, `tabs-room-${tab}-${String(width)}`);
            }
            const room = await roomAroundTabs(page);
            const where = `${state}, ${tab}, ${String(width)} wide`;
            expect(room?.below, `under the tabs: ${where}`).toBeGreaterThanOrEqual(12);
            expect(room?.above, `over the tabs: ${where}`).toBeGreaterThanOrEqual(12);
            // The line of counts is its own line, a step further from the tabs than the lists.
            if (tab === 'running' && state !== 'nothing') {
              expect(room?.summary, `the line of counts: ${where}`).toBeGreaterThanOrEqual(24);
            }
          }
        }
      },
    );
  }
});

test('the steps of a running suggestion at 1280 and 760 wide, in both themes', async ({
  session,
}) => {
  const transcript = sixSteps(true);
  const all = [
    suggestion(4, {
      what: 'Prepare the interview script for the onboarding study',
      run: { option: 'do_it', status: 'running', message: '' },
    }),
  ];
  await withStandIn(
    session,
    withProgress(
      agentAnswer(() => structuredClone(all)),
      { [id(4)]: transcript },
    ),
    async (page, app) => {
      await showSuggestions(page);
      for (const width of [1280, 760]) {
        await resize(app, page, width, 900);
        await showTab(page, 'running');
        await expect(row(page, 4).locator('[data-row-latest]')).toHaveText(
          'Running git status --short',
          waited,
        );
        await screenshotBothThemes(page, `run-progress-row-${String(width)}`);
        const detail = await openCard(page, 4, 'running');
        await expect(stepsOf(detail)).toHaveCount(6, waited);
        await screenshotBothThemes(page, `run-progress-detail-${String(width)}`);
        await back(page).click();
      }
    },
  );
});

/** A suggestion the agent found nothing to run for: only Add as my item and Dismiss. */
const nothingToRun = (n: number, fields: Fields = {}): Fields =>
  suggestion(n, {
    what: 'Sort out the vendor contract with Mikhail',
    line: 'Construct could not tell what to do about it.',
    choices: [options[2], options[3]],
    ...fields,
  });

const instructBox = (page: Page, n: number) =>
  card(page, n).getByRole('textbox', { name: 'Tell Construct what to do' });

test('a suggestion with no action has a field to say what to do, and sending it runs the words, with its steps', async ({
  session,
}) => {
  const asked: string[] = [];
  const all = [nothingToRun(1)];
  // Nothing has run yet, so there are no steps; the run brings them.
  const transcript: Transcript = { running: false, session: 'session-1', entries: [] };
  let finish: () => void = () => undefined;
  const ended = new Promise<void>((resolve) => {
    finish = resolve;
  });
  await withStandIn(
    session,
    withProgress(
      agentAnswer(
        () => structuredClone(all),
        asked,
        null,
        undefined,
        async () => {
          all[0] = nothingToRun(1, {
            run: { option: 'instruct', status: 'running', message: '', began: true },
          });
          transcript.entries.push(...sixSteps(true).entries);
          transcript.running = true;
          await ended;
          transcript.running = false;
          all[0] = nothingToRun(1, {
            run: {
              option: 'instruct',
              status: 'done',
              message: 'The contract is sorted.',
              began: true,
            },
          });
          return JSON.stringify({ suggestion: all[0] });
        },
      ),
      { [id(1)]: transcript },
    ),
    async (page) => {
      await showSuggestions(page);
      const open = await openCard(page, 1);
      // Nothing to choose but Add as my item and Dismiss; the field is there for the rest.
      expect(await optionIds(open)).toEqual(['add_item', 'dismiss']);
      // The preview is under the field, and only there: no option has one of its own.
      await expect(open.locator('[data-preview]')).toHaveCount(1);
      await expect(
        open.locator('[data-instruction] [data-preview] [data-preview-list="skills"] li'),
      ).toHaveText(['review', 'deploy-checklist', 'slides']);
      await expect(open.locator('[data-instruction]')).toContainText(
        'Construct has no action for this one.',
      );
      await expect(open.getByText('Tell Construct what to change')).toHaveCount(0);
      await expect(instructBox(page, 1)).toHaveAttribute(
        'placeholder',
        'Say what to do about this',
      );
      await expect(open.getByRole('button', { name: 'Send' })).toBeDisabled();
      await open.locator('[data-instruction]').evaluate((block) => {
        block.scrollIntoView({ block: 'center' });
      });
      await screenshotBothThemes(page, 'suggestions-instruct');

      await instructBox(page, 1).fill('Read the contract and list what to change.\nKeep it short.');
      await instructBox(page, 1).press('Enter');
      // As for any run: its status at once, and what the agent does as it goes.
      await expect(open).toHaveAttribute('data-group', 'running');
      await expect(open).toContainText('Construct is working on it.');
      await expect(open.locator('[data-instruction]')).toHaveCount(0);
      await expect(stepsOf(open)).toHaveCount(6, waited);
      await expect(open.getByRole('textbox')).toHaveCount(0);
      await screenshotBothThemes(page, 'suggestions-instruct-running');
      finish();
      await expect(open).toHaveAttribute('data-group', 'done', waited);
      await expect(finalOf(page, 1)).toHaveText('The contract is sorted.');
      await expect(open.locator('[data-instruction]')).toHaveCount(0);
      // The steps stay under their line, and the follow-up is the one field of a finished run.
      await open.getByRole('button', { name: 'Show the steps' }).click();
      await expect(stepsOf(open)).toHaveCount(6);
      await expect(replyBox(page, 1)).toBeVisible();
      // The words were taken and ran well: the one text of the card is empty, not the old words.
      await expect(replyBox(page, 1)).toHaveValue('');
      await expect(open.getByRole('textbox')).toHaveCount(1);
      expect(asked.filter((line) => line.startsWith('suggestion-run '))).toHaveLength(1);
      expect(JSON.parse((asked[0] as string).slice('suggestion-run '.length))).toEqual({
        id: id(1),
        option: 'instruct',
        instruction: 'Read the contract and list what to change.\nKeep it short.',
      });
    },
  );
});

test('the run of what the person typed is followed up, closed and continued in Claude as any other run', async ({
  session,
}) => {
  withDesktopApp(session);
  const asked: string[] = [];
  const all = [
    nothingToRun(1, {
      run: {
        option: 'instruct',
        status: 'done',
        message: 'The contract is sorted.',
        began: true,
      },
    }),
  ];
  await withStandIn(
    session,
    withProgress(
      agentAnswer(
        () => all,
        asked,
        null,
        () => JSON.stringify({ suggestion: all[0] }),
      ),
      { [id(1)]: sixSteps(false) },
      asked,
      () =>
        JSON.stringify({
          session: runSession,
          kept: true,
          folder: '/Users/anna/work/contracts',
          last: 'The contract is sorted.',
        }),
    ),
    async (page, app) => {
      const opened = await recordOpenedLinks(app);
      await showSuggestions(page);
      const open = await openCard(page, 1, 'done');
      await expect(open.locator('[data-instruction]')).toHaveCount(0);
      await expect(open.getByText('Tell Construct what to change')).toBeVisible();
      await expect(open.getByRole('button', { name: 'Close' })).toBeVisible();
      await expect(open.getByRole('button', { name: 'Continue in Claude' })).toBeVisible();

      // A follow-up goes to the run as a reply, and its words leave the field.
      await replyBox(page, 1).fill('Also list what Mikhail owes us.');
      await replyBox(page, 1).press('Enter');
      await expect
        .poll(() => asked.filter((line) => line.startsWith('suggestion-reply ')), waited)
        .toHaveLength(1);
      expect(
        JSON.parse(asked.find((line) => line.startsWith('suggestion-reply '))?.slice(17) ?? '{}'),
      ).toEqual({
        id: id(1),
        reply: 'Also list what Mikhail owes us.',
      });
      await expect(replyBox(page, 1)).toHaveValue('');

      // Close keeps the card to read, with the field to go on.
      await open.getByRole('button', { name: 'Close' }).click();
      await expect(open.getByRole('button', { name: 'Close' })).toHaveCount(0);
      expect(asked.filter((line) => line.startsWith('suggestion-close '))).toEqual([
        `suggestion-close ${id(1)}`,
      ]);
      await expect(replyBox(page, 1)).toBeVisible();
      await expect(finalOf(page, 1)).toHaveText('The contract is sorted.');

      // Continue in Claude opens the session of the run, and nothing was opened before.
      expect(await opened()).toEqual([]);
      await open.getByRole('button', { name: 'Continue in Claude' }).click();
      await expect.poll(opened, waited).toEqual([`claude://resume?session=${runSession}`]);
      await expect(open.locator('[data-continue-failed]')).toHaveCount(0);
    },
  );
});

test('a run of what the person typed that failed after it began is gone on with by the follow-up, with the words kept', async ({
  session,
}) => {
  const all = [nothingToRun(1)];
  await withStandIn(
    session,
    agentAnswer(
      () => structuredClone(all),
      [],
      null,
      undefined,
      () => {
        all[0] = nothingToRun(1, {
          run: {
            option: 'instruct',
            status: 'failed',
            message: 'Interrupted: the agent was restarted',
            began: true,
          },
        });
        return JSON.stringify({ suggestion: all[0] });
      },
    ),
    async (page) => {
      await showSuggestions(page);
      const open = await openCard(page, 1);
      await instructBox(page, 1).fill('Sort out the contract.');
      await instructBox(page, 1).press('Enter');
      await expect(open).toHaveAttribute('data-group', 'new', waited);
      // One field, not two: the words are in the follow-up, which picks the run up where it was.
      await expect(open.getByText('Tell Construct what to change')).toBeVisible();
      await expect(open.locator('[data-instruction]')).toHaveCount(0);
      await expect(open.getByRole('textbox')).toHaveCount(1);
      await expect(replyBox(page, 1)).toHaveValue('Sort out the contract.');
      // The follow-up took the field's place, and the keyboard went with it.
      await expect(replyBox(page, 1)).toBeFocused();
      await expect(open).toContainText('The run stopped before it was done');
      expect(await optionIds(open)).toEqual(['add_item', 'dismiss']);
      await screenshotBothThemes(page, 'suggestions-instruct-failed-began');
    },
  );
});

test('a suggestion with an action to run has no field for what to do, and one with none has it', async ({
  session,
}) => {
  await withStandIn(
    session,
    agentAnswer(() => [suggestion(1, {}), nothingToRun(2)]),
    async (page) => {
      await showSuggestions(page);
      // The options are the way to run it: no field of any kind, and its own preview.
      const optioned = await openCard(page, 1);
      await expect(optioned.getByRole('textbox')).toHaveCount(0);
      await expect(optioned.getByText('Tell Construct what to do')).toHaveCount(0);
      await expect(optioned.locator('[data-instruction]')).toHaveCount(0);
      await expect(optioned.locator('[data-preview]')).toHaveCount(1);
      await back(page).click();
      // Nothing to run: the field is there, with the preview of what the words would use.
      const bare = await openCard(page, 2);
      await expect(bare.getByRole('textbox')).toHaveCount(1);
      await expect(instructBox(page, 2)).toBeVisible();
      await expect(bare.locator('[data-instruction]')).toHaveCount(1);
      await expect(bare.locator('[data-instruction] [data-preview]')).toHaveCount(1);
      await expect(bare.getByText('Tell Construct what to change')).toHaveCount(0);
    },
  );
});

test('words the agent refuses, or whose run failed, stay in the field to be sent again', async ({
  session,
}) => {
  const all = [nothingToRun(1)];
  const answers: (() => string)[] = [
    () => JSON.stringify({ error: 'a run is going on this suggestion' }),
    () => {
      all[0] = nothingToRun(1, {
        run: {
          option: 'instruct',
          status: 'failed',
          message: 'Claude Code is not installed on this computer.',
        },
      });
      return JSON.stringify({ suggestion: all[0] });
    },
  ];
  await withStandIn(
    session,
    agentAnswer(
      () => all,
      [],
      null,
      undefined,
      () => (answers.shift() ?? (() => '{}'))(),
    ),
    async (page) => {
      await showSuggestions(page);
      const open = await openCard(page, 1);
      await instructBox(page, 1).fill('Sort out the contract.');
      await open.getByRole('button', { name: 'Send' }).click();
      await expect(open.getByRole('alert')).toHaveText(
        'That did not work: a run is going on this suggestion',
      );
      await expect(instructBox(page, 1)).toHaveValue('Sort out the contract.');
      // The field came back after the send, and the keyboard is in it to go on typing.
      await expect(instructBox(page, 1)).toBeFocused();

      // The agent takes it, the run fails: the suggestion is new again, with its words kept.
      await open.getByRole('button', { name: 'Send' }).click();
      await expect(open).toContainText(
        'The last run failed: Claude Code is not installed on this computer.',
      );
      await expect(open).toHaveAttribute('data-group', 'new');
      await expect(instructBox(page, 1)).toHaveValue('Sort out the contract.');
      await expect(instructBox(page, 1)).toBeFocused();
      await screenshotBothThemes(page, 'suggestions-instruct-failed');
    },
  );
});

test('the preview under the field follows the words typed: a link in them names the folder', async ({
  session,
}) => {
  const asked: string[] = [];
  const all = [nothingToRun(1)];
  const link = 'Fix the typo in https://github.com/acme/atlas/pull/12';
  const base = agentAnswer(() => structuredClone(all));
  await withStandIn(
    session,
    (line) => {
      if (line.startsWith('suggestion-preview ')) {
        asked.push(line);
        const words =
          (JSON.parse(line.slice('suggestion-preview '.length)) as { instruction?: string })
            .instruction ?? '';
        return JSON.stringify({
          uses: usesOfRun,
          folder: words.includes('acme/atlas') ? '/Users/anna/work/atlas' : '/Users/anna/work',
          generic: !words.includes('acme/atlas'),
        });
      }
      return base(line);
    },
    async (page) => {
      await showSuggestions(page);
      const open = await openCard(page, 1);
      const preview = open.locator('[data-instruction] [data-preview]');
      // Nothing typed: where the agent works when it knows nothing more, and what it would use.
      await expect(preview.locator('[data-preview-folder]')).toHaveText(
        /your default folder, \/Users\/anna\/work\./,
      );
      await expect(preview.locator('[data-preview-list="skills"] li')).toHaveText([
        'review',
        'deploy-checklist',
        'slides',
      ]);
      // The words are asked about once they rest, and the folder follows the link in them.
      await instructBox(page, 1).fill(link);
      await expect(preview.locator('[data-preview-folder]')).toHaveText(
        /It works in \/Users\/anna\/work\/atlas\./,
        waited,
      );
      await expect(preview.locator('[data-preview-folder]')).not.toContainText('default');
      const typed = asked
        .map((line) => JSON.parse(line.slice('suggestion-preview '.length)) as Fields)
        .filter((request) => request.instruction !== undefined);
      expect(typed.at(-1)).toEqual({ id: id(1), option: 'instruct', instruction: link });
      // Emptied again, it is the default folder once more.
      await instructBox(page, 1).fill('');
      await expect(preview.locator('[data-preview-folder]')).toHaveText(
        /your default folder/,
        waited,
      );
      await open.locator('[data-instruction]').evaluate((block) => {
        block.scrollIntoView({ block: 'center' });
      });
      await screenshotBothThemes(page, 'suggestions-instruct-preview');
    },
  );
});

test('the words typed in a field stay when the person leaves the page and comes back', async ({
  session,
}) => {
  const all = [nothingToRun(1), finished(5, 'The script is ready.')];
  await withStandIn(
    session,
    agentAnswer(() => all),
    async (page) => {
      await showSuggestions(page);
      await openCard(page, 1);
      await instructBox(page, 1).fill('Sort out the contract.');
      await back(page).click();
      await openCard(page, 5, 'done');
      await replyBox(page, 5).fill('Please add a closing question.');
      await back(page).click();
      // Another page takes the place of this one; this one is gone from the screen.
      await page.getByRole('button', { name: 'Memory', exact: true }).click();
      await expect(page.getByRole('heading', { name: 'Memory', level: 1 })).toBeVisible();
      await expect(page.locator('#suggestions-back')).toHaveCount(0);
      await openSuggestions(page).click();
      await expect(instructBox(page, 1)).toHaveCount(0);
      await openCard(page, 1);
      await expect(instructBox(page, 1)).toHaveValue('Sort out the contract.');
      await back(page).click();
      await openCard(page, 5, 'done');
      await expect(replyBox(page, 5)).toHaveValue('Please add a closing question.');
    },
  );
});
