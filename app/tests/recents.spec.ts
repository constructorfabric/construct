import { ask, assistant, configure, rows, test as chatTest } from './chat-helpers';
import { settingsReply } from './dashboard-shared';
import { expect, test } from './fixtures';
import { newHost, withHostAndAgent } from './memory-host';

/** The agent lists `count` conversations, the newest first. */
function titles(count: number): string[] {
  return Array.from({ length: count }, (_, index) => `Talk ${String(index + 1)}`);
}

function agentWith(chats: string[]): (line: string) => string {
  return (line) => {
    if (line === 'settings-get') {
      return settingsReply(true);
    }
    if (line === 'chat-list') {
      return JSON.stringify({
        conversations: chats.map((title, index) => ({
          conversation: `0a0a0a0a-0000-4000-8000-${String(index + 1).padStart(12, '0')}`,
          title,
          time: '2026-11-18T10:30:00Z',
        })),
      });
    }
    if (line.startsWith('chat-get ')) {
      return JSON.stringify({ kind: 'turn', role: 'user', text: 'hello there' });
    }
    return JSON.stringify({ status: 'running', version: '0.1.0', pid: 42 });
  };
}

test('Recents shows five chats and the open one, and Show more and Show less switch the rest', async ({
  session,
}) => {
  const host = newHost(session);
  await withHostAndAgent(session, host, agentWith(titles(8)), async (page) => {
    host.announce();
    // The app starts on the Browser page with the sidebar as a rail; New chat opens it.
    await page.locator('#chat-new').click();
    await expect(page.getByText('Recents', { exact: true })).toBeVisible();
    await expect(rows(page)).toHaveCount(5);
    await expect(rows(page).last()).toContainText('Talk 5');
    const toggle = page.locator('#chat-show-more');
    await expect(toggle).toHaveText('Show more');
    await expect(toggle).toHaveAttribute('aria-expanded', 'false');

    // A chat past the fifth stays in the list while it is open, even when the list is cut.
    await toggle.click();
    await expect(rows(page)).toHaveCount(8);
    await expect(toggle).toHaveText('Show less');
    await expect(toggle).toHaveAttribute('aria-expanded', 'true');
    await rows(page).nth(7).getByRole('button').first().click();
    await toggle.click();
    await expect(rows(page)).toHaveCount(6);
    await expect(rows(page).last()).toContainText('Talk 8');
    await expect(toggle).toHaveText('Show more');
  });
});

test('Recents has no Show more when every chat is shown, and no label when there is no chat', async ({
  session,
}) => {
  const host = newHost(session);
  await withHostAndAgent(session, host, agentWith(titles(5)), async (page) => {
    host.announce();
    await page.locator('#chat-new').click();
    await expect(rows(page)).toHaveCount(5);
    await expect(page.locator('#chat-show-more')).toHaveCount(0);
  });
  const empty = newHost(session);
  await withHostAndAgent(session, empty, agentWith([]), async (page) => {
    empty.announce();
    await expect(page.locator('#chat-new')).toBeVisible();
    await expect(page.getByText('Recents', { exact: true })).toHaveCount(0);
  });
});

chatTest(
  'Recents keeps a chat that is answering when the list is cut, and is cut to five again when it is done',
  async ({ page, provider }) => {
    provider.scripts = [
      { chunks: ['Alpha ', 'goes ', 'on.'], pauseMs: 0, holdAt: 1 },
      ...Array.from({ length: 6 }, (_, index) => ({
        chunks: [`Answer ${String(index + 2)}.`],
        pauseMs: 0,
      })),
    ];
    await configure(page, { address: provider.url });
    await ask(page, 'question 1');
    await expect(assistant(page)).toHaveText('Alpha');
    for (let number = 2; number <= 7; number += 1) {
      await page.locator('#chat-new').click();
      await ask(page, `question ${String(number)}`);
      await expect(assistant(page)).toHaveText(`Answer ${String(number)}.`);
    }

    // Seven chats, the oldest still answering: five newest and the answering one are shown.
    const toggle = page.locator('#chat-show-more');
    await expect(toggle).toHaveText('Show more');
    await expect(rows(page)).toHaveCount(6);
    const first = rows(page).filter({ hasText: 'question 1' });
    await expect(first).toHaveCount(1);
    await expect(first.locator('[data-row-status]')).toHaveText('Answering');

    await toggle.click();
    await expect(rows(page)).toHaveCount(7);
    await toggle.click();
    await expect(rows(page)).toHaveCount(6);
    await expect(first).toHaveCount(1);

    // When the answer ends the chat is the newest one, and the list is cut to five again.
    provider.release();
    await expect(first.locator('[data-row-status]')).toHaveCount(0);
    await expect(rows(page)).toHaveCount(5);
    await expect(rows(page).filter({ hasText: 'question 2' })).toHaveCount(0);
  },
);
