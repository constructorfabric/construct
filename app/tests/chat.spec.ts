import { execFileSync } from 'node:child_process';
import type { Page } from '@playwright/test';
import {
  agentBinary,
  captureTestOutput,
  expectNoPolicyViolations,
  expect,
  openApp,
  openSettings,
  windowText,
  withStandIn,
} from './fixtures';
import {
  ask,
  assistant,
  configure,
  input,
  openChatPage,
  rows,
  test,
  toolLines,
  toolRuns,
} from './chat-helpers';
import { settingsReply } from './dashboard-shared';
import { closedPort, goodKey, goodModel } from './provider';
import { screenshotBothThemes } from './screenshots';
import { listRetryMs } from '../src/ui/chat-state';

const reasonDeadlineMs = 15_000;
const stopDeadlineMs = 2000;

const user = (page: Page) => page.locator('[data-role=user]');
const turns = (page: Page) => page.locator('[data-role]');
/** The role of each turn and tool line of the thread, in the order it is shown. */
const roles = (page: Page) =>
  turns(page).evaluateAll((all) => all.map((element) => element.getAttribute('data-role')));

/** The row of the conversation that began with `message`. */
const rowOf = (page: Page, message: string) => rows(page).filter({ hasText: message });
/** The word a row shows while its conversation answers. */
const answering = (page: Page, message: string) =>
  rowOf(page, message).locator('[data-row-status]');
/** The button of a row that opens its conversation. */
const openRow = (page: Page, message: string) => rowOf(page, message).getByRole('button').first();

/**
 * Starts to count the ends of answers that the window is told of, for a test that is on another
 * page while an answer ends. Returns what waits until the window has been told of one.
 */
async function watchEnds(page: Page): Promise<() => Promise<unknown>> {
  await page.evaluate(() => {
    const ends = { count: 0 };
    Reflect.set(window, 'answerEnds', ends);
    window.constructAgent.onChatEvent((chatEvent) => {
      if (chatEvent.event === 'done' || chatEvent.event === 'error') {
        ends.count += 1;
      }
    });
  });
  return () =>
    page.waitForFunction(() => (Reflect.get(window, 'answerEnds') as { count: number }).count > 0);
}

async function atBottom(page: Page): Promise<boolean> {
  return page.locator('#chat-thread').evaluate((element) => {
    return element.scrollHeight - element.scrollTop - element.clientHeight <= 48;
  });
}

test('Chat is the first page and opens by default, with two example questions', async ({
  page,
}) => {
  await expect(
    page
      .getByRole('navigation', { name: 'Pages' })
      .getByRole('list')
      .first()
      .getByRole('button')
      .first(),
  ).toHaveText('New chat');
  await expect(page.locator('#chat-empty')).toBeVisible();
  await expect(page.locator('#chat-empty button')).toContainText([
    'What do you know about me?',
    'I mostly write Rust',
  ]);
  await expect(input(page)).toBeFocused();
  await expect(page.locator('#chat-send-button')).toBeDisabled();
  await expect(page.locator('#chat-new')).toBeVisible();
  await expect(page.locator('#chat-delete-all')).toHaveCount(0);
  await screenshotBothThemes(page, 'chat-empty');
});

test('with no model set the page links to Settings, before and after a message', async ({
  page,
}) => {
  await expect(page.locator('#chat-no-model')).toBeVisible({ timeout: 10_000 });
  const tab = (name: string) => page.getByRole('tab', { name, exact: true });
  await page.locator('#chat-open-settings').click();
  await expect(page.getByRole('heading', { name: 'Settings' })).toBeVisible();
  await expect(tab('Model')).toHaveAttribute('aria-selected', 'true');
  await tab('Your data').click();
  await page.locator('#chat-new').click();

  await ask(page, 'hello');
  await expect(page.locator('#chat-failure')).toContainText('No model is set');
  await expect(page.locator('#chat-no-model')).toHaveCount(0);
  await expect(user(page)).toHaveText(['hello']);
  await page.locator('#chat-failure-settings').click();
  await expect(page.getByRole('heading', { name: 'Settings' })).toBeVisible();
  await expect(tab('Model')).toHaveAttribute('aria-selected', 'true');

  // Try again sends the same message once more, and the thread keeps one copy of it.
  await page.locator('#chat-retry').click();
  await expect(page.locator('#chat-failure')).toContainText('No model is set');
  await expect(user(page)).toHaveText(['hello']);
});

test('the answer streams in, Enter sends and Shift+Enter is a new line', async ({
  page,
  provider,
}) => {
  provider.script = {
    chunks: ['Hello ', 'from ', 'the agent, ', 'and the end.'],
    pauseMs: 200,
    holdAt: 3,
  };
  await configure(page, { address: provider.url });

  await input(page).fill('first line');
  await input(page).press('Shift+Enter');
  await input(page).pressSequentially('second line');
  await expect(input(page)).toHaveValue('first line\nsecond line');
  expect(provider.seen.length).toBe(0);
  await input(page).press('Enter');

  // Text is on screen before the provider has sent its last piece.
  await expect(assistant(page)).toContainText('Hello from the agent,');
  expect(provider.sent()).toBe(3);
  await expect(assistant(page)).not.toContainText('and the end.');
  await expect(page.locator('#chat-stop-button')).toBeVisible();
  await expect(user(page)).toContainText('first line');
  await expect(user(page)).toContainText('second line');

  // Typing and sending stay allowed while the answer goes on: the next message may go at once.
  await input(page).fill('next');
  await expect(page.locator('#chat-send-button')).toBeEnabled();
  expect(provider.seen.length).toBe(1);

  provider.release();
  await expect(assistant(page)).toHaveText('Hello from the agent, and the end.');
  await expect(page.locator('#chat-stop-button')).toHaveCount(0);
  await expect(page.locator('#chat-failure')).toHaveCount(0);
  // The conversation is named after its first message.
  await expect(rows(page)).toHaveCount(1);
  await expect(rows(page).first()).toContainText('first line');
  await expect(page.locator('#chat-send-button')).toBeEnabled();
});

