import type { ElectronApplication, Locator, Page } from '@playwright/test';
import { tabKinds } from '../src/ui/memory-model';
import { settingsReply } from './dashboard-shared';
import { closeChat, expect, roomOverAskBar, test, windowText } from './fixtures';
import type { Session } from './fixtures';
import {
  ago,
  fillOnboarding,
  newHost,
  openMemory,
  project,
  thingHeader,
  token,
  withHostAndAgent,
} from './memory-host';
import type { Host } from './memory-host';
import { screenshotBothThemes } from './screenshots';

/** What the stand-in agent answers: its settings, with collection as the host says. */
function agentAnswer(host: Host): (line: string) => string {
  return (line) =>
    line.startsWith('settings-get') && host.settingsFail
      ? JSON.stringify({ error: 'settings unavailable' })
      : line.startsWith('settings-get')
        ? settingsReply(host.collecting)
        : JSON.stringify({ status: 'running', version: '0.1.0', pid: 42 });
}

const inMemoryPage = (
  session: Session,
  host: Host,
  check: (page: Page, app: ElectronApplication) => Promise<void>,
) => withHostAndAgent(session, host, agentAnswer(host), check);

const card = (page: Page, name: string) =>
  page
    .locator('#memory-cards')
    .getByRole('heading', { name, exact: true })
    .locator('xpath=ancestor::*[@data-kind][1]');

const tab = (page: Page, name: RegExp | string) => page.getByRole('tab', { name });

/** The way back above a page's title, named by the list it leads to. */
const back = (page: Page) => page.getByRole('button', { name: /^Back to / });

test('the Memory page shows Work with the kinds it has as tabs with counts, and the things as cards', async ({
  session,
}) => {
  const host = newHost(session);
  fillOnboarding(host);
  await inMemoryPage(session, host, async (page) => {
    host.announce();
    await openMemory(page).click();
    await expect(page.getByRole('heading', { name: 'Memory', level: 1 })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Work', exact: true })).toHaveAttribute(
      'aria-pressed',
      'true',
    );
    // Only the kinds the profile has, in the order of the page; person is "Colleagues" in Work.
    await expect(tab(page, /^Projects/)).toContainText('2');
    await expect(tab(page, /^Teams/)).toContainText('1');
    await expect(tab(page, /^Colleagues/)).toContainText('1');
    await expect(tab(page, /^Products/)).toContainText('1');
    await expect(tab(page, /^Customers/)).toHaveCount(0);
    await expect(page.getByRole('tab')).toHaveCount(5);
    await tab(page, /^Projects/).click();
    // As in the design, nothing stands between the title and the tabs but the Work switch.
    await expect(page.locator('#memory-found')).toHaveCount(0);
    await expect(page.locator('#memory-collection')).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Open Settings' })).toHaveCount(0);
    await expect(page.getByRole('searchbox')).toHaveCount(0);
    await expect(page.getByText('What Construct has learned')).toHaveCount(0);

    const onboarding = card(page, 'Construct onboarding');
    await expect(onboarding).toContainText('First-run chat that connects tools');
    // Tags; a card has one field, the last finished step, and no long lists.
    await expect(onboarding.getByText('Active', { exact: true })).toBeVisible();
    await expect(onboarding.getByText('Last worked on')).toBeVisible();
    await expect(onboarding).toContainText('Add sign-in to Glasshouse');
    await expect(onboarding).not.toContainText('Finish the clickable prototype');
    await expect(onboarding).not.toContainText('Keep the reading step under 10 seconds');
    await expect(onboarding).toContainText('1 overdue');
    await expect(onboarding).toContainText('1 due soon');
    await expect(onboarding).toContainText('1 h ago');
    // The people come from the node read, after the card shows, as a footer of avatars.
    await expect(onboarding.getByLabel('People: Priya Shah')).toBeVisible();
    await expect(onboarding).not.toContainText('From Claude Code');
    // The status stays, and "Active" comes next to it for a project changed lately.
    await expect(card(page, 'Q1 roadmap')).toContainText('Planning');
    await expect(card(page, 'Q1 roadmap').getByText('Active', { exact: true })).toBeVisible();
    await screenshotBothThemes(page, 'memory-cards');
  });
});

