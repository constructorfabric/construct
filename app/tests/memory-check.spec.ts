import type { Page } from '@playwright/test';
import { settingsReply } from './dashboard-shared';
import {
  expect,
  expectNoPolicyViolations,
  gate,
  openSettings,
  runningReply,
  test,
  withStandIn,
} from './fixtures';
import type { Session } from './fixtures';
import { screenshotBothThemes } from './screenshots';

const kinds = ['person', 'project', 'place'] as const;
const kindsLine = JSON.stringify({ checks: kinds });
const caseLine = (done: number) => JSON.stringify({ case: { name: 'a case', done, of: 12 } });
const checkLine = (name: string, works: boolean) =>
  JSON.stringify({
    check: {
      name,
      result: works ? 'works' : 'under the level',
      precision: 0.9,
      recall: 0.8,
      right: 9,
      said: 10,
      wanted: 11,
    },
  });
const resultLine = (good: boolean, noVerdict = 0) =>
  JSON.stringify({
    result: good ? 'good enough' : 'not good enough',
    level: 0.7,
    precision: 0.82,
    recall: 0.74,
    no_verdict: noVerdict,
    tokens: {
      planner: { calls: 30, in: 200000, out: 9000 },
      judge: { calls: 14, in: 95800, out: 4787 },
      in: 295800,
      out: 13787,
    },
    text: 'the agent text, which the window never shows',
  });

/** What the stand-in agent does when it is asked to run the check. */
type Run = (send: (line: string) => void) => Promise<string>;

async function withCheck(
  session: Session,
  options: { readonly keySet: boolean; readonly run?: Run },
  check: (page: Page, asked: () => number) => Promise<void>,
): Promise<void> {
  let asked = 0;
  await withStandIn(
    session,
    async (line, send) => {
      if (line === 'settings-get') {
        return settingsReply(true, { supported: false, on: false }, options.keySet);
      }
      if (line === 'memory-check') {
        asked += 1;
        return (await options.run?.(send)) ?? JSON.stringify({ error: 'the model is not set up' });
      }
      if (line === 'dashboard-setup-status') {
        return JSON.stringify({ state: 'idle', sessions: 0, text_bytes: 0, sent: 0, received: 0 });
      }
      return runningReply({ model: 'example-model' });
    },
    async (page) => {
      await openSettings(page, 'Chat');
      await check(page, () => asked);
      await expectNoPolicyViolations(page);
    },
  );
}

const block = (page: Page) => page.locator('#memory-check');
const run = (page: Page) => page.locator('#memory-check-run');
const row = (page: Page, name: string) => page.locator(`#memory-check-rows [data-check="${name}"]`);
const outcome = (page: Page) => page.locator('#memory-check-outcome');

async function show(page: Page, name: string): Promise<void> {
  await page.locator('#memory-check-title').scrollIntoViewIfNeeded();
  await page.locator('#memory-check-outcome, #memory-check-note').last().scrollIntoViewIfNeeded();
  await screenshotBothThemes(page, name);
}

test('with no model connected the check says so and its button is off', async ({ session }) => {
  await withCheck(session, { keySet: false }, async (page, asked) => {
    await expect(page.locator('#memory-check-note')).toContainText('No model is connected');
    await expect(run(page)).toBeDisabled();
    await expect(page.locator('#memory-check-rows')).toHaveCount(0);
    await show(page, 'memory-check-no-model');
    expect(asked()).toBe(0);
  });
});

test('before a run the block says nothing was run, and the button is on', async ({ session }) => {
  await withCheck(session, { keySet: true }, async (page) => {
    await expect(page.locator('#memory-check-note')).toContainText('Not run yet');
    await expect(run(page)).toBeEnabled();
    await expect(page.locator('#memory-check-rows')).toHaveCount(0);
    await expect(outcome(page)).toHaveCount(0);
    await show(page, 'memory-check-not-run');
  });
});