test('the thread follows the answer down only while the reader is at the bottom', async ({
  page,
  provider,
}) => {
  // A list item for each line: Markdown would join plain lines into one paragraph.
  const lines = Array.from({ length: 60 }, (_, index) => `- line ${index}\n`);
  provider.script = { chunks: lines, pauseMs: 20, holdAt: 30 };
  await configure(page, { address: provider.url });

  await ask(page, 'count');
  await expect(assistant(page)).toContainText('line 29');
  expect(provider.sent()).toBe(30);
  await expect.poll(() => atBottom(page)).toBe(true);
  const thread = page.locator('#chat-thread');
  expect(await thread.evaluate((element) => element.scrollHeight > element.clientHeight)).toBe(
    true,
  );

  // The reader scrolls up to read; the rest of the answer must not pull them down.
  await thread.evaluate((element) => {
    element.scrollTop = 0;
  });
  await expect.poll(() => atBottom(page)).toBe(false);
  provider.release();
  await expect(assistant(page)).toContainText('line 59');
  expect(await thread.evaluate((element) => element.scrollTop)).toBeLessThan(100);

  // A reader who is back at the bottom is followed again.
  provider.script = { chunks: lines, pauseMs: 5 };
  await thread.evaluate((element) => {
    element.scrollTop = element.scrollHeight;
  });
  // Also on a slow computer, where several lines arrive before the page is drawn again.
  const devtools = await page.context().newCDPSession(page);
  await devtools.send('Emulation.setCPUThrottlingRate', { rate: 6 });
  await ask(page, 'again');
  await expect(assistant(page).last()).toContainText('line 59', { timeout: 20_000 });
  await expect.poll(() => atBottom(page)).toBe(true);
});

test('Stop ends the answer within 2 seconds, the part stays, and Try again asks again', async ({
  page,
  provider,
}) => {
  provider.script = {
    chunks: ['Part one ', 'part two ', 'never'],
    pauseMs: 50,
    holdAt: 2,
    forever: true,
  };
  await configure(page, { address: provider.url });

  await ask(page, 'long answer please');
  await expect(assistant(page)).toContainText('Part one part two');

  await page.locator('#chat-stop-button').click();
  await expect(page.locator('#chat-failure')).toContainText('Stopped', { timeout: stopDeadlineMs });
  await expect(assistant(page)).toHaveText('Part one part two');
  await expect(page.locator('#chat-stop-button')).toHaveCount(0);
  // The agent let go of the provider, so the request is closed there too.
  await expect.poll(() => provider.aborted()).toBe(1);

  provider.script = { chunks: ['Second ', 'try.'], pauseMs: 0 };
  await page.locator('#chat-retry').click();
  await expect(assistant(page).last()).toHaveText('Second try.');
  await expect(page.locator('#chat-failure')).toHaveCount(0);
  expect(provider.seen.length).toBe(2);

  // What the agent stored: the stopped part is in the conversation, read back with chat-get.
  await page.locator('#chat-new').click();
  await rows(page).first().getByRole('button').first().click();
  await expect(turns(page)).toHaveText([
    'long answer please',
    'Part one part two',
    'long answer please',
    'Second try.',
  ]);
});

test('after closing the app and the agent and starting both again the conversation is back', async ({
  session,
  provider,
}) => {
  provider.script = { chunks: ['Rust ', 'is fine.'], pauseMs: 0 };
  const first = await openApp(session);
  try {
    await configure(first.page, { address: provider.url });
    await ask(first.page, 'what do I write');
    await expect(assistant(first.page)).toHaveText('Rust is fine.');
    await expect(rows(first.page)).toHaveCount(1);
    await expectNoPolicyViolations(first.page);
  } finally {
    await first.app.close();
  }
  await session.stopAgent();
  await session.startAgent();

  const second = await openApp(session);
  try {
    await openChatPage(second.page);
    await expect(rows(second.page)).toHaveCount(1);
    await expect(rows(second.page).first()).toContainText('what do I write');
    await expect(second.page.locator('#chat-empty')).toBeVisible();
    await rows(second.page).first().getByRole('button').first().click();
    await expect(user(second.page)).toHaveText(['what do I write']);
    await expect(assistant(second.page)).toHaveText('Rust is fine.');
    // The conversation goes on after the restart.
    provider.script = { chunks: ['Still ', 'here.'], pauseMs: 0 };
    await ask(second.page, 'and now');
    await expect(assistant(second.page).last()).toHaveText('Still here.');
    await expect(rows(second.page)).toHaveCount(1);
    await expectNoPolicyViolations(second.page);
  } finally {
    await second.app.close();
  }
});

test('New chat, delete and Delete all work, and the newest conversation is on top', async ({
  page,
  provider,
}) => {
  await configure(page, { address: provider.url });
  for (const message of ['one', 'two', 'three']) {
    provider.script = { chunks: [`answer to ${message}`], pauseMs: 0 };
    await page.locator('#chat-new').click();
    await ask(page, message);
    await expect(assistant(page)).toHaveText(`answer to ${message}`);
    await expect(rows(page)).toHaveCount(['one', 'two', 'three'].indexOf(message) + 1);
  }
  await expect(rows(page)).toHaveText(['three', 'two', 'one']);

  await page.locator('#chat-new').click();
  await expect(page.locator('#chat-empty')).toBeVisible();
  await expect(user(page)).toHaveCount(0);

  await rows(page).nth(1).getByRole('button').first().click();
  await expect(user(page)).toHaveText(['two']);
  await expect(assistant(page)).toHaveText('answer to two');

  await page.getByRole('button', { name: 'Delete conversation: two' }).click();
  await expect(rows(page)).toHaveText(['three', 'one']);
  // The conversation that was open is gone, so the page is a new chat.
  await expect(page.locator('#chat-empty')).toBeVisible();

  // Delete all is not in the sidebar: it is in Settings, under "Your data".
  await expect(page.locator('#chat-delete-all')).toHaveCount(0);
  await page.getByRole('button', { name: 'Settings', exact: true }).click();
  await page.getByRole('tab', { name: 'Your data', exact: true }).click();
  await page.locator('#chat-delete-all').click();
  await expect(page.getByRole('alertdialog', { name: 'Delete all conversations?' })).toBeVisible();
  await page.locator('#chat-delete-all-cancel').click();
  await page.locator('#chat-new').click();
  await expect(rows(page)).toHaveCount(2);
  await page.getByRole('button', { name: 'Settings', exact: true }).click();
  await page.getByRole('tab', { name: 'Your data', exact: true }).click();
  await page.locator('#chat-delete-all').click();
  await page.locator('#chat-delete-all-confirm').click();
  await expect(page.locator('#chat-delete-all')).toBeDisabled();
  await page.locator('#chat-new').click();
  await expect(rows(page)).toHaveCount(0);
});

