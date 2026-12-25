import { reads } from './queries/bridge';
import { useQuery, useQueryClient, type QueryClient } from '@tanstack/react-query';
import { useCallback, useContext, useMemo, useState } from 'react';
import { dashboardDocument, numbersOptions, revision, editProjects } from './queries/dashboard';
import { DashboardVisible } from './useRecommendations';
import { readSettings } from './queries/settings';
import { useShownError } from './queries/failure';
import type { SettingsResult } from '../agent-settings';
import type {
  DashboardDocument,
  DashboardResult,
  DocumentProblem,
  ProjectChange,
  SummaryResult,
  Widget,
} from '../dashboard-protocol';
import { dayBounds, dayLabel, periodAnchor, periodDays } from './dashboard-period';
import { lostAgent } from './lost-agent';
import { isTrackerWidget, trackerPeriod } from './time-tracker';
import type { TrackerView } from './time-tracker';

/** How long the page waits before it asks again while the agent reads the history. */
const retryMs = 2000;

/** How often the page asks the agent whether the dashboard file has changed. */
const documentPollMs = 2000;

/**
 * How often the page counts again for the document and the day it already shows, so that work
 * done meanwhile appears without a click. Each count reads the whole history in the agent, so it
 * is not much more often than a person looks.
 */
const refreshMs = 15_000;

type Numbers = Extract<DashboardResult, { ok: true }>;
type Summary = Extract<SummaryResult, { ok: true }>;

/** What one widget has to draw, or why it cannot. */
export type WidgetNumbers =
  | { readonly ok: true; readonly numbers: Numbers }
  | { readonly ok: true; readonly summary: Summary }
  | { readonly ok: false; readonly error: string; readonly reading?: true };

export type ScreenState = 'on' | 'off' | 'unsupported';

/** What the settings say of the time in apps and websites; a computer that cannot has no switch. */
function screenStateOf(settings: SettingsResult): ScreenState {
  if (!settings.ok) {
    return 'on';
  }
  if (!settings.supportsScreen) {
    return 'unsupported';
  }
  return settings.collection.enabled && settings.collection.screen ? 'on' : 'off';
}

/** What the page knows of the dashboard it shows. */
export type DashboardState =
  | { readonly kind: 'reading' }
  | { readonly kind: 'failed'; readonly reason: string }
  | {
      readonly kind: 'ready';
      /** The last good document; none when the file has never passed. */
      readonly document: DashboardDocument | null;
      /** Why the file as it is now is not used. */
      readonly problem: DocumentProblem | null;
      /** The numbers of each widget, by the widget's id. */
      readonly numbers: ReadonlyMap<string, WidgetNumbers>;
      /** Whether the agent collects the user's work; `true` when it did not say. */
      readonly collecting: boolean;
      /**
       * The time in apps and websites: `unsupported` when this computer cannot collect it, whatever
       * the stored switch says, else `on` or `off`. `on` when the agent did not say.
       */
      readonly screen: ScreenState;
    };

/** The agent reads the history first: the count is asked again, and is no failure. */
class ReadingHistory extends Error {}

async function widgetNumbers(
  client: QueryClient,
  document: DashboardDocument,
  widget: Widget,
  anchor: Date,
  view: TrackerView,
): Promise<WidgetNumbers> {
  if (widget.kind === 'day_summary') {
    const input = { day: dayBounds(anchor), widget: widget.id };
    const summary = await client.fetchQuery({
      queryKey: ['dashboard', 'summary', revision(document), input],
      queryFn: () => reads().getDashboardSummary(input),
      gcTime: 0,
    });
    return summary.ok ? { ok: true, summary } : summary;
  }
  // The blocks of the Time tracker count the day or the week the page's switch names.
  const period = isTrackerWidget(widget)
    ? trackerPeriod(widget, view)
    : (widget.period ?? document.period);
  const days = periodDays(period, anchor);
  // The agent leaves out the sessions nobody typed in, so the time of `all` is the user's own and
  // there is no unattended time to tell apart.
  const numbers = await client.fetchQuery(numbersOptions({ days, widget: widget.id }, document));
  return numbers.ok ? { ok: true, numbers } : numbers;
}

export interface DashboardControls {
  readonly state: DashboardState;
  /**
   * The document the page has read, also while the numbers are being counted: the toolbar stands on
   * it, so the arrows and the date do not vanish at every step.
   */
  readonly document: DashboardDocument | null;
  /**
   * Writes the changes to the document, one at a time and in the order asked, and shows the
   * document the agent answers. A change the agent refuses stops the rest of its list.
   */
  readonly change: (changes: readonly ProjectChange[]) => Promise<boolean>;
  /** Why the last change was not made, until the next change or `dismissFailure`. */
  readonly failure: string | null;
  readonly dismissFailure: () => void;
}

