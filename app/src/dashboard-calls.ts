import { callAgent, dashboardLimits, failureText } from './agent-socket';
import type { Where } from './agent-socket';
import {
  dashboardGetLine,
  forgetActivityLine,
  dashboardNumbersLine,
  dashboardSessionsLine,
  dashboardSummaryLine,
  parseDashboardInput,
  parseDashboardReply,
  parseDocumentReply,
  parseForgetActivity,
  parseForgetActivityReply,
  parseProjectChange,
  parseSessionsInput,
  parseSessionsReply,
  parseSummaryInput,
  parseSummaryReply,
  projectChangeLine,
} from './dashboard-protocol';
import type {
  DashboardResult,
  DocumentResult,
  ForgetActivityResult,
  SessionsResult,
  SummaryResult,
} from './dashboard-protocol';

const invalidInput = 'the window sent a dashboard request in a form the app does not accept';
const invalidActivity = 'the window sent an activity in a form the app does not accept';
const invalidChange = 'the window sent a project change in a form the app does not accept';

export interface DashboardHandlers {
  readonly numbers: (value: unknown) => Promise<DashboardResult>;
  readonly sessions: (value: unknown) => Promise<SessionsResult>;
  readonly summary: (value: unknown) => Promise<SummaryResult>;
  readonly document: () => Promise<DocumentResult>;
  readonly project: (value: unknown) => Promise<DocumentResult>;
  readonly forgetActivity: (value: unknown) => Promise<ForgetActivityResult>;
}

/** What the dashboard channel does. The window's input is checked here: the window is not trusted. */
export function createDashboardHandlers(where: Where): DashboardHandlers {
  return {
    numbers: async (value) => {
      const input = parseDashboardInput(value);
      if (input === null) {
        return { ok: false, error: invalidInput };
      }
      try {
        return parseDashboardReply(
          await callAgent(where.env, where.platform, dashboardNumbersLine(input), dashboardLimits),
        );
      } catch (error) {
        return { ok: false, error: failureText(error) };
      }
    },
    sessions: async (value) => {
      const input = parseSessionsInput(value);
      if (input === null) {
        return { ok: false, error: invalidInput };
      }
      try {
        return parseSessionsReply(
          await callAgent(where.env, where.platform, dashboardSessionsLine(input), dashboardLimits),
        );
      } catch (error) {
        return { ok: false, error: failureText(error) };
      }
    },
    summary: async (value) => {
      const input = parseSummaryInput(value);
      if (input === null) {
        return { ok: false, error: invalidInput };
      }
      try {
        return parseSummaryReply(
          await callAgent(where.env, where.platform, dashboardSummaryLine(input), dashboardLimits),
        );
      } catch (error) {
        return { ok: false, error: failureText(error) };
      }
    },
    document: async () => {
      try {
        return parseDocumentReply(
          await callAgent(where.env, where.platform, dashboardGetLine, dashboardLimits),
        );
      } catch (error) {
        return { ok: false, error: failureText(error) };
      }
    },
    project: async (value) => {
      const change = parseProjectChange(value);
      if (change === null) {
        return { ok: false, error: invalidChange };
      }
      try {
        return parseDocumentReply(
          await callAgent(where.env, where.platform, projectChangeLine(change), dashboardLimits),
        );
      } catch (error) {
        return { ok: false, error: failureText(error) };
      }
    },
    forgetActivity: async (value) => {
      const activity = parseForgetActivity(value);
      if (activity === null) {
        return { ok: false, error: invalidActivity };
      }
      try {
        return parseForgetActivityReply(
          await callAgent(where.env, where.platform, forgetActivityLine(activity), dashboardLimits),
        );
      } catch (error) {
        return { ok: false, error: failureText(error) };
      }
    },
  };
}