test('a wrong key shows its reason within 15 seconds', async ({ page, provider }) => {
  await configure(page, { address: provider.url, key: 'sk-wrong' });
  await ask(page, 'hello');
  await expect(page.locator('#chat-failure')).toContainText('did not accept the API key', {
    timeout: reasonDeadlineMs,
  });
  await expect(page.locator('#chat-failure-settings')).toBeVisible();
});

test('an unknown model shows its reason within 15 seconds', async ({ page, provider }) => {
  await configure(page, { address: provider.url, model: 'no-such-model' });
  await ask(page, 'hello');
  await expect(page.locator('#chat-failure')).toContainText('no model with this name', {
    timeout: reasonDeadlineMs,
  });
});

test('an address with nothing behind it shows its reason within 15 seconds', async ({ page }) => {
  await configure(page, { address: `http://127.0.0.1:${await closedPort()}/v1` });
  await ask(page, 'hello');
  await expect(page.locator('#chat-failure')).toContainText('Nothing answered', {
    timeout: reasonDeadlineMs,
  });
});

/** The menu has no Chat item: the way back to the chat is the open conversation's row, or New chat. */
async function goTo(page: Page, name: string): Promise<void> {
  if (name === 'Chat') {
    const open = page.locator('#chat-conversations [aria-current=true]').first();
    await ((await open.count()) > 0 ? open : page.locator('#chat-new')).click();
    return;
  }
  await page.getByRole('button', { name, exact: true }).click();
}

test('a running answer goes on while the person is on another page', async ({ page, provider }) => {
  provider.script = { chunks: ['Part ', 'one ', 'end.'], pauseMs: 0, holdAt: 1 };
  await configure(page, { address: provider.url });
  await ask(page, 'long answer please');
  await expect(assistant(page)).toContainText('Part');

  await goTo(page, 'My tracker');
  // The chat is a column beside the page, and it is the same chat.
  await expect(page.locator('#chat-dock')).toHaveAttribute('data-mode', 'side');
  // Nothing happens when an answer is left alone, so there is nothing to wait for: the wait is the
  // time that leaving a page took to abort the provider before, with some to spare.
  await page.waitForTimeout(stopDeadlineMs + 500);
  expect(provider.aborted()).toBe(0);

  await goTo(page, 'Chat');
  await expect(page.locator('#chat-stop-button')).toBeVisible();
  await expect(page.locator('#chat-failure')).toHaveCount(0);
  await expect(assistant(page)).toHaveText('Part');

  provider.release();
  await expect(assistant(page)).toHaveText('Part one end.');
  await expect(page.locator('#chat-failure')).toHaveCount(0);
  await expect(page.locator('#chat-stop-button')).toHaveCount(0);
  expect(provider.aborted()).toBe(0);
  await screenshotBothThemes(page, 'chat-after-coming-back');
});

test('an answer that ended while the person was away is in the thread', async ({
  page,
  provider,
}) => {
  provider.script = { chunks: ['Part ', 'two ', 'end.'], pauseMs: 0, holdAt: 1 };
  await configure(page, { address: provider.url });
  await ask(page, 'long answer please');
  await expect(assistant(page)).toContainText('Part');

  // The window is told of the end of the answer while the person is on Settings.
  const ended = await watchEnds(page);
  await goTo(page, 'Settings');
  provider.release();
  await ended();

  await goTo(page, 'Chat');
  await expect(assistant(page)).toHaveText('Part two end.');
  await expect(page.locator('#chat-failure')).toHaveCount(0);
  await expect(page.locator('#chat-stop-button')).toHaveCount(0);
  await expect(page.locator('#chat-input')).toBeEnabled();
});

test('an answer that failed while the person was away shows its reason', async ({
  page,
  provider,
}) => {
  provider.script = { chunks: ['Part ', 'never'], pauseMs: 0, holdAt: 1, forever: true };
  await configure(page, { address: provider.url });
  await ask(page, 'long answer please');
  await expect(assistant(page)).toContainText('Part');

  // As in the test above, the window is told of the end of the answer on Settings.
  const ended = await watchEnds(page);
  await goTo(page, 'Settings');
  provider.drop();
  await ended();
  await goTo(page, 'Chat');
  await expect(page.locator('#chat-failure')).toBeVisible();
  await expect(page.locator('#chat-failure')).not.toContainText('Stopped');
  await expect(page.locator('#chat-retry')).toBeVisible();
});

test('a thread scrolled up stays where it was after another page', async ({ page, provider }) => {
  const lines = Array.from({ length: 60 }, (_, index) => `- line ${index}\n`);
  provider.script = { chunks: lines, pauseMs: 20, holdAt: 30 };
  await configure(page, { address: provider.url });
  await ask(page, 'count');
  await expect(assistant(page)).toContainText('line 29');
  const thread = page.locator('#chat-thread');
  await expect.poll(() => atBottom(page)).toBe(true);

  // The reader scrolls up, and leaves while the rest of the answer comes.
  await thread.evaluate((element) => {
    element.scrollTop = 0;
  });
  await expect.poll(() => atBottom(page)).toBe(false);
  await goTo(page, 'My tracker');
  provider.release();
  await expect.poll(() => provider.sent()).toBe(60);
  await goTo(page, 'Chat');
  await expect(assistant(page)).toContainText('line 59');
  expect(await thread.evaluate((element) => element.scrollTop)).toBeLessThan(100);
  expect(await atBottom(page)).toBe(false);

  // A reader who was at the bottom is at the bottom when they come back.
  await thread.evaluate((element) => {
    element.scrollTop = element.scrollHeight;
  });
  await expect.poll(() => atBottom(page)).toBe(true);
  await goTo(page, 'My tracker');
  await goTo(page, 'Chat');
  await expect.poll(() => atBottom(page)).toBe(true);
});

