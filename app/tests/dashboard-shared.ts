import { mkdirSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import type { Whose } from '../src/dashboard-protocol';
import type { Session } from './fixtures';

/** The window's clock stands at Wednesday 18 November 2026, so the week is a known one. */
export const now = new Date(2026, 10, 18, 10, 0, 0);

/** The sources the agent asks about: every one it knows, `screen` only where it can record it. */
export function agentSources(screenSupported: boolean): string[] {
  return ['claude_code', 'codex', 'chatgpt', 'claude_app', ...(screenSupported ? ['screen'] : [])];
}

/** The `reads` of the agent's settings answer: the applications and the websites it may read. */
export interface StandInReads {
  readonly apps: { bundle_id: string; name: string; on: boolean; chats: string[] }[];
  readonly hosts: { host: string; on: boolean; chats: string[] }[];
}

/**
 * What the agent answers to `settings-get`; `keySet` tells whether the model has its key, and
 * `question` is the first-start question's state, by default answered, asking about every source
 * the agent knows.
 */
export function settingsReply(
  collecting: boolean,
  screen: { readonly supported: boolean; readonly on: boolean } = { supported: false, on: false },
  keySet = false,
  question: { readonly answered: boolean; readonly sources?: readonly string[] } = {
    answered: true,
  },
  reads?: StandInReads,
): string {
  return JSON.stringify({
    model: { base_url: 'https://example.invalid/v1', model: 'example-model', api_key_set: keySet },
    collection: {
      enabled: collecting,
      claude_code: collecting,
      codex: collecting,
      chatgpt: collecting,
      claude_app: collecting,
      screen: screen.on,
    },
    supports: { screen: screen.supported },
    notice: null,
    answered: question.answered,
    sources: question.sources ?? agentSources(screen.supported),
    ...(reads !== undefined && { reads }),
  });
}

/** The text of the first cell of each row of a table, in the order shown. */
export async function firstCells(page: Page, id: string): Promise<string[]> {
  return page.locator(`#table-${id} tbody tr td:first-child`).allTextContents();
}

/** A widget of a stand-in dashboard document, as the agent writes it. */
export interface StandInWidget {
  readonly id: string;
  readonly kind: string;
  readonly group_by?: string;
  readonly period?: string;
  readonly sessions?: Whose;
  readonly source?: 'ai_sessions' | 'on_screen';
  readonly position: { column: number; row: number; width: number; height: number };
}

/** A widget at `[column, row, width, height]`. */
export function widget(
  id: string,
  kind: string,
  at: [number, number, number, number],
  more: Partial<StandInWidget> = {},
): StandInWidget {
  return {
    id,
    kind,
    position: { column: at[0], row: at[1], width: at[2], height: at[3] },
    ...more,
  };
}

/** The dashboard document the stand-in agent answers with, around `widgets`. */
export function gridPlaces(widgets: readonly StandInWidget[], sessions: Whose = 'own') {
  return {
    type: 'a dashboard type',
    title: 'Activity',
    payload: {
      period: 'this_week',
      sessions,
      widgets,
      hidden_projects: [] as string[],
      project_names: {} as Record<string, string>,
    },
  };
}

/**
 * Puts the dashboard of earlier builds (a total, bars, tables by project and by ticket and the
 * summary of the day) into the agent's workspace, in place of the Time tracker the agent writes
 * now, for the specs that count on those widgets. It may be called before the agent starts, which
 * leaves the file as it is, or after, when the agent reads it within a few seconds. The title is
 * not the earlier default's, so a start of the agent does not move the file to the Time tracker.
 */
export function writeEarlierDashboard(session: Session): void {
  const file = path.join(session.workspaceDir, 'dashboards', 'activity.json');
  const document = {
    ...gridPlaces([
      widget('total', 'total', [0, 0, 12, 2]),
      widget('per-day', 'bars_per_day', [0, 2, 12, 4]),
      widget('by-project', 'table', [0, 6, 6, 5], { group_by: 'project' }),
      widget('by-ticket', 'table', [6, 6, 6, 5], { group_by: 'ticket' }),
      widget('end-of-day', 'day_summary', [0, 11, 12, 3]),
    ]),
    type: 'gts.cf.construct.core.dashboard.v1~cf.construct.dashboard.activity.v5~',
    title: 'Earlier layout',
  };
  mkdirSync(path.dirname(file), { recursive: true });
  writeFileSync(file, `${JSON.stringify(document, null, 2)}\n`);
}