/**
 * The dashboard document with the numbers of each of its widgets, counted from the day the page
 * stands on (`day`; see `periodAnchor`), which stands for today. The agent watches the file, so
 * the page asks again every few seconds and reads the numbers again when the document, or the day,
 * changes, and every `refreshMs` besides.
 */
export function useDashboard(day: Date, view: TrackerView = 'week'): DashboardControls {
  const client = useQueryClient();
  const enabled = useContext(DashboardVisible);
  const [failure, setFailure] = useState<string | null>(null);
  const change = useCallback(
    async (list: readonly ProjectChange[]) => {
      setFailure(null);
      const error = await editProjects(client, list);
      setFailure(error);
      return error === null;
    },
    [client],
  );
  const dismissFailure = useCallback(() => setFailure(null), []);
  const look = useQuery({
    ...dashboardDocument,
    enabled,
    refetchInterval: documentPollMs,
    refetchOnWindowFocus: true,
  });
  const { data: file } = look;
  const fileError = useShownError(look);
  const document = file?.document ?? null;
  const anchor = periodAnchor(document, day, view);
  const date = dayLabel(anchor);
  const shape = useMemo(
    () =>
      JSON.stringify([
        date,
        view,
        document && { ...document, hiddenProjects: [], projectNames: {} },
      ]),
    [date, view, document],
  );
  const frameKey = ['dashboard', 'frame', revision(document), date, view];
  // Commit one coherent frame. A project edit may reuse the previous layout while counting.
  const count = useQuery<{
    shape: string;
    entries: readonly (readonly [string, WidgetNumbers])[];
    whole: boolean;
    collecting: boolean;
    screen: ScreenState;
    failure: string | null;
  }>({
    queryKey: frameKey,
    enabled: enabled && !!document,
    gcTime: 0,
    refetchOnWindowFocus: true,
    refetchInterval: (query) => (query.state.error instanceof ReadingHistory ? retryMs : refreshMs),
    // A retry leaves the previous frame of the same layout on show, where an error would drop it.
    // It ends once no page on show wants the frame.
    retry: (_, error) =>
      error instanceof ReadingHistory &&
      client.getQueryCache().find({ queryKey: frameKey, exact: true })?.isActive() === true,
    retryDelay: retryMs,
    placeholderData: (old) => (old?.shape === shape ? old : undefined),
    queryFn: async ({ client, queryKey }) => {
      if (!document) throw new Error('Missing dashboard');
      const [entries, settings] = await Promise.all([
        Promise.all(
          document.widgets.map(
            async (widget) =>
              [widget.id, await widgetNumbers(client, document, widget, anchor, view)] as const,
          ),
        ),
        readSettings(client),
      ]);
      if (entries.some(([, item]) => !item.ok && item.reading)) throw new ReadingHistory();
      const whole = settings.ok && entries.every(([, item]) => item.ok);
      if (!whole && client.getQueryData<{ whole: boolean }>(queryKey)?.whole)
        throw new Error('Incomplete dashboard');
      return {
        shape,
        entries,
        whole,
        collecting: settings.ok && settings.collection.enabled,
        screen: screenStateOf(settings),
        failure: settings.ok ? null : settings.error,
      };
    },
  });
  const { data: loaded } = count;
  const countError = useShownError(count);
  const numbers = useMemo(() => new Map(loaded?.entries), [loaded?.entries]);
  const state = ((): DashboardState => {
    if (!file)
      return fileError ? { kind: 'failed', reason: lostAgent(fileError) } : { kind: 'reading' };
    if (document === null) {
      return {
        kind: 'ready',
        document,
        problem: file.problem,
        numbers: new Map(),
        collecting: true,
        screen: 'on',
      };
    }
    // Numbers of the same page, counted before a project was hidden or renamed, stay on show
    // until the new ones come: the rows do not vanish under the user's hands.
    if (!loaded && countError && !(countError instanceof ReadingHistory))
      return { kind: 'failed', reason: lostAgent(countError) };
    if (loaded?.shape !== shape) {
      return { kind: 'reading' };
    }
    if (loaded.failure !== null) {
      return { kind: 'failed', reason: loaded.failure };
    }
    return {
      kind: 'ready',
      document,
      problem: file.problem,
      numbers,
      collecting: loaded.collecting,
      screen: loaded.screen,
    };
  })();
  return { state, document, change, failure, dismissFailure };
}