test('Delete all in Settings stops an answer that is running', async ({ page, provider }) => {
  provider.script = { chunks: ['First answer.'], pauseMs: 0 };
  await configure(page, { address: provider.url });
  await ask(page, 'first');
  await expect(assistant(page)).toHaveText('First answer.');
  await expect(rows(page)).toHaveCount(1);
  provider.script = { chunks: ['Part ', 'never'], pauseMs: 0, holdAt: 1, forever: true };
  await ask(page, 'long answer please');
  await expect(assistant(page).last()).toContainText('Part');

  await goTo(page, 'Settings');
  await page.getByRole('tab', { name: 'Your data', exact: true }).click();
  await page.locator('#chat-delete-all').click();
  await page.locator('#chat-delete-all-confirm').click();
  await expect.poll(() => provider.aborted(), { timeout: stopDeadlineMs * 2 }).toBe(1);
  await page.locator('#chat-new').click();
  await expect(rows(page)).toHaveCount(0);
  await expect(page.locator('#chat-empty')).toBeVisible();
  await expect(page.locator('#chat-stop-button')).toHaveCount(0);
});

test('Delete all in Settings stops the answers of every conversation', async ({
  page,
  provider,
}) => {
  provider.scripts = [
    { chunks: ['Part ', 'never'], pauseMs: 0, holdAt: 1, forever: true },
    { chunks: ['Part ', 'never'], pauseMs: 0, holdAt: 1, forever: true },
    { chunks: ['Part ', 'never'], pauseMs: 0, holdAt: 1, forever: true },
  ];
  await configure(page, { address: provider.url });
  await ask(page, 'question A');
  await expect(assistant(page)).toContainText('Part');
  await expect(rows(page)).toHaveCount(1);
  // A second answer in the same conversation, and a third in a new one.
  await ask(page, 'question A again');
  await expect.poll(() => provider.streaming()).toBe(2);
  await page.locator('#chat-new').click();
  await ask(page, 'question B');
  await expect.poll(() => provider.streaming()).toBe(3);
  await expect(rows(page)).toHaveCount(2);

  await goTo(page, 'Settings');
  await page.getByRole('tab', { name: 'Your data', exact: true }).click();
  await page.locator('#chat-delete-all').click();
  await page.locator('#chat-delete-all-confirm').click();
  await expect.poll(() => provider.aborted(), { timeout: stopDeadlineMs * 2 }).toBe(3);
  await page.locator('#chat-new').click();
  await expect(rows(page)).toHaveCount(0);
  await expect(page.locator('#chat-empty')).toBeVisible();
  await expect(page.locator('#chat-stop-button')).toHaveCount(0);
  await expect(page.locator('#chat-failure')).toHaveCount(0);
});

test('a chat message is answered while the dashboard setup runs', async ({ session }) => {
  const asked: string[] = [];
  const chats: { conversation: string; title: string; time: string }[] = [];
  let phase = 'idle';
  const setupReply = (): string =>
    JSON.stringify({ state: phase, sessions: 2, text_bytes: 1536, sent: 0, received: 0 });
  await withStandIn(
    session,
    (line) => {
      if (line === 'dashboard-setup-start {"days":30}') {
        phase = 'writing_files';
        return setupReply();
      }
      if (line === 'dashboard-setup-status') {
        return setupReply();
      }
      if (line.startsWith('dashboard-numbers ')) {
        return JSON.stringify({
          total_minutes: 600,
          session_count: 12,
          hidden_project_count: 0,
          groups: [],
          days: [{ label: '2026-11-18', minutes: 600 }],
        });
      }
      if (line === 'settings-get') {
        return settingsReply(true, { supported: false, on: false }, true);
      }
      if (line === 'chat-list') {
        return JSON.stringify({ conversations: chats });
      }
      if (line.startsWith('chat-send ')) {
        const { message } = JSON.parse(line.slice('chat-send '.length)) as { message: string };
        asked.push(message);
        chats.unshift({ conversation: 'c-1', title: message, time: '2026-01-01T10:00:00Z' });
        return [
          { event: 'start', conversation: 'c-1' },
          { event: 'delta', text: 'The setup goes on, ' },
          { event: 'delta', text: 'and this is answered.' },
          { event: 'done' },
        ]
          .map((event) => JSON.stringify(event))
          .join('\n');
      }
      return runningStatus;
    },
    async (page) => {
      await openSettings(page, 'Dashboard');
      await page.locator('#setup-start').click();
      await expect(page.locator('[data-step="writing_files"]')).toHaveAttribute(
        'data-state',
        'running',
      );

      await goTo(page, 'Chat');
      await ask(page, 'a question while the setup runs');
      await expect(turns(page)).toHaveText([
        'a question while the setup runs',
        'The setup goes on, and this is answered.',
      ]);
      await expect(page.getByText('Another answer is still running.')).toHaveCount(0);
      await expect(page.locator('#chat-failure')).toHaveCount(0);
      expect(asked).toEqual(['a question while the setup runs']);

      // The setup is not touched by the answer.
      await goTo(page, 'Settings');
      await expect(page.locator('[data-step="writing_files"]')).toHaveAttribute(
        'data-state',
        'running',
      );
      await expect(page.locator('#setup-cancel')).toBeVisible();
    },
  );
});