test('a run shows a loader on each kind until its line, with the button off, and ends passed', async ({
  session,
}) => {
  const midway = gate();
  const finish = gate();
  await withCheck(
    session,
    {
      keySet: true,
      run: async (send) => {
        send(kindsLine);
        send(caseLine(4));
        send(checkLine('person', true));
        midway.release();
        await finish.promise;
        send(checkLine('project', true));
        send(checkLine('place', true));
        return resultLine(true);
      },
    },
    async (page, asked) => {
      await run(page).click();
      await midway.promise;
      await expect(row(page, 'person')).toHaveAttribute('data-state', 'works');
      await expect(row(page, 'project')).toHaveAttribute('data-state', 'running');
      await expect(row(page, 'place')).toHaveAttribute('data-state', 'running');
      await expect(row(page, 'person')).toContainText('Person: good enough');
      await expect(page.locator('#memory-check-note')).toContainText('conversation 4 of 12');
      // The run takes minutes: its button is off and another run cannot start from the window.
      await expect(run(page)).toHaveAttribute('aria-busy', 'true');
      await expect(run(page)).toBeDisabled();
      await expect(page.locator('#memory-check-cancel')).toBeVisible();
      await expect(outcome(page)).toHaveCount(0);
      await show(page, 'memory-check-running');

      finish.release();
      await expect(outcome(page)).toContainText('good enough for Construct');
      await expect(outcome(page)).toContainText('295,800 tokens in, 13,787 out');
      await expect(page.locator('#memory-check-rows svg.lucide-circle-check')).toHaveCount(3);
      await expect(run(page)).toBeEnabled();
      await expect(page.locator('#memory-check-cancel')).toHaveCount(0);
      // Only the kinds, the verdict and the tokens: no case name and no text of the agent.
      await expect(block(page)).not.toContainText('a case');
      await expect(block(page)).not.toContainText('the agent text');
      expect(asked()).toBe(1);
      await show(page, 'memory-check-passed');
    },
  );
});

test('a run under the level shows the kind that failed and says the model is not good enough', async ({
  session,
}) => {
  await withCheck(
    session,
    {
      keySet: true,
      run: (send) => {
        send(kindsLine);
        send(caseLine(12));
        send(checkLine('person', true));
        send(checkLine('project', false));
        send(checkLine('place', true));
        return Promise.resolve(resultLine(false));
      },
    },
    async (page) => {
      await run(page).click();
      await expect(outcome(page)).toContainText('not good enough for Construct');
      await expect(outcome(page)).toHaveAttribute('role', 'alert');
      await expect(outcome(page)).toContainText('295,800 tokens in, 13,787 out');
      await expect(row(page, 'project')).toHaveAttribute('data-state', 'failed');
      await expect(row(page, 'project')).toContainText('Project: not good enough');
      await expect(row(page, 'person')).toHaveAttribute('data-state', 'works');
      await show(page, 'memory-check-failed');
    },
  );
});

test('a judge answer that cannot be read keeps the model from passing, and the window says so', async ({
  session,
}) => {
  await withCheck(
    session,
    {
      keySet: true,
      run: (send) => {
        send(kindsLine);
        for (const name of kinds) {
          send(checkLine(name, true));
        }
        return Promise.resolve(resultLine(false, 3));
      },
    },
    async (page) => {
      await run(page).click();
      await expect(outcome(page)).toContainText('3 answers of the scorer could not be read');
      await expect(outcome(page)).toContainText('not good enough');
    },
  );
});

test('a run the agent refuses shows its reason, and the button is on again', async ({
  session,
}) => {
  await withCheck(
    session,
    {
      keySet: true,
      run: () => Promise.resolve(JSON.stringify({ error: 'a memory check is already running' })),
    },
    async (page) => {
      await run(page).click();
      await expect(outcome(page)).toContainText(
        'The memory check stopped: a memory check is already running',
      );
      await expect(outcome(page)).toHaveAttribute('role', 'alert');
      await expect(run(page)).toBeEnabled();
      await show(page, 'memory-check-refused');
    },
  );
});

test('a run that breaks off keeps the kinds that ended and says what happened', async ({
  session,
}) => {
  await withCheck(
    session,
    {
      keySet: true,
      run: (send) => {
        send(kindsLine);
        send(caseLine(3));
        send(checkLine('person', true));
        return Promise.resolve(
          JSON.stringify({ error: 'the memory of the scratch agent could not be read' }),
        );
      },
    },
    async (page) => {
      await run(page).click();
      await expect(outcome(page)).toContainText('could not be read');
      await expect(row(page, 'person')).toHaveAttribute('data-state', 'works');
      // A kind that was still waiting is not left spinning.
      await expect(row(page, 'project')).toHaveCount(0);
      await expect(page.locator('#memory-check-rows [data-state="running"]')).toHaveCount(0);
    },
  );
});

test('Cancel stops a run, says so, and a new run can start', async ({ session }) => {
  const midway = gate();
  const never = gate();
  await withCheck(
    session,
    {
      keySet: true,
      run: async (send) => {
        send(kindsLine);
        send(checkLine('person', true));
        midway.release();
        await never.promise;
        return '';
      },
    },
    async (page) => {
      await run(page).click();
      await midway.promise;
      await expect(row(page, 'person')).toHaveAttribute('data-state', 'works');
      await page.locator('#memory-check-cancel').click();
      await expect(outcome(page)).toContainText('The memory check was cancelled');
      await expect(run(page)).toBeEnabled();
      await expect(page.locator('#memory-check-rows [data-state="running"]')).toHaveCount(0);
      await show(page, 'memory-check-cancelled');
      never.release();
    },
  );
});