test('the cards of one row of Projects are as tall as the tallest, and what each ends with stands at its foot', async ({
  session,
}) => {
  const host = newHost(session);
  fillOnboarding(host);
  // A project with a long description and a last step next to one with a short one, and a third
  // that has no description at all.
  host.nodes.push(
    {
      id: 'construct:t:project-atlas',
      kind: 'project',
      value: {
        name: 'Atlas rollout',
        status: 'Active',
        summary:
          'Moves every team of the company to the new planning tool in three waves, with a pilot group, training sessions and a weekly review of what the pilot found.',
      },
      storedAt: ago(3_600_000),
    },
    {
      id: 'construct:t:c-atlas-done',
      kind: 'commitment',
      owner: 'construct:t:project-atlas',
      value: { kind: 'action', text: 'Ship the pilot to the first team', done: true },
    },
  );
  await inMemoryPage(session, host, async (page, app) => {
    host.announce();
    await openMemory(page).click();
    await closeChat(page);
    await app.evaluate(({ BrowserWindow }) => {
      BrowserWindow.getAllWindows()[0]?.setContentSize(1400, 900);
    });
    await expect.poll(() => page.evaluate(() => window.innerWidth)).toBe(1400);
    await tab(page, /^Projects/).click();
    const names = ['Construct onboarding', 'Atlas rollout', 'Q1 roadmap'];
    for (const name of names) {
      await expect(card(page, name)).toBeVisible();
    }
    await expect(card(page, 'Q1 roadmap')).not.toContainText('Last worked on');
    const measure = async () =>
      Promise.all(
        names.map(async (name) => {
          const box = await card(page, name).boundingBox();
          const lastBox = card(page, name).getByText('Last worked on').locator('..');
          const last = (await lastBox.count()) === 0 ? null : await lastBox.boundingBox();
          return { name, box, last };
        }),
      );
    const row = await measure();
    // They stand in one row, the tall, the long and the one with no description alike.
    const [first] = row;
    expect(first?.box).not.toBeNull();
    for (const one of row) {
      expect(one.box?.y, one.name).toBeCloseTo(first?.box?.y ?? 0, 0);
      expect(one.box?.height, one.name).toBeCloseTo(first?.box?.height ?? 0, 0);
    }
    // The boxes with the last step stand level across the row, whether a neighbour has people
    // under its box or not, and a card that has no people ends a person's height under its box,
    // not a gap that reaches to the top of the card.
    const atlas = row.find((one) => one.name === 'Atlas rollout');
    const onboarding = row.find((one) => one.name === 'Construct onboarding');
    expect(atlas?.last, 'the last step of Atlas').not.toBeNull();
    expect(onboarding?.last, 'the last step of onboarding').not.toBeNull();
    expect(atlas?.last?.y).toBeCloseTo(onboarding?.last?.y ?? 0, 0);
    expect(atlas?.last?.height).toBeCloseTo(onboarding?.last?.height ?? 0, 0);
    const room = (one: typeof atlas): number =>
      (one?.box?.y ?? 0) +
      (one?.box?.height ?? 0) -
      ((one?.last?.y ?? 0) + (one?.last?.height ?? 0));
    const padding = await card(page, 'Atlas rollout').evaluate((element) =>
      Number.parseFloat(getComputedStyle(element).paddingBottom),
    );
    expect(room(atlas), 'the room under the last step of Atlas').toBeCloseTo(room(onboarding), 0);
    expect(room(atlas), 'the room under the last step of Atlas').toBeLessThanOrEqual(padding + 56);
    // What a card says stands under its head, whatever the neighbours hold: the badges of the
    // card with no description follow its title, they do not wait for a description.
    const gapAfterTitle = async (name: string): Promise<number> =>
      card(page, name).evaluate((element) => {
        const title = element.querySelector('h3')?.getBoundingClientRect();
        const text = element.querySelector('p')?.getBoundingClientRect();
        return (text?.y ?? Number.NaN) - ((title?.y ?? Number.NaN) + (title?.height ?? Number.NaN));
      });
    expect(await gapAfterTitle('Q1 roadmap')).toBeCloseTo(await gapAfterTitle('Atlas rollout'), 0);
    await screenshotBothThemes(page, 'memory-projects-grid');

    // The half of a screen, the narrowest the window goes: the cards make fewer columns, each row
    // of them is as tall as its tallest, and nothing runs past the edge.
    await app.evaluate(({ BrowserWindow }) => {
      BrowserWindow.getAllWindows()[0]?.setContentSize(720, 900);
    });
    await expect.poll(() => page.evaluate(() => window.innerWidth)).toBe(720);
    const rows = new Map<number, number[]>();
    for (const box of (await measure()).map((one) => one.box)) {
      rows.set(Math.round(box?.y ?? 0), [
        ...(rows.get(Math.round(box?.y ?? 0)) ?? []),
        box?.height ?? 0,
      ]);
    }
    for (const [, heights] of rows) {
      expect(Math.max(...heights) - Math.min(...heights)).toBeLessThanOrEqual(1);
    }
    expect(
      await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth),
    ).toBeLessThanOrEqual(0);
    await screenshotBothThemes(page, 'memory-projects-grid-narrow');
  });
});