test('neither the key nor the message is in the agent log, the status answer or the output', async ({
  session,
  provider,
}) => {
  const secretMessage = 'private-question-5e91c7';
  provider.script = { chunks: ['An ', 'answer.'], pauseMs: 0 };
  const { app, page, output } = await openApp(session);
  const testOutput = captureTestOutput();
  const logged: string[] = [];
  page.on('console', (message) => logged.push(message.text()));
  try {
    await configure(page, { address: provider.url });
    await ask(page, secretMessage);
    await expect(assistant(page)).toHaveText('An answer.');
    // A refused answer, where an error could repeat the request.
    await page.getByRole('button', { name: 'Settings', exact: true }).click();
    await page.getByRole('tab', { name: 'Model', exact: true }).click();
    await page.getByLabel('API key', { exact: true }).fill('sk-wrong');
    await page.getByRole('button', { name: 'Save' }).click();
    await expect(page.locator('#model-outcome')).toContainText('Saved');
    await page.locator('#chat-new').click();
    await ask(page, `${secretMessage} again`);
    const failure = page.locator('#chat-failure');
    await expect(failure).toContainText('did not accept the API key');
    // Read while the thread and the refusal are on screen. The provider's refusal repeats the key
    // and the request, so a window that let it through would show it here.
    const window = await windowText(page);
    const failureText = await failure.innerText();
    const storage = await page.evaluate(() =>
      JSON.stringify({ ...localStorage, ...sessionStorage }),
    );
    expect(window).toContain(secretMessage);
    await page.getByRole('button', { name: 'Status', exact: true }).click();
    await expect(page.locator('#agent-model')).toHaveText(goodModel, {
      timeout: 10_000,
    });
    const places: Record<string, string> = {
      'the agent log': session.agentLog(),
      'the status answer': execFileSync(agentBinary, ['status'], { env: session.env }).toString(),
      'the console of the window': logged.join('\n'),
      'the output of the app': output(),
      'the output of the test': testOutput.text(),
    };
    for (const [name, text] of Object.entries(places)) {
      expect(text, name).not.toContain(goodKey);
      expect(text, name).not.toContain(secretMessage);
    }
    // The window shows the messages (it is the chat), but never a key or the provider's own text,
    // and it keeps no message in its storage.
    for (const text of [window, failureText]) {
      expect(text).not.toContain(goodKey);
      expect(text).not.toContain('sk-wrong');
      expect(text).not.toContain('bad key');
    }
    expect(storage).not.toContain(secretMessage);
    expect(session.agentLog()).toContain('chat: answer ended');
    await expectNoPolicyViolations(page);
  } finally {
    testOutput.stop();
    await app.close();
  }
});

test('Enter that confirms an input method does not send', async ({ page, provider }) => {
  await configure(page, { address: provider.url });
  await input(page).fill('こんにちは');
  const prevented = await input(page).evaluate((element) => {
    const event = new KeyboardEvent('keydown', {
      key: 'Enter',
      isComposing: true,
      bubbles: true,
      cancelable: true,
    });
    element.dispatchEvent(event);
    return event.defaultPrevented;
  });
  expect(prevented).toBe(false);
  await expect(input(page)).toHaveValue('こんにちは');
  expect(provider.seen).toHaveLength(0);
  await input(page).press('Enter');
  await expect(assistant(page)).toHaveCount(1);
  expect(provider.seen).toHaveLength(1);
});

test('a message typed while a conversation is being read stays in the box and is not sent', async ({
  page,
  provider,
  session,
}) => {
  provider.script = { chunks: ['Stored answer.'], pauseMs: 0 };
  await configure(page, { address: provider.url });
  await ask(page, 'stored question');
  await expect(assistant(page)).toHaveText('Stored answer.');
  // The window holds a conversation that still answers, and shows it with no read.
  await expect(page.locator('#chat-stop-button')).toHaveCount(0);
  await page.locator('#chat-new').click();
  await expect(rows(page)).toHaveCount(1);

  // A stopped agent cannot answer the read, so the conversation stays "loading".
  session.agent().kill('SIGSTOP');
  try {
    await rows(page).first().getByRole('button').first().click();
    await expect(page.getByLabel('Loading the conversation')).toBeVisible();
    await input(page).fill('typed while loading');
    await input(page).press('Enter');
    await expect(input(page)).toHaveValue('typed while loading');
    expect(provider.seen).toHaveLength(1);
  } finally {
    session.agent().kill('SIGCONT');
  }
  await expect(turns(page)).toHaveText(['stored question', 'Stored answer.']);
  provider.script = { chunks: ['Second answer.'], pauseMs: 0 };
  await input(page).press('Enter');
  await expect(turns(page)).toHaveText([
    'stored question',
    'Stored answer.',
    'typed while loading',
    'Second answer.',
  ]);
});

test('of two conversations chosen while one is being read, the last one is shown', async ({
  page,
  provider,
  session,
}) => {
  await configure(page, { address: provider.url });
  for (const message of ['older', 'newer']) {
    provider.script = { chunks: [`answer to ${message}`], pauseMs: 0 };
    await page.locator('#chat-new').click();
    await ask(page, message);
    await expect(assistant(page)).toHaveText(`answer to ${message}`);
    await expect(page.locator('#chat-stop-button')).toHaveCount(0);
  }
  await expect(rows(page)).toHaveText(['newer', 'older']);
  await page.locator('#chat-new').click();

  session.agent().kill('SIGSTOP');
  try {
    await openRow(page, 'older').click();
    await expect(page.getByLabel('Loading the conversation')).toBeVisible();
    // The person changes their mind before the first read ends.
    await openRow(page, 'newer').click();
  } finally {
    session.agent().kill('SIGCONT');
  }
  await expect(turns(page)).toHaveText(['newer', 'answer to newer']);
  await expect(openRow(page, 'newer')).toHaveAttribute('aria-current', 'true');
  await expect(openRow(page, 'older')).not.toHaveAttribute('aria-current', 'true');
});

test('an example question is sent by a click', async ({ page, provider }) => {
  provider.script = { chunks: ['Rust is ', 'fine.'], pauseMs: 0 };
  await configure(page, { address: provider.url });
  await page.getByRole('button', { name: 'I mostly write Rust' }).click();
  await expect(user(page)).toHaveText(['I mostly write Rust']);
  await expect(assistant(page)).toHaveText('Rust is fine.');
  await expect(rows(page)).toHaveCount(1);
  await expect(page.locator('#chat-empty')).toHaveCount(0);
});

