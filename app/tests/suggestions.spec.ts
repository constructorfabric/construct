import { expect, runningReply, test, withStandIn } from './fixtures';
import { screenshotBothThemes } from './screenshots';

interface Fake {
  id: string;
  kind: 'request' | 'idea';
  from: string;
  what: string;
  line: string;
  source: string;
  session: string;
  time: string;
  quote: string;
  choices: { id: string; label: string; does: string }[];
  state: 'open' | 'running' | 'closed' | 'dismissed';
  links?: { id: string; name: string }[];
}

const choices = [
  { id: 'do_it', label: 'Do it', does: 'Construct runs it with your coding agent.' },
  {
    id: 'create_task',
    label: 'Create a task in the tracker',
    does: 'Construct files a task for it in your tracker.',
  },
  { id: 'add_item', label: 'Add as my item', does: 'Construct keeps it as an item of yours.' },
  { id: 'dismiss', label: 'Dismiss', does: 'Construct drops it and does not offer it again.' },
];

function fake(n: number, state: Fake['state'], what: string, from = 'Anna'): Fake {
  return {
    id: n.toString(16).padStart(16, '0'),
    kind: from === 'you' ? 'idea' : 'request',
    from,
    what,
    line: `Construct would ${what.toLowerCase()}.`,
    source: 'claude-code',
    session: `s${n}`,
    time: new Date(Date.now() - n * 3_600_000).toISOString(),
    quote: `Could you ${what.toLowerCase()} by Friday?`,
    choices,
    state,
  };
}

function agent(list: () => Fake[], lines: string[], dismiss: (id: string) => void) {
  return (line: string): string => {
    lines.push(line);
    if (line === 'suggestions-all') return JSON.stringify({ suggestions: list() });
    if (line.startsWith('suggestion-dismiss ')) {
      dismiss(line.slice('suggestion-dismiss '.length));
      return JSON.stringify({ suggestion: {} });
    }
    return runningReply({});
  };
}

test('with no suggestion the page says so, and the sidebar shows no count', async ({ session }) => {
  await withStandIn(
    session,
    agent(
      () => [],
      [],
      () => undefined,
    ),
    async (page) => {
      const item = page.getByRole('button', { name: 'Suggestions', exact: true });
      await expect(item).toBeVisible();
      await expect(page.locator('[data-row-count]')).toHaveCount(0);
      await item.click();
      await expect(item).toHaveAttribute('aria-current', 'page');
      await expect(page.locator('#suggestions-empty')).toBeVisible();
      await screenshotBothThemes(page, 'suggestions-empty');
    },
  );
});

test('new suggestions show first with their options, and the sidebar counts them', async ({
  session,
}) => {
  const list = [
    fake(1, 'open', 'Send the Q3 numbers'),
    fake(2, 'open', 'Review the release notes', 'Boris'),
    fake(3, 'open', 'Write the migration guide', 'you'),
    fake(4, 'closed', 'Update the roadmap'),
  ];
  list[0]!.links = [{ id: 'missing-thing', name: 'Q3 report' }];
  await withStandIn(
    session,
    agent(
      () => list,
      [],
      () => undefined,
    ),
    async (page) => {
      const count = page.locator('[data-row-count]');
      await expect(count).toHaveText('3');
      await screenshotBothThemes(page, 'suggestions-sidebar-count');
      await page.getByRole('button', { name: /^Suggestions/ }).click();
      const groups = page.locator('[data-group]');
      await expect(groups).toHaveCount(2);
      await expect(groups.nth(0)).toHaveAttribute('data-group', 'open');
      await expect(groups.nth(1)).toHaveAttribute('data-group', 'closed');
      const first = page.locator('[data-suggestion]').first();
      await expect(first).toContainText('Send the Q3 numbers');
      await expect(first).toContainText('From Anna');
      await expect(first).toContainText('Could you send the q3 numbers by Friday?');
      await expect(first.getByRole('button', { name: 'Q3 report' })).toBeVisible();
      // Dismiss is the last option; the done one has no options.
      const options = first.locator('[data-option]');
      await expect(options).toHaveCount(4);
      await expect(options.last()).toHaveAttribute('data-option', 'dismiss');
      await expect(page.locator('[data-state="closed"] [data-option]')).toHaveCount(0);
      await screenshotBothThemes(page, 'suggestions-new');
    },
  );
});

test('dismissing a suggestion asks the agent and moves it to Dismissed', async ({ session }) => {
  const list = [fake(1, 'open', 'Send the Q3 numbers')];
  const lines: string[] = [];
  await withStandIn(
    session,
    agent(
      () => list,
      lines,
      (id) => {
        for (const s of list) if (s.id === id) s.state = 'dismissed';
      },
    ),
    async (page) => {
      await expect(page.locator('[data-row-count]')).toHaveText('1');
      await page.getByRole('button', { name: /^Suggestions/ }).click();
      await page.getByRole('button', { name: 'Dismiss', exact: true }).click();
      await expect(page.locator('[data-group="dismissed"]')).toBeVisible();
      await expect(page.locator('[data-group="open"]')).toHaveCount(0);
      await expect(page.locator('[data-row-count]')).toHaveCount(0);
      expect(lines).toContain('suggestion-dismiss 0000000000000001');
    },
  );
});

test('every state shows in its own group, in order', async ({ session }) => {
  const list = [
    fake(5, 'dismissed', 'Book the room'),
    fake(4, 'closed', 'Update the roadmap'),
    fake(3, 'running', 'Write the migration guide', 'you'),
    fake(2, 'open', 'Review the release notes', 'Boris'),
    fake(1, 'open', 'Send the Q3 numbers'),
  ];
  await withStandIn(
    session,
    agent(
      () => list,
      [],
      () => undefined,
    ),
    async (page) => {
      await page.getByRole('button', { name: /^Suggestions/ }).click();
      await expect(page.locator('[data-group]')).toHaveCount(4);
      await expect(
        page.locator('[data-group]').evaluateAll((e) => e.map((x) => x.getAttribute('data-group'))),
      ).resolves.toEqual(['open', 'running', 'closed', 'dismissed']);
      await screenshotBothThemes(page, 'suggestions-all-states');
      // The later groups are below the first screen.
      await page.locator('[data-group="running"]').scrollIntoViewIfNeeded();
      await page
        .locator('[data-group="running"]')
        .evaluate((e) => e.scrollIntoView({ block: 'start' }));
      await screenshotBothThemes(page, 'suggestions-running');
      await page
        .locator('[data-group="closed"]')
        .evaluate((e) => e.scrollIntoView({ block: 'start' }));
      await screenshotBothThemes(page, 'suggestions-done-and-dismissed');
    },
  );
});

test('a failing agent shows why the page has no list', async ({ session }) => {
  await withStandIn(
    session,
    (line) =>
      line === 'suggestions-all'
        ? JSON.stringify({ error: 'suggestions are not available' })
        : runningReply({}),
    async (page) => {
      await page.getByRole('button', { name: 'Suggestions', exact: true }).click();
      await expect(page.locator('#suggestions-failed')).toContainText(
        'suggestions are not available',
      );
    },
  );
});