test('the sections go on in the next row when one is not enough, all in view, with the line under the open one', async ({
  session,
}) => {
  const host = newHost(session);
  fillOnboarding(host);
  // The nine permanent sections and three added ones, one of them with a long name.
  const added = ['tool', 'skill', 'conference_and_community_event'];
  const kinds = [...tabKinds.work, 'preference', ...added];
  host.nodes.push(
    ...kinds.map((kind) => ({
      id: `construct:t:one-more-${kind.replaceAll('_', '-')}`,
      kind,
      value: { name: `One more ${kind}` },
      storedAt: ago(3_600_000),
    })),
  );
  await inMemoryPage(session, host, async (page, app) => {
    host.announce();
    await openMemory(page).click();
    const list = page.getByRole('tablist', { name: 'Kinds of things' });
    await expect(list.getByRole('tab')).toHaveCount(kinds.length + 1);

    /** Where the tabs and the line under the open one stand, and how far anything runs past its box. */
    const measure = () =>
      list.evaluate((bar) => {
        const box = (element: Element) => {
          const { left, right, top, bottom } = element.getBoundingClientRect();
          return { left, right, top, bottom };
        };
        let past = document.documentElement.scrollWidth - window.innerWidth;
        for (let up: Element | null = bar; up !== null; up = up.parentElement) {
          past = Math.max(past, up.scrollWidth - up.clientWidth);
        }
        const tabs = [...bar.querySelectorAll('[role=tab]')];
        return {
          past,
          area: box(bar.parentElement as Element),
          tabs: tabs.map((tab) => ({ ...box(tab), past: tab.scrollWidth - tab.clientWidth })),
          open: box(bar.querySelector('[role=tab][aria-selected=true]') as Element),
          line: box(bar.querySelector(':scope > :not([role=tab])') as Element),
        };
      });
    const checkRows = async (least: number) => {
      await expect
        .poll(async () => new Set((await measure()).tabs.map((one) => Math.round(one.top))).size)
        .toBeGreaterThanOrEqual(least);
      // After a change of the width the line slides to its place for a moment.
      await expect.poll(async () => (await measure()).past).toBeLessThanOrEqual(0);
      const { area, tabs } = await measure();
      for (const one of tabs) {
        expect(one.left).toBeGreaterThanOrEqual(area.left - 1);
        expect(one.right).toBeLessThanOrEqual(area.right + 1);
        expect(one.past).toBeLessThanOrEqual(0);
      }
      // The line is right under the open tab, whichever row it is in, and over the row below.
      for (const open of [list.getByRole('tab').first(), list.getByRole('tab').last()]) {
        await open.click();
        await expect(open).toHaveAttribute('aria-selected', 'true');
        await expect
          .poll(async () => {
            const now = await measure();
            const next = Math.min(
              ...now.tabs.map((one) => one.top).filter((top) => top > now.open.top + 2),
            );
            return (
              Math.abs(now.line.left - now.open.left) <= 1 &&
              Math.abs(now.line.right - now.open.right) <= 1 &&
              now.line.top >= now.open.bottom - 1 &&
              now.line.bottom <= now.open.bottom + 8 &&
              now.line.bottom <= next
            );
          })
          .toBe(true);
      }
    };
    const resize = async (width: number) => {
      await app.evaluate(({ BrowserWindow }, to) => {
        BrowserWindow.getAllWindows()[0]?.setContentSize(to, 900);
      }, width);
      await expect.poll(() => page.evaluate(() => window.innerWidth)).toBe(width);
    };

    await resize(1280);
    await checkRows(2);
    await screenshotBothThemes(page, 'memory-sections-beside-chat');
    await closeChat(page);
    await checkRows(1);
    await resize(720);
    await checkRows(2);
    await screenshotBothThemes(page, 'memory-sections-narrow');
  });
});

test('a card shows at once from the profile read, and its people follow from one node read per card', async ({
  session,
}) => {
  const host = newHost(session);
  fillOnboarding(host);
  let release = (): void => undefined;
  host.nodeGate = new Promise<void>((resolve) => {
    release = resolve;
  });
  await inMemoryPage(session, host, async (page) => {
    host.announce();
    await openMemory(page).click();
    await closeChat(page);
    const onboarding = card(page, 'Construct onboarding');
    await expect(onboarding).toContainText('1 overdue');
    await expect(onboarding.getByLabel(/^People:/)).toHaveCount(0);
    await expect.poll(() => host.nodeReads.length).toBe(3);
    release();
    await expect(onboarding.getByLabel('People: Priya Shah')).toBeVisible();
    // One read per card in view: two projects and the product come up under the tabs, now that
    // nothing stands between them, and none is read again.
    expect([...host.nodeReads].sort()).toEqual([
      'construct:t:product-browser',
      'construct:t:project-onboarding',
      'construct:t:project-roadmap',
    ]);
  });
});

test('a tab lists its things, and Personal has its own', async ({ session }) => {
  const host = newHost(session);
  fillOnboarding(host);
  await inMemoryPage(session, host, async (page) => {
    host.announce();
    await openMemory(page).click();
    await tab(page, /^Colleagues/).click();
    await expect(card(page, 'Priya Shah')).toContainText('Product designer');
    await expect(card(page, 'Priya Shah')).toContainText('Designs the onboarding screens.');
    // The footer lists people, so a card of a person has none.
    await expect(card(page, 'Priya Shah').getByLabel(/^People:/)).toHaveCount(0);
    await expect(page.locator('#memory-cards')).not.toContainText('Mia');

    await page.getByRole('button', { name: 'Personal', exact: true }).click();
    await expect(page.getByRole('tab')).toHaveCount(2);
    await expect(tab(page, /^People/)).toContainText('1');
    await expect(card(page, 'Mia')).toContainText('Runs on weekends.');
    await screenshotBothThemes(page, 'memory-personal');
  });
});