test('New chat and the rows stay on while an answer runs, and only Delete of the row that answers is off', async ({
  page,
  provider,
}) => {
  provider.scripts = [
    { chunks: ['First answer.'], pauseMs: 0 },
    { chunks: ['Part ', 'never'], pauseMs: 0, holdAt: 1, forever: true },
  ];
  await configure(page, { address: provider.url });
  await ask(page, 'first');
  await expect(assistant(page)).toHaveText('First answer.');
  await expect(rows(page)).toHaveCount(1);
  await ask(page, 'second');
  await expect(assistant(page).last()).toContainText('Part');

  const open = rows(page).first().getByRole('button').first();
  const remove = rows(page).first().getByRole('button').last();
  await expect(page.locator('#chat-new')).toBeEnabled();
  await expect(open).toBeEnabled();
  await expect(remove).toBeDisabled();

  await page.locator('#chat-new').click();
  await expect(page.locator('#chat-empty')).toBeVisible();
  await open.click();
  await expect(assistant(page).last()).toContainText('Part');
  await page.locator('#chat-stop-button').click();
  await expect(page.locator('#chat-failure')).toContainText('Stopped');
  await expect(remove).toBeEnabled();
});

test('a new chat is answered while another answer goes on, and both answers are whole', async ({
  page,
  provider,
}) => {
  provider.scripts = [
    { chunks: ['Alpha ', 'goes ', 'on.'], pauseMs: 0, holdAt: 1 },
    { chunks: ['Beta answer.'], pauseMs: 0 },
  ];
  await configure(page, { address: provider.url });
  await ask(page, 'question A');
  await expect(assistant(page)).toHaveText('Alpha');
  await expect(rows(page)).toHaveCount(1);

  await page.locator('#chat-new').click();
  await ask(page, 'question B');
  await expect(turns(page)).toHaveText(['question B', 'Beta answer.']);
  await expect(rows(page)).toHaveCount(2);
  await expect(answering(page, 'question A')).toHaveText('Answering');
  await expect(answering(page, 'question B')).toHaveCount(0);

  // The person opens A: what has come is there, and the rest fills in while they look.
  await openRow(page, 'question A').click();
  await expect(turns(page)).toHaveText(['question A', 'Alpha']);
  await expect(page.locator('#chat-stop-button')).toBeVisible();
  provider.release();
  await expect(turns(page)).toHaveText(['question A', 'Alpha goes on.']);
  await expect(page.locator('#chat-failure')).toHaveCount(0);
  await expect(page.locator('[data-row-status]')).toHaveCount(0);

  // Back in B: its own answer, with nothing of A's in it.
  await openRow(page, 'question B').click();
  await expect(turns(page)).toHaveText(['question B', 'Beta answer.']);
  expect(provider.aborted()).toBe(0);
});

test('Stop ends the answers of the open conversation and leaves the answer of another going', async ({
  page,
  provider,
}) => {
  provider.scripts = [
    { chunks: ['Alpha ', 'never'], pauseMs: 0, holdAt: 1, forever: true },
    { chunks: ['Beta ', 'goes ', 'on.'], pauseMs: 0, holdAt: 1 },
  ];
  await configure(page, { address: provider.url });
  await ask(page, 'question A');
  await expect(assistant(page)).toHaveText('Alpha');
  await expect(rows(page)).toHaveCount(1);
  await page.locator('#chat-new').click();
  await ask(page, 'question B');
  await expect(assistant(page)).toHaveText('Beta');
  await expect(rows(page)).toHaveCount(2);

  await openRow(page, 'question A').click();
  await expect(assistant(page)).toHaveText('Alpha');
  await page.locator('#chat-stop-button').click();
  await expect(page.locator('#chat-failure')).toContainText('Stopped');
  await expect.poll(() => provider.aborted(), { timeout: stopDeadlineMs }).toBe(1);
  await expect(answering(page, 'question A')).toHaveCount(0);
  await expect(answering(page, 'question B')).toHaveText('Answering');

  provider.release();
  await openRow(page, 'question B').click();
  await expect(turns(page)).toHaveText(['question B', 'Beta goes on.']);
  await expect(page.locator('#chat-failure')).toHaveCount(0);
  await expect(page.locator('[data-row-status]')).toHaveCount(0);
  expect(provider.aborted()).toBe(1);
});

test('two messages sent one after the other in one conversation are both answered', async ({
  page,
  provider,
}) => {
  provider.scripts = [
    { chunks: ['First ', 'answer.'], pauseMs: 0, holdAt: 1 },
    { chunks: ['Second answer.'], pauseMs: 0 },
  ];
  await configure(page, { address: provider.url });
  await ask(page, 'first');
  await expect(assistant(page)).toHaveText('First');
  // The box takes the next message while the first answer goes on.
  await expect(input(page)).toBeEnabled();
  await ask(page, 'second');
  await expect(turns(page)).toHaveText(['first', 'First', 'second', 'Second answer.']);

  provider.release();
  await expect(turns(page)).toHaveText(['first', 'First answer.', 'second', 'Second answer.']);
  await expect(page.locator('#chat-failure')).toHaveCount(0);
  await expect(page.locator('#chat-stop-button')).toHaveCount(0);
  await expect(rows(page)).toHaveCount(1);
});

