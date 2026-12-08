import type { Page } from '@playwright/test';
import { expect, test as base } from './fixtures';
import { goodKey, goodModel, providerFixture } from './provider';
import type { Provider } from './provider';

/** The window's test with a fake `provider` for each test. */
export const test = base.extend<{ provider: Provider }>(providerFixture);

/** Saves a model on the Settings page and goes back to the Chat page. */
export async function configure(
  page: Page,
  fields: { address: string; model?: string; key?: string },
): Promise<void> {
  await page.getByRole('button', { name: 'Settings', exact: true }).click();
  await page.getByRole('tab', { name: 'Model', exact: true }).click();
  await page.getByLabel('Address').fill(fields.address);
  await page.getByLabel('Model name').fill(fields.model ?? goodModel);
  await page.getByLabel('API key', { exact: true }).fill(fields.key ?? goodKey);
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page.locator('#model-outcome')).toContainText('Saved');
  await page.locator('#chat-new').click();
}

/** The app starts on the Browser page with the chat in a column; New chat makes the chat the page. */
export async function openChatPage(page: Page): Promise<void> {
  await page.locator('#chat-new').click();
  await expect(page.locator('#chat-dock')).toHaveAttribute('data-mode', 'page');
}

export const rows = (page: Page) => page.locator('#chat-conversations li');
export const input = (page: Page) => page.locator('#chat-input');
export const assistant = (page: Page) => page.locator('[data-role=assistant]');

export async function ask(page: Page, message: string): Promise<void> {
  await input(page).fill(message);
  await input(page).press('Enter');
}

/** The line the thread shows for each tool call, unless the line is in a run that is folded. */
export const toolLines = (page: Page) => page.locator('[data-role=tool]');
/** Each run of tool calls in a row, shown as one line that opens to the lines of its calls. */
export const toolRuns = (page: Page) => page.locator('[data-role=tool-run]');