test('the project page has the sections and shows Priya Shah and her promise', async ({
  session,
}) => {
  const host = newHost(session);
  fillOnboarding(host);
  await inMemoryPage(session, host, async (page) => {
    host.announce();
    await openMemory(page).click();
    await card(page, 'Construct onboarding')
      .getByRole('button', { name: 'Construct onboarding', exact: true })
      .click();
    const thing = page.locator('#memory-thing');
    await expect(back(page)).toBeVisible();
    await expect(back(page)).toHaveText('Work · Projects');
    await expect(back(page)).toHaveAccessibleName('Back to Work · Projects');
    await expect(back(page)).toHaveAttribute('id', 'memory-back');
    // The way back, the title and Forget are one header with no line of kind, status and age, and
    // the page's cards follow it.
    const header = thingHeader(page);
    await expect(
      header.getByRole('heading', { name: 'Construct onboarding', level: 1 }),
    ).toBeVisible();
    await expect(header).toHaveText('Work · ProjectsConstruct onboardingForget');
    await expect(header.getByRole('button', { name: /^Forget / }).locator('svg')).toBeVisible();
    await expect(thing.getByRole('heading', { level: 1 })).toHaveCount(0);
    await expect(thing.getByRole('button', { name: /^Forget / })).toHaveCount(0);
    await expect(thing).toContainText('1 overdue');
    await expect(thing).toContainText('1 due in the next 2 days');
    for (const section of [
      'Summary',
      'Next actions',
      'Metrics',
      'Who is working on what',
      'Learned from',
      'Latest decisions',
      'Promises',
      'Follow-ups',
      'Open questions',
      'Related',
    ]) {
      await expect(thing.getByRole('heading', { name: section, exact: true })).toBeVisible();
    }
    await expect(thing).toContainText('First-run chat that connects tools');
    await expect(thing).toContainText('UI prototype');
    // Priya Shah works on it, and her promise is there with its mark.
    const working = thing.locator('[data-section="Who is working on what"]');
    await expect(working).toContainText('Priya Shah');
    await expect(working).toContainText('Loader screens');
    await expect(thing).toContainText('Send the interview script');
    await expect(thing).toContainText(/Due in 2 days · \d+ \w+/);
    await expect(thing).toContainText('Finish the clickable prototype');
    await expect(thing).toContainText('Overdue');
    await expect(thing).toContainText('Time to first answer');
    await expect(thing).toContainText('7 min');
    await expect(thing).toContainText('Claude Code');
    await expect(thing).toContainText('18 times');
    await expect(thing).toContainText('Your AI tools, through Construct');
    await expect(thing).not.toContainText('mcp.manage_facts');
    // The finished action is crossed out.
    await expect(thing.getByText('Add sign-in to Glasshouse')).toHaveCSS(
      'text-decoration-line',
      'line-through',
    );
    // Each tool is a row with its mark, its name and its amount.
    const learned = thing.locator('[data-section="Learned from"]');
    await expect(learned.getByRole('listitem')).toHaveCount(3);
    await expect(learned.getByRole('listitem').first()).toHaveText(/^CC\s*Claude Code\s*18 times$/);
    // The note is text; only the name of the place is a link.
    await expect(learned.locator('p')).toHaveText(
      'What each tool may read is in Settings → Connection',
    );
    await expect(learned.getByRole('button')).toHaveText('Settings → Connection');
    // A related thing has its kind beside its name, both at the start of the row.
    const related = thing.locator('[data-section="Related"]').getByRole('listitem');
    await expect(related).toHaveText([/^Construct\s*Product\s*A desktop browser/]);
    const name = related.getByRole('button', { name: 'Construct', exact: true });
    const [row, link, kind] = [
      await related.boundingBox(),
      await name.boundingBox(),
      await related.getByText('Product', { exact: true }).boundingBox(),
    ];
    expect(link?.x).toBeCloseTo(row?.x ?? NaN, 0);
    expect(kind?.x ?? 0).toBeGreaterThan((link?.x ?? NaN) + (link?.width ?? NaN));
    expect(kind?.y ?? NaN).toBeLessThan((link?.y ?? NaN) + (link?.height ?? NaN));
    await screenshotBothThemes(page, 'memory-project');
    await learned.evaluate((el) => {
      el.scrollIntoView({ block: 'center' });
    });
    await screenshotBothThemes(page, 'memory-learned-from');
    await learned.getByRole('button').click();
    await expect(page.getByRole('tab', { name: 'Connection' })).toHaveAttribute(
      'aria-selected',
      'true',
    );
    // The link names the tab, so it opens it also when Settings was left on another one.
    await page.getByRole('tab', { name: 'Model', exact: true }).click();
    await openMemory(page).click();
    await card(page, 'Construct onboarding')
      .getByRole('button', { name: 'Construct onboarding', exact: true })
      .click();
    await learned.getByRole('button').click();
    await expect(page.getByRole('tab', { name: 'Connection' })).toHaveAttribute(
      'aria-selected',
      'true',
    );
  });
});