test('each conversation keeps its own scroll position', async ({ page, provider }) => {
  const lines = (name: string) =>
    Array.from({ length: 60 }, (_, index) => `- ${name} line ${String(index)}\n`);
  provider.scripts = [
    { chunks: lines('alpha'), pauseMs: 0 },
    { chunks: lines('beta'), pauseMs: 0 },
  ];
  await configure(page, { address: provider.url });
  await ask(page, 'count alpha');
  await expect(assistant(page)).toContainText('alpha line 59');
  await page.locator('#chat-new').click();
  await ask(page, 'count beta');
  await expect(assistant(page)).toContainText('beta line 59');
  await expect(page.locator('#chat-stop-button')).toHaveCount(0);
  await expect(rows(page)).toHaveCount(2);

  // Beta is read to the bottom; Alpha is scrolled up to its top. A stream this fast may leave the
  // thread a little short of the end, so the reader goes to the end here.
  const thread = page.locator('#chat-thread');
  await thread.evaluate((element) => {
    element.scrollTop = element.scrollHeight;
  });
  await expect.poll(() => atBottom(page)).toBe(true);
  await openRow(page, 'count alpha').click();
  await expect(assistant(page)).toContainText('alpha line 59');
  // A thread that opens goes to its end over a few frames, sooner than a person can scroll.
  await expect.poll(() => atBottom(page)).toBe(true);
  await page.waitForTimeout(300);
  await thread.evaluate((element) => {
    element.scrollTop = 0;
  });
  await expect.poll(() => atBottom(page)).toBe(false);
  await openRow(page, 'count beta').click();
  await expect(assistant(page)).toContainText('beta line 59');
  await expect.poll(() => atBottom(page)).toBe(true);

  await openRow(page, 'count alpha').click();
  await expect(assistant(page)).toContainText('alpha line 59');
  expect(await thread.evaluate((element) => element.scrollTop)).toBeLessThan(100);
  expect(await atBottom(page)).toBe(false);
  await openRow(page, 'count beta').click();
  await expect.poll(() => atBottom(page)).toBe(true);
});

test('screenshots of the list with two conversations that answer, in the light and the dark theme', async ({
  page,
  provider,
}) => {
  provider.scripts = [
    { chunks: ['Here is what I know so far:\n', 'You write Rust.'], pauseMs: 0, holdAt: 1 },
    { chunks: ['Rust is a good choice for ', 'a local agent.'], pauseMs: 0, holdAt: 1 },
  ];
  await configure(page, { address: provider.url });
  await ask(page, 'What do you know about me?');
  await expect(assistant(page)).toContainText('what I know');
  await page.locator('#chat-new').click();
  await ask(page, 'I mostly write Rust');
  await expect(assistant(page)).toContainText('Rust is a good choice');
  await expect(rows(page)).toHaveCount(2);
  await expect(page.locator('[data-row-status]')).toHaveText(['Answering', 'Answering']);
  try {
    await screenshotBothThemes(page, 'chat-list-two-answering');
  } finally {
    provider.release();
  }
  await expect(page.locator('[data-row-status]')).toHaveCount(0);
});

test('screenshots of a conversation in the light and the dark theme', async ({
  page,
  provider,
}) => {
  await configure(page, { address: provider.url });
  provider.script = { chunks: ['Rust is a good choice for ', 'a local agent.'], pauseMs: 0 };
  await ask(page, 'I mostly write Rust');
  await expect(assistant(page)).toHaveText('Rust is a good choice for a local agent.');
  provider.script = {
    chunks: [
      'Here is what I know so far:\n',
      '- you write Rust\n',
      '- you like small, local tools\n',
    ],
    pauseMs: 0,
  };
  await page.locator('#chat-new').click();
  await ask(page, 'What do you know about me?');
  await expect(assistant(page)).toContainText('small, local tools');
  await expect(rows(page)).toHaveCount(2);
  await screenshotBothThemes(page, 'chat-streamed');
});

test('tool calls in a row are one line that moves while they run, folds, opens, and stays after a restart', async ({
  session,
  provider,
}) => {
  const secret = 'violet-ledger-7731';
  provider.calls = [
    { name: 'Write', arguments: { file_path: 'notes/plan.txt', content: `alpha ${secret}` } },
    {
      name: 'Edit',
      arguments: { file_path: 'notes/plan.txt', old_string: 'alpha', new_string: 'omega-0042' },
    },
  ];
  // The final answer waits before its first piece, so the thread can be read with both lines in.
  provider.script = { chunks: ['I ', 'saved the plan.'], pauseMs: 0, holdAt: 0 };
  const first = await openApp(session);
  try {
    await configure(first.page, { address: provider.url });
    await ask(first.page, 'save my plan');
    const run = toolRuns(first.page);
    const runLine = run.getByRole('button');
    // While the answer is on the second call, the run's one line is that call, moving, and the
    // waiting spinner gives way to it.
    await expect(run.locator('.shimmer')).toHaveText('Changed notes/plan.txt');
    // The class does something only with the kit's utilities loaded: the sweep runs.
    await expect(run.locator('.shimmer')).toHaveCSS('animation-name', 'shimmer-sweep');
    await expect(run.getByRole('status')).toHaveCount(1);
    await expect(runLine).toHaveAttribute('aria-expanded', 'false');
    await expect(toolLines(first.page)).toHaveCount(0);
    await expect(first.page.locator('#chat-waiting')).toHaveCount(0);
    await expect(assistant(first.page)).toHaveCount(0);

    // The held answer is the third request; releasing earlier would open the gate of the second.
    await expect.poll(() => provider.seen.length).toBe(3);
    provider.release();
    await expect(assistant(first.page)).toHaveText('I saved the plan.');
    await expect(first.page.locator('#chat-stop-button')).toHaveCount(0);
    await expect(first.page.locator('.shimmer')).toHaveCount(0);
    // The run stands between the question and the answer, folded, and says what it holds.
    await expect(runLine).toHaveText('Used 2 tools');
    await expect(runLine).toHaveAttribute('aria-expanded', 'false');
    expect(await roles(first.page)).toEqual(['user', 'tool-run', 'assistant']);
    await screenshotBothThemes(first.page, 'chat-tool-run-folded');
    // Opened, it shows the line of each call, in order.
    await runLine.click();
    await expect(runLine).toHaveAttribute('aria-expanded', 'true');
    await expect(toolLines(first.page)).toHaveText([
      'Wrote notes/plan.txt',
      'Changed notes/plan.txt',
    ]);
    expect(await roles(first.page)).toEqual(['user', 'tool-run', 'tool', 'tool', 'assistant']);
    await screenshotBothThemes(first.page, 'chat-tool-run-open');
    const text = await windowText(first.page);
    expect(text).not.toContain(secret);
    expect(text).not.toContain('alpha');
    expect(text).not.toContain('omega-0042');
    await expectNoPolicyViolations(first.page);
  } finally {
    await first.app.close();
  }
  await session.stopAgent();
  await session.startAgent();

  const second = await openApp(session);
  try {
    await openChatPage(second.page);
    await rows(second.page).first().getByRole('button').first().click();
    await expect(assistant(second.page)).toHaveText('I saved the plan.');
    expect(await roles(second.page)).toEqual(['user', 'tool-run', 'assistant']);
    await expect(toolRuns(second.page).getByRole('button')).toHaveText('Used 2 tools');
    await toolRuns(second.page).getByRole('button').click();
    await expect(toolLines(second.page)).toHaveText([
      'Wrote notes/plan.txt',
      'Changed notes/plan.txt',
    ]);
    await expect(second.page.locator('.shimmer')).toHaveCount(0);
    expect(await windowText(second.page)).not.toContain(secret);
    await expectNoPolicyViolations(second.page);
  } finally {
    await second.app.close();
  }
});