test('Forget is at the end of the row of the title, under the way back, however wide the page is', async ({
  session,
}) => {
  const host = newHost(session);
  fillOnboarding(host);
  await inMemoryPage(session, host, async (page) => {
    host.announce();
    await openMemory(page).click();
    await card(page, 'Construct onboarding')
      .getByRole('button', { name: 'Construct onboarding', exact: true })
      .click();
    const header = thingHeader(page);
    const box = async (locator: Locator) => {
      const found = await locator.boundingBox();
      if (found === null) {
        throw new Error('not shown');
      }
      return found;
    };
    const forget = header.getByRole('button', { name: /^Forget / });
    const title = header.getByRole('heading', { level: 1 });
    const inPlace = async () => {
      await expect(async () => {
        const [asked, name, whole] = [await box(forget), await box(title), await box(header)];
        const way = await box(back(page));
        expect(way.y + way.height).toBeLessThanOrEqual(name.y);
        expect(asked.y).toBeLessThan(name.y + name.height);
        expect(asked.y).toBeGreaterThanOrEqual(name.y - 4);
        expect(asked.x + asked.width).toBeCloseTo(whole.x + whole.width, 0);
      }).toPass();
    };
    // The chat takes room from the page.
    await inPlace();
    await screenshotBothThemes(page, 'memory-project-narrow');
    await closeChat(page);
    await inPlace();
    await screenshotBothThemes(page, 'memory-project-wide');
    // The bar the closed chat leaves does not cover the last card.
    expect(await roomOverAskBar(page)).toBeGreaterThanOrEqual(16);
    await page.locator('#memory-thing').evaluate((el) => {
      el.scrollIntoView({ block: 'end' });
    });
    await page.evaluate(() => {
      window.scrollTo(0, document.documentElement.scrollHeight);
    });
    await screenshotBothThemes(page, 'memory-project-end');
  });
});

test('a linked thing opens its own page, and the way back returns to the list', async ({
  session,
}) => {
  const host = newHost(session);
  fillOnboarding(host);
  await inMemoryPage(session, host, async (page) => {
    host.announce();
    await openMemory(page).click();
    await card(page, 'Construct onboarding')
      .getByRole('button', { name: 'Construct onboarding', exact: true })
      .click();
    await page.locator('#memory-thing').getByRole('button', { name: 'Priya Shah' }).click();
    const thing = page.locator('#memory-thing');
    await expect(
      thingHeader(page).getByRole('heading', { name: 'Priya Shah', level: 1 }),
    ).toBeVisible();
    await expect(back(page)).toHaveText('Work · Colleagues');
    await expect(thing).toContainText('Product designer');
    await expect(thing).toContainText('Designs the onboarding screens.');
    await expect(thing).toContainText('Design');
    await expect(thing).toContainText('Works on');
    // Her page lists the project as related, and what she was learned from.
    await expect(thing.getByRole('button', { name: 'Construct onboarding' })).toBeVisible();
    await expect(thing).toContainText('the chat');
    await screenshotBothThemes(page, 'memory-colleague');

    await back(page).click();
    await expect(page.locator('#memory-cards')).toBeVisible();
    await expect(tab(page, /^All/)).toHaveAttribute('aria-selected', 'true');
  });
});

test('All lists every kind in its own section, and a click anywhere on a card opens its page', async ({
  session,
}) => {
  const host = newHost(session);
  fillOnboarding(host);
  await inMemoryPage(session, host, async (page) => {
    host.announce();
    await openMemory(page).click();
    await expect(tab(page, /^All/)).toHaveAttribute('aria-selected', 'true');
    for (const kind of ['Projects', 'Teams', 'Colleagues', 'Products']) {
      await expect(
        page.locator('#memory-cards').getByRole('heading', { name: kind, level: 2 }),
      ).toBeVisible();
    }
    // The body of the card, not its title, is clicked.
    await card(page, 'Q1 roadmap').getByText('Planning').click();
    await expect(
      thingHeader(page).getByRole('heading', { name: 'Q1 roadmap', level: 1 }),
    ).toBeVisible();
    await back(page).click();
    await expect(page.locator('#memory-cards')).toBeVisible();
    await screenshotBothThemes(page, 'memory-all');
  });
});

test('Forget asks first, Cancel keeps the project, and Yes forgets it with what it owns and keeps Priya', async ({
  session,
}) => {
  const host = newHost(session);
  fillOnboarding(host);
  await inMemoryPage(session, host, async (page) => {
    host.announce();
    await openMemory(page).click();
    await card(page, 'Construct onboarding')
      .getByRole('button', { name: 'Construct onboarding', exact: true })
      .click();
    const forget = page.getByRole('button', { name: 'Forget Construct onboarding' });
    await forget.click();
    const dialog = page.getByRole('alertdialog');
    await expect(dialog).toContainText('Forget Construct onboarding?');
    await expect(dialog).toContainText('The things it is linked to stay');
    await screenshotBothThemes(page, 'memory-forget-confirm');
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    expect(host.deletes).toEqual([]);
    await expect(page.locator('#memory-thing')).toBeVisible();

    await forget.click();
    await page.getByRole('alertdialog').getByRole('button', { name: 'Yes, forget' }).click();
    // Back on the list, with what was done said.
    await expect(page.locator('#memory-delete-done')).toContainText(
      'Construct onboarding is forgotten',
    );
    expect(host.deletes).toEqual([project]);
    await expect(page.locator('#memory-cards')).not.toContainText('Construct onboarding');
    await expect(tab(page, /^Projects/)).toContainText('1');
    await tab(page, /^Colleagues/).click();
    await expect(card(page, 'Priya Shah')).toBeVisible();
    await card(page, 'Priya Shah').getByRole('button', { name: 'Priya Shah', exact: true }).click();
    await expect(page.locator('#memory-thing')).not.toContainText('Construct onboarding');
    await expect(page.locator('#memory-thing')).toContainText('Design');
  });
});

test('Forget works from the keyboard alone', async ({ session }) => {
  const host = newHost(session);
  fillOnboarding(host);
  await inMemoryPage(session, host, async (page) => {
    host.announce();
    await openMemory(page).click();
    await card(page, 'Q1 roadmap').getByRole('button', { name: 'Q1 roadmap', exact: true }).focus();
    await page.keyboard.press('Enter');
    await page.locator('#memory-forget').focus();
    await page.keyboard.press('Enter');
    await expect(page.getByRole('alertdialog')).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.getByRole('alertdialog')).toHaveCount(0);
    expect(host.deletes).toEqual([]);
    // Escape gives the focus back to Forget, so the next Enter asks again.
    await expect(page.locator('#memory-forget')).toBeFocused();
    await page.keyboard.press('Enter');
    await page.getByRole('button', { name: 'Yes, forget' }).focus();
    await page.keyboard.press('Enter');
    await expect(page.locator('#memory-delete-done')).toContainText('Q1 roadmap is forgotten');
    // The forgotten thing's page is gone, so the focus goes to what was done.
    await expect(page.locator('#memory-delete-done')).toBeFocused();
    expect(host.deletes).toEqual(['construct:t:project-roadmap']);
  });
});

test('a failed forget keeps the page, says why, and sending it again works', async ({
  session,
}) => {
  const host = newHost(session);
  fillOnboarding(host);
  host.deleteStatus = 503;
  await inMemoryPage(session, host, async (page) => {
    host.announce();
    await openMemory(page).click();
    await card(page, 'Q1 roadmap').getByRole('button', { name: 'Q1 roadmap', exact: true }).click();
    await page.locator('#memory-forget').click();
    await page.getByRole('button', { name: 'Yes, forget' }).click();
    await expect(page.locator('#memory-delete-failed')).toContainText(
      'Q1 roadmap is not forgotten: Construct is not ready',
    );
    await expect(page.locator('#memory-thing')).toBeVisible();
    host.deleteStatus = 204;
    await page.locator('#memory-forget').click();
    await page.getByRole('button', { name: 'Yes, forget' }).click();
    await expect(page.locator('#memory-delete-done')).toBeVisible();
    expect(host.deletes).toEqual(['construct:t:project-roadmap', 'construct:t:project-roadmap']);
  });
});

test('the page waits for the gear before a forgotten thing leaves, and a Forget waits for the one before', async ({
  session,
}) => {
  const host = newHost(session);
  fillOnboarding(host);
  let release = (): void => undefined;
  host.deleteGate = new Promise<void>((resolve) => {
    release = resolve;
  });
  await inMemoryPage(session, host, async (page) => {
    host.announce();
    await openMemory(page).click();
    await card(page, 'Q1 roadmap').getByRole('button', { name: 'Q1 roadmap', exact: true }).click();
    await page.locator('#memory-forget').click();
    await page.getByRole('button', { name: 'Yes, forget' }).click();
    await expect.poll(() => host.deletes.length).toBe(1);
    await expect(page.locator('#memory-thing')).toBeVisible();
    await expect(page.locator('#memory-forget')).toBeDisabled();
    release();
    await expect(page.locator('#memory-delete-done')).toBeVisible();
  });
});

test('a profile read that began before a forget does not bring the thing back', async ({
  session,
}) => {
  test.setTimeout(90_000);
  const host = newHost(session);
  fillOnboarding(host);
  await inMemoryPage(session, host, async (page) => {
    host.announce();
    await openMemory(page).click();
    await expect(card(page, 'Q1 roadmap')).toBeVisible();
    let release = (): void => undefined;
    host.listGate = new Promise<void>((resolve) => {
      release = resolve;
    });
    const answered = host.listAnswered;
    // A change of the version starts a read, which is held back.
    host.version = (host.version ?? 0) + 1;
    await expect
      .poll(() => host.urls.filter((url) => url.endsWith('/profile')).length, { timeout: 20_000 })
      .toBeGreaterThan(1);
    await card(page, 'Q1 roadmap').getByRole('button', { name: 'Q1 roadmap', exact: true }).click();
    await page.locator('#memory-forget').click();
    await page.getByRole('button', { name: 'Yes, forget' }).click();
    await expect(page.locator('#memory-delete-done')).toBeVisible();
    release();
    host.listGate = null;
    await expect.poll(() => host.listAnswered).toBeGreaterThan(answered);
    // The held read was cut before the forget, so its body still lists the project. Give the window
    // time to take that stale answer in (the next look is seconds away); without the guard of the
    // page the project would be back here.
    await page.waitForTimeout(700);
    await expect(page.locator('#memory-cards')).not.toContainText('Q1 roadmap');
    await expect(card(page, 'Q1 roadmap')).toHaveCount(0);
  });
});