test('a thread that ends on a tool line stops shimmering when the answer is stopped', async ({
  page,
  provider,
}) => {
  provider.calls = [{ name: 'Write', arguments: { file_path: 'notes/plan.txt', content: 'x' } }];
  // The next request is never answered, so the answer stays on the tool line until Stop.
  provider.script = { chunks: ['never'], pauseMs: 0, holdAt: 0, forever: true };
  await configure(page, { address: provider.url });
  await ask(page, 'save my plan');
  await expect(toolLines(page)).toHaveText(['Wrote notes/plan.txt']);
  await expect(toolLines(page).last().locator('.shimmer')).toHaveCount(1);

  await page.locator('#chat-stop-button').click();
  await expect(page.locator('#chat-failure')).toContainText('Stopped');
  expect(await roles(page)).toEqual(['user', 'tool']);
  await expect(page.locator('.shimmer')).toHaveCount(0);
});

const listDeadlineMs = 10_000;
/** Long enough for two retries of the list to have fired, were they still going. */
const twoRetriesMs = 2 * listRetryMs + 500;
/** Long enough for one retry, and too short for the look for changes a phone made. */
const oneRetryMs = listRetryMs + 500;
const atOnceMs = 2000;
const keptChat = JSON.stringify({
  conversations: [{ conversation: 'c-1', title: 'kept chat', time: '2026-01-01T10:00:00Z' }],
});
const runningStatus = JSON.stringify({ status: 'running', version: '1.0.0', pid: 1 });
const notReady = JSON.stringify({ error: 'not ready' });

test('the old chats show once an agent that was not there at the start comes up, with no message sent', async ({
  session,
  provider,
}) => {
  provider.script = { chunks: ['Fine.'], pauseMs: 0 };
  const first = await openApp(session);
  try {
    await configure(first.page, { address: provider.url });
    await ask(first.page, 'an old question');
    await expect(assistant(first.page)).toHaveText('Fine.');
    await expect(rows(first.page)).toHaveCount(1);
  } finally {
    await first.app.close();
  }
  await session.stopAgent();

  const second = await openApp(session);
  try {
    await openChatPage(second.page);
    await expect(second.page.locator('#chat-notice')).toBeVisible();
    await expect(rows(second.page)).toHaveCount(0);
    await session.startAgent();
    await expect(rows(second.page)).toHaveText(['an old question'], { timeout: listDeadlineMs });
    await expect(second.page.locator('#chat-notice')).toHaveCount(0);
    await screenshotBothThemes(second.page, 'chat-list-after-late-start');
    await expectNoPolicyViolations(second.page);
  } finally {
    await second.app.close();
  }
});

test('a first read of the list that fails shows its reason, and the list shows once the agent answers', async ({
  session,
}) => {
  let reads = 0;
  await withStandIn(
    session,
    (line) => {
      if (line !== 'chat-list') {
        return notReady;
      }
      reads += 1;
      return reads === 1 ? JSON.stringify({ error: 'the store is still starting' }) : keptChat;
    },
    async (page) => {
      await openChatPage(page);
      await expect(page.locator('#chat-notice')).toContainText('the store is still starting');
      await expect(rows(page)).toHaveText(['kept chat'], { timeout: listDeadlineMs });
      await expect(page.locator('#chat-notice')).toHaveCount(0);
      const readsWhenListed = reads;
      await page.waitForTimeout(twoRetriesMs);
      // The retries end once a read has worked. The agent does not run here, so nothing else reads.
      expect(reads).toBe(readsWhenListed);
    },
  );
});

test('the list is read again as soon as the agent says it is running, not at the next retry', async ({
  session,
}) => {
  const readTimes: number[] = [];
  await withStandIn(
    session,
    (line) => {
      if (line === 'status') {
        return runningStatus;
      }
      if (line !== 'chat-list') {
        return notReady;
      }
      readTimes.push(Date.now());
      return readTimes.length === 1
        ? JSON.stringify({ error: 'the store is still starting' })
        : keptChat;
    },
    async (page) => {
      await openChatPage(page);
      await expect(rows(page)).toHaveText(['kept chat'], { timeout: listDeadlineMs });
      await expect(page.locator('#chat-notice')).toHaveCount(0);
      // The second read came before the retry was due, so the agent saying it is running made it.
      const [firstRead = 0, secondRead = Infinity] = readTimes;
      expect(secondRead - firstRead).toBeLessThan(listRetryMs);
      // The retry that was waiting does not read again, and no notice comes back over the list.
      await page.waitForTimeout(oneRetryMs);
      expect(readTimes).toHaveLength(2);
      await expect(page.locator('#chat-notice')).toHaveCount(0);
    },
  );
});

test('against an agent that is up the list shows at once', async ({ session }) => {
  await withStandIn(
    session,
    (line) => (line === 'chat-list' ? keptChat : notReady),
    async (page) => {
      await openChatPage(page);
      await expect(rows(page)).toHaveText(['kept chat'], { timeout: atOnceMs });
      await expect(page.locator('#chat-notice')).toHaveCount(0);
    },
  );
});