test('a kind a read added, such as preference, has a tab with its nodes, in Work and in Personal', async ({
  session,
}) => {
  const host = newHost(session);
  host.nodes = [
    { id: 'construct:t:project-a', kind: 'project', value: { name: 'Atlas' } },
    {
      id: 'construct:t:pref-1',
      kind: 'preference',
      value: { name: 'Small pull requests', summary: 'Keep each one reviewable in one sitting.' },
    },
    {
      id: 'construct:t:pref-2',
      kind: 'preference',
      value: { name: 'Tests before code', status: 'Strong' },
    },
    {
      id: 'construct:t:pref-3',
      kind: 'preference',
      value: { name: 'Quiet mornings', space: 'personal', summary: 'No meetings before 11.' },
    },
  ];
  await inMemoryPage(session, host, async (page) => {
    host.announce();
    await openMemory(page).click();
    await expect(tab(page, /^Projects/)).toContainText('1');
    // The known kinds come first; the added kind follows, named from its kind.
    await expect(page.getByRole('tab')).toHaveText([/^All/, /^Projects/, /^Preferences/]);
    await expect(tab(page, /^Preferences/)).toContainText('2');
    await tab(page, /^Preferences/).click();
    await expect(card(page, 'Small pull requests')).toContainText('Keep each one reviewable');
    await expect(card(page, 'Tests before code')).toContainText('Strong');
    await expect(page.locator('#memory-cards')).not.toContainText('Quiet mornings');
    await screenshotBothThemes(page, 'memory-added-kind');
    await page.getByRole('button', { name: 'Personal', exact: true }).click();
    await expect(page.getByRole('tab')).toHaveCount(2);
    await expect(card(page, 'Quiet mornings')).toContainText('No meetings before 11.');
    await screenshotBothThemes(page, 'memory-added-kind-personal');
  });
});

test('only the cards that come into view read their node', async ({ session }) => {
  const host = newHost(session);
  host.nodes = Array.from({ length: 40 }, (_, index) => ({
    id: `construct:t:person-${index}`,
    kind: 'person',
    value: { name: `Colleague ${String(index).padStart(2, '0')}`, description: 'Works here.' },
  }));
  await inMemoryPage(session, host, async (page) => {
    host.announce();
    await openMemory(page).click();
    await expect(card(page, 'Colleague 00')).toBeVisible();
    await expect.poll(() => host.nodeReads.length).toBeGreaterThan(0);
    // 40 cards do not fit the window: the ones below it have not been read.
    await page.waitForTimeout(500);
    expect(host.nodeReads.length).toBeLessThan(40);
    expect(host.nodeReads).not.toContain('construct:t:person-39');
    await card(page, 'Colleague 39').scrollIntoViewIfNeeded();
    await expect.poll(() => host.nodeReads).toContain('construct:t:person-39');
  });
});

test('a thing the gear no longer has says so on its page', async ({ session }) => {
  const host = newHost(session);
  fillOnboarding(host);
  host.nodeGate = null;
  await inMemoryPage(session, host, async (page) => {
    host.announce();
    await openMemory(page).click();
    await expect(card(page, 'Q1 roadmap')).toBeVisible();
    // Forgotten elsewhere, before the page has noticed.
    host.nodes = host.nodes.filter((node) => node.id !== 'construct:t:project-roadmap');
    await card(page, 'Q1 roadmap').getByRole('button', { name: 'Q1 roadmap', exact: true }).click();
    await expect(page.locator('#memory-missing')).toContainText('not in your memory any more');
    // The header still names the thing, with nothing to forget.
    await expect(
      thingHeader(page).getByRole('heading', { name: 'Q1 roadmap', level: 1 }),
    ).toBeVisible();
    await expect(page.getByRole('button', { name: /^Forget / })).toHaveCount(0);
    await back(page).click();
    await expect(page.locator('#memory-cards')).toBeVisible();
  });
});

test('a changed version brings a new thing without a reload', async ({ session }) => {
  test.setTimeout(90_000);
  const host = newHost(session);
  fillOnboarding(host);
  await inMemoryPage(session, host, async (page) => {
    host.announce();
    await openMemory(page).click();
    await expect(tab(page, /^Teams/)).toContainText('1');
    await expect(page.getByRole('tab', { name: /^Customers/ })).toHaveCount(0);
    host.nodes = [
      ...host.nodes,
      {
        id: 'construct:t:customer-helix',
        kind: 'customer',
        value: { name: 'Helix Learning', status: 'Active' },
      },
    ];
    host.version = 2;
    await expect(tab(page, /^Customers/)).toContainText('1', { timeout: 20_000 });
  });
});

test('a profile with only the other space opens on that space, and an empty space says so', async ({
  session,
}) => {
  const host = newHost(session);
  host.nodes = [
    { id: 'construct:t:person-mia', kind: 'person', value: { name: 'Mia', space: 'personal' } },
  ];
  await inMemoryPage(session, host, async (page) => {
    host.announce();
    await openMemory(page).click();
    await expect(page.getByRole('button', { name: 'Personal', exact: true })).toHaveAttribute(
      'aria-pressed',
      'true',
    );
    await expect(card(page, 'Mia')).toBeVisible();
    await page.getByRole('button', { name: 'Work', exact: true }).click();
    await expect(page.locator('#memory-space-empty')).toContainText('Nothing in Work yet');
  });
});

test('the page lists the things, with no collection line, when the settings cannot be read', async ({
  session,
}) => {
  const host = newHost(session);
  fillOnboarding(host);
  host.settingsFail = true;
  await inMemoryPage(session, host, async (page) => {
    host.announce();
    await openMemory(page).click();
    await expect(card(page, 'Q1 roadmap')).toBeVisible();
    await expect(page.locator('#memory-collection')).toHaveCount(0);
  });
});

for (const collecting of [true, false]) {
  test(`an empty page says that nothing is learned yet and that collection is ${collecting ? 'on' : 'off'}`, async ({
    session,
  }) => {
    const host = newHost(session);
    host.version = null;
    host.collecting = collecting;
    await inMemoryPage(session, host, async (page) => {
      host.announce();
      await openMemory(page).click();
      const empty = page.locator('#memory-empty');
      const state = collecting ? 'on' : 'off';
      await expect(empty).toContainText('Nothing is learned yet');
      await expect(empty).toContainText(`Collection is ${state}`);
      await expect(page.locator('#memory-collection')).toHaveCount(0);
      await screenshotBothThemes(page, `memory-empty-${state}`);
    });
  });
}

test('a profile with only the person themselves and entries is empty too', async ({ session }) => {
  const host = newHost(session);
  host.nodes = [{ id: 'construct:t:me', kind: 'me', value: { name: 'Ada' } }];
  await inMemoryPage(session, host, async (page) => {
    host.announce();
    await openMemory(page).click();
    await expect(page.locator('#memory-empty')).toBeVisible();
  });
});

test('the page says in plain words that the agent is not running, then fills in when it is', async ({
  session,
}) => {
  test.setTimeout(90_000);
  const host = newHost(session);
  fillOnboarding(host);
  await inMemoryPage(session, host, async (page) => {
    // No connection file: nobody announced a host.
    await openMemory(page).click();
    const failed = page.locator('#memory-failed');
    await expect(failed).toContainText('The agent is not running');
    await screenshotBothThemes(page, 'memory-agent-absent');
    await expect(page.locator('#memory-cards')).toHaveCount(0);

    host.announce();
    await expect(card(page, 'Q1 roadmap')).toBeVisible({ timeout: 20_000 });
    await expect(failed).toHaveCount(0);
  });
});

test('the page says in plain words that Construct is not ready, then fills in when it is', async ({
  session,
}) => {
  test.setTimeout(90_000);
  const host = newHost(session);
  fillOnboarding(host);
  host.status = 503;
  await inMemoryPage(session, host, async (page) => {
    host.announce();
    await openMemory(page).click();
    await expect(page.locator('#memory-failed')).toContainText('Construct is not ready');
    await screenshotBothThemes(page, 'memory-not-ready');
    host.status = 200;
    await expect(card(page, 'Q1 roadmap')).toBeVisible({ timeout: 20_000 });
  });
});

test('a thing whose id the app cannot address has a page that cannot be read, and no route is called', async ({
  session,
}) => {
  const host = newHost(session);
  host.nodes = [{ id: 'a/b', kind: 'project', value: { name: 'Odd' } }];
  await inMemoryPage(session, host, async (page) => {
    host.announce();
    await openMemory(page).click();
    await card(page, 'Odd').getByRole('button', { name: 'Odd', exact: true }).click();
    await expect(page.locator('#memory-thing-failed')).toContainText('Construct is not ready');
    expect(host.nodeReads).toEqual([]);
    expect(host.deletes).toEqual([]);
  });
});

test('the token and the port of the host never reach the window', async ({ session }) => {
  const host = newHost(session);
  fillOnboarding(host);
  await inMemoryPage(session, host, async (page) => {
    host.announce();
    await openMemory(page).click();
    await expect(page.locator('#memory-cards')).toBeVisible();
    const text = await windowText(page);
    expect(text).not.toContain(token);
    expect(text).not.toContain(`127.0.0.1:${host.port()}`);
    expect(text).not.toContain(`:${host.port()}`);
    // The bridge has no call that takes an address or a token.
    const names = await page.evaluate(() =>
      Object.keys(Reflect.get(window, 'constructAgent') as object),
    );
    expect(names.filter((name) => /memory/i.test(name)).sort()).toEqual([
      'cancelMemoryCheck',
      'connectMemoryClient',
      'deleteMemoryFact',
      'disconnectMemoryClient',
      'getMemoryClient',
      'getMemoryNode',
      'getMemoryProfile',
      'getMemoryVersion',
      'matchMemoryNames',
      'memoryVault',
      'onMemoryCheckProgress',
      'runMemoryCheck',
    ]);
    // This worker has no vault supervisor. The bridge must expose no connection details.
    expect(
      await page.evaluate(() => window.constructAgent.memoryVault({ action: 'status' })),
    ).toBeNull();
  });
});
