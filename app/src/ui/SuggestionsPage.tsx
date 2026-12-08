import {
  Alert,
  Badge,
  Button,
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyTitle,
  Heading,
  InputGroup,
  InputGroupAddon,
  InputGroupTextarea,
  Spinner,
  Tabs,
  TabsList,
  TabsTrigger,
  Text,
} from '@gears-frontx/ui-kit';
import { ArrowUp, ChevronDown, ChevronRight, CircleCheck } from 'lucide-react';
import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import type { KeyboardEvent, ReactNode } from 'react';
import {
  ADD_ITEM_OPTION,
  INSTRUCT_OPTION,
  LOG_CHECKED_OPTION,
  TIME_TRACKER_SOURCE,
  canClose,
  canInstruct,
  canReply,
  followUp,
  groupOf,
  groupSuggestions,
  hasSession,
  latestStep,
  maxWordsText,
} from '../suggestions-protocol';
import type {
  PlannedLine,
  ProgressEntry,
  RunProgress,
  Suggestion,
  SuggestionGroup,
  SuggestionChoice,
  SuggestionPlace,
  SuggestionUses,
} from '../suggestions-protocol';
import { t } from '../translation';
import styles from './app.module.css';
import { BackHeader } from './components/BackHeader';
import { DelayedLoader } from './components/DelayedLoader';
import { Markdown } from './markdown/Markdown';
import { connectorName } from './connector-name';
import { agoText } from './memory-model';
import { ageGroups } from './suggestion-age';
import { useRunProgress } from './useRunProgress';
import type { SuggestionsState } from './useSuggestions';

function whenText(time: string): string {
  const at = new Date(time);
  return Number.isNaN(at.getTime()) ? time : agoText(at, new Date());
}

/**
 * Where a suggestion came from, as a line: a record it was seen in, or the Time tracker's numbers.
 * The detail page already says in its head that one is from the Time tracker, so it only says when.
 */
function whereText(suggestion: Suggestion, inDetail: boolean): string {
  const time = whenText(suggestion.time);
  if (suggestion.source !== TIME_TRACKER_SOURCE) {
    return t('SuggestionsPage.Where', { source: connectorName(suggestion.source), time });
  }
  return t(inDetail ? 'SuggestionsPage.MadeTimeTracker' : 'SuggestionsPage.WhereTimeTracker', {
    time,
  });
}

/** The run of a done Log my time that did not log all of it: how the badge says so; else `null`. */
function loggedBadge(suggestion: Suggestion): 'partly' | 'nothing' | 'unknown' | null {
  const done = groupOf(suggestion) === 'done' && suggestion.run?.status === 'done';
  return done && suggestion.logged !== undefined && suggestion.logged !== 'all'
    ? suggestion.logged
    : null;
}

/** The minutes of a planned line in words: 40 min, 1 h 35 min, 2 h. */
function plannedMinutes(minutes: number): string {
  const hours = Math.floor(minutes / 60);
  const rest = minutes % 60;
  if (hours === 0) {
    return t('SuggestionsPage.TimeLog.Min', { count: rest });
  }
  return rest === 0
    ? t('SuggestionsPage.TimeLog.Hours', { count: hours })
    : t('SuggestionsPage.TimeLog.HoursMin', { hours, count: rest });
}

/**
 * The lines Log my time would add, by ticket and day, so that the person who presses it, or its
 * second option, sees what is added. A new card lists what a run would be asked now; a finished
 * one that did not log all of it, what no report says is in the tracker.
 */
function PlannedLines({
  lines,
  group,
}: {
  readonly lines: readonly PlannedLine[];
  readonly group: SuggestionGroup | null;
}): ReactNode {
  return (
    <div data-planned-lines={group ?? undefined}>
      <Text typography="meta" tone="muted">
        {t(group === 'done' ? 'SuggestionsPage.TimeLog.Left' : 'SuggestionsPage.TimeLog.Adds')}
      </Text>
      <ul className={styles.plannedLines}>
        {lines.map((line) => (
          <li key={`${line.ticket}|${line.day}`} data-planned-line>
            {t('SuggestionsPage.TimeLog.Line', {
              ticket: line.ticket,
              day: line.day,
              minutes: plannedMinutes(line.minutes),
            })}
          </li>
        ))}
      </ul>
    </div>
  );
}

/** The option that runs the agent first on a card; `null` when the card has none. */
function runOption(suggestion: Suggestion): string | null {
  return suggestion.choices.find((c) => c.id !== 'dismiss' && c.id !== ADD_ITEM_OPTION)?.id ?? null;
}

/** How long the typed words rest before the preview asks again: it follows the typing. */
const previewRestMs = 300;

/**
 * What the run will use: the folder it works in, and the skills and the preferences the agent
 * lists for the option, the same list its prompt carries. For the words the person is typing it
 * follows them, once they rest: a link in them can change the folder. Nothing is shown while the
 * agent has not answered or cannot.
 */
function RunPreview({
  id,
  option,
  instruction,
}: {
  readonly id: string;
  readonly option: string;
  /** The words typed so far, for the option `instruct`; `undefined` for any other. */
  readonly instruction?: string;
}): ReactNode {
  const [uses, setUses] = useState<SuggestionUses | null>(null);
  const [place, setPlace] = useState<SuggestionPlace | null>(null);
  useEffect(() => {
    let current = true;
    const ask = (): void => {
      void window.constructAgent
        .previewSuggestion(id, option, instruction)
        .then((result) => {
          if (current && result.ok) {
            setUses(result.uses);
            setPlace(result.place);
          }
        })
        .catch(() => undefined);
    };
    // The one that is shown stays until the next answer comes, so typing does not make it blink.
    const timer = window.setTimeout(
      ask,
      instruction === undefined || instruction === '' ? 0 : previewRestMs,
    );
    return () => {
      current = false;
      window.clearTimeout(timer);
    };
  }, [id, option, instruction]);
  if (uses === null) {
    return null;
  }
  return (
    <section
      className={styles.runPreview}
      data-preview={id}
      aria-label={t('SuggestionsPage.Preview.Title')}
    >
      <Text typography="meta" tone="muted">
        {t('SuggestionsPage.Preview.Title')}
      </Text>
      {place !== null && (
        <Text typography="meta" data-preview-folder={place.folder}>
          {t(
            place.generic
              ? 'SuggestionsPage.Preview.FolderGeneric'
              : 'SuggestionsPage.Preview.Folder',
            { folder: place.folder },
          )}
        </Text>
      )}
      <Text typography="meta" render={<strong />}>
        {t('SuggestionsPage.Preview.Skills')}
      </Text>
      {uses.skills.length > 0 ? (
        <ul data-preview-list="skills">
          {uses.skills.map((skill) => (
            <li key={skill}>{skill}</li>
          ))}
        </ul>
      ) : (
        <Text typography="meta" tone="muted">
          {t('SuggestionsPage.Preview.NoSkills')}
        </Text>
      )}
      <Text typography="meta" render={<strong />}>
        {t('SuggestionsPage.Preview.Preferences')}
      </Text>
      {uses.preferences.length > 0 ? (
        <ul data-preview-list="preferences">
          {uses.preferences.map((preference) => (
            <li key={preference}>{preference}</li>
          ))}
        </ul>
      ) : (
        <Text typography="meta" tone="muted">
          {t('SuggestionsPage.Preview.NoPreferences')}
        </Text>
      )}
    </section>
  );
}

/**
 * The one field of a card, with its label above and a line under it: what to change about a
 * finished run, or what to do about a suggestion that offers nothing to run. A card shows one of
 * the two, so they share the words it keeps. Enter sends, Shift+Enter is a new line. `children` are
 * what sits under the line, such as Close.
 */
function WordsField({
  id,
  field,
  label,
  placeholder,
  hint,
  draft,
  onDraft,
  onSend,
  refocus,
  onRefocused,
  children,
}: {
  readonly id: string;
  readonly field: 'reply' | 'instruction';
  readonly label: string;
  readonly placeholder: string;
  readonly hint: string;
  /** Kept by the page, so words the agent refuses come back with their text. */
  readonly draft: string;
  readonly onDraft: (id: string, text: string) => void;
  readonly onSend: (id: string, text: string) => void;
  /**
   * The field takes the keyboard focus when it is there, unless the person has put it on
   * something else: a send hid the field while it ran, and the focus fell to the page.
   */
  readonly refocus: boolean;
  readonly onRefocused: () => void;
  readonly children?: ReactNode;
}): ReactNode {
  const fieldId = `suggestion-${id}-${field}`;
  const box = useRef<HTMLTextAreaElement>(null);
  useEffect(() => {
    if (!refocus) {
      return;
    }
    const held = document.activeElement;
    if (held === null || held === document.body) {
      box.current?.focus();
    }
    onRefocused();
  }, [refocus, onRefocused]);
  const send = (): void => {
    if (draft.trim() !== '') {
      onSend(id, draft.trim());
    }
  };
  const onKeyDown = (event: KeyboardEvent): void => {
    if (event.key === 'Enter' && !event.shiftKey && !event.nativeEvent.isComposing) {
      event.preventDefault();
      send();
    }
  };
  return (
    <div
      className={styles.suggestionWords}
      {...(field === 'reply' ? { 'data-reply': id } : { 'data-instruction': id })}
    >
      <Text typography="label" render={<label htmlFor={fieldId} />}>
        {label}
      </Text>
      <InputGroup>
        <InputGroupTextarea
          id={fieldId}
          ref={box}
          rows={2}
          maxLength={maxWordsText}
          value={draft}
          onChange={(event) => {
            onDraft(id, event.target.value);
          }}
          onKeyDown={onKeyDown}
          placeholder={placeholder}
        />
        <InputGroupAddon align="block-end">
          <Button
            icon={<ArrowUp />}
            aria-label={t('SuggestionsPage.Send')}
            disabled={draft.trim() === ''}
            onClick={send}
          />
        </InputGroupAddon>
      </InputGroup>
      <Text typography="meta" tone="muted">
        {hint}
      </Text>
      {children}
    </div>
  );
}

/** One option of a card: its button, and in a line what it does. */
function OptionItem({
  choice,
  onPick,
}: {
  readonly choice: SuggestionChoice;
  readonly onPick: () => void;
}): ReactNode {
  return (
    <li data-option={choice.id}>
      <Button variant={choice.id === 'dismiss' ? 'outline' : 'secondary'} onClick={onPick}>
        {choice.label}
      </Button>
      <Text typography="meta" tone="muted" render={<span />}>
        {choice.does}
      </Text>
    </li>
  );
}

/**
 * What Construct knows about the work of a card: the task of the tracker, and each fact it has.
 * Nothing is shown for what it does not know.
 */
function Knows({ suggestion }: { readonly suggestion: Suggestion }): ReactNode {
  const { task, facts } = suggestion;
  const folder = suggestion.run?.folder ?? '';
  if (task === null && facts.length === 0 && folder === '') {
    return null;
  }
  const open = (address: string): void => void window.constructAgent.openLink(address);
  return (
    <section
      className={styles.suggestionKnows}
      data-knows={suggestion.id}
      aria-label={t('SuggestionsPage.Knows')}
    >
      <Text typography="meta" tone="muted">
        {t('SuggestionsPage.Knows')}
      </Text>
      <ul>
        {task !== null && (
          <li data-fact="task">
            <Text typography="meta" tone="muted" render={<span />}>
              {t('SuggestionsPage.Task')}
            </Text>{' '}
            {task.link === '' ? (
              task.id
            ) : (
              <Button
                variant="link"
                onClick={() => {
                  open(task.link);
                }}
              >
                {task.id}
              </Button>
            )}
          </li>
        )}
        {folder !== '' && (
          <li data-fact="folder">
            <Text typography="meta" tone="muted" render={<span />}>
              {t('SuggestionsPage.Folder')}
            </Text>{' '}
            {folder}
          </li>
        )}
        {facts.map((fact) => (
          <li key={`${fact.kind}:${fact.name}`} data-fact={fact.kind}>
            <Text typography="meta" tone="muted" render={<span />}>
              {fact.kind}
            </Text>{' '}
            {fact.link === '' ? (
              fact.name
            ) : (
              <Button
                variant="link"
                onClick={() => {
                  open(fact.link);
                }}
              >
                {fact.name}
              </Button>
            )}
          </li>
        ))}
      </ul>
    </section>
  );
}

/** What a run of a done suggestion used: only the skills it names, or a line that it used none. */
function UsedSkills({ suggestion }: { readonly suggestion: Suggestion }): ReactNode {
  const skills = suggestion.run?.skills ?? [];
  return (
    <section
      className={styles.runPreview}
      data-run-skills={suggestion.id}
      aria-label={t('SuggestionsPage.Skills.Used')}
    >
      <Text typography="meta" render={<strong />}>
        {t('SuggestionsPage.Skills.Used')}
      </Text>
      {skills.length > 0 ? (
        <ul data-run-skills-list>
          {skills.map((skill) => (
            <li key={skill}>{skill}</li>
          ))}
        </ul>
      ) : (
        <Text typography="meta" tone="muted" data-run-skills-none>
          {t('SuggestionsPage.Skills.None')}
        </Text>
      )}
    </section>
  );
}

/**
 * The loader of a run that is going on: the kit's spinner, which turns while the run goes and
 * turns slowly when the person asks for less motion. A decoration; the words beside it say what
 * it means. Only a suggestion in the In progress group gets one, and that group is the runs whose
 * status is running.
 */
function RunLoader(): ReactNode {
  return <Spinner aria-hidden="true" role="presentation" data-run-loader />;
}

/**
 * The steps of a run: what the agent said, and one short line for each thing it did, in order. A
 * run that goes on follows its latest step as long as the person has not scrolled up to read.
 */
function RunSteps({
  id,
  entries,
  follow,
}: {
  readonly id: string;
  readonly entries: readonly ProgressEntry[];
  readonly follow: boolean;
}): ReactNode {
  const box = useRef<HTMLOListElement>(null);
  const atEnd = useRef(true);
  useLayoutEffect(() => {
    const node = box.current;
    if (follow && node !== null && atEnd.current) {
      node.scrollTop = node.scrollHeight;
    }
  }, [entries, follow]);
  const onScroll = (): void => {
    const node = box.current;
    if (node !== null) {
      atEnd.current = node.scrollHeight - node.scrollTop - node.clientHeight < 24;
    }
  };
  return (
    <ol
      ref={box}
      id={`suggestion-${id}-steps`}
      className={styles.runSteps}
      aria-label={t('SuggestionsPage.Steps.Title')}
      tabIndex={0}
      onScroll={onScroll}
      data-run-steps={id}
    >
      {entries.map((entry) =>
        entry.kind === 'reply' ? (
          <li key={entry.seq} className={styles.runStepReply} data-step="reply">
            {t('SuggestionsPage.Steps.Reply')}
          </li>
        ) : (
          <li
            key={entry.seq}
            className={entry.kind === 'text' ? styles.runStepText : styles.runStepTool}
            data-step={entry.kind}
          >
            {entry.text}
          </li>
        ),
      )}
    </ol>
  );
}

/**
 * What the opened suggestion shows while its run goes on: the same look as its row, larger, and
 * under it what the agent does, live. An agent that cannot tell its steps leaves the panel as it
 * was, with its one line.
 */
function WorkingNow({
  id,
  progress,
  supported,
}: {
  readonly id: string;
  readonly progress: RunProgress | undefined;
  readonly supported: boolean;
}): ReactNode {
  const entries = progress?.entries ?? [];
  return (
    <section className={styles.suggestionWorking} role="status" data-run-status="running">
      <div className={styles.suggestionWorkingHead}>
        <span className={styles.suggestionWorkingLoader}>
          <RunLoader />
        </span>
        <span className={styles.suggestionWorkingText}>
          <Text typography="label" render={<strong />}>
            {t('SuggestionsPage.Running')}
          </Text>
          <Text typography="meta" tone="muted" render={<span />}>
            {t(supported ? 'SuggestionsPage.Running.HintLive' : 'SuggestionsPage.Running.Hint')}
          </Text>
        </span>
      </div>
      {supported &&
        (entries.length > 0 ? (
          <RunSteps id={id} entries={entries} follow />
        ) : (
          <Text typography="meta" tone="muted" data-run-steps-starting>
            {t('SuggestionsPage.Steps.Starting')}
          </Text>
        ))}
    </section>
  );
}

/** The steps of a run that has ended, kept under a line that opens them. */
function FinishedSteps({
  id,
  entries,
}: {
  readonly id: string;
  readonly entries: readonly ProgressEntry[];
}): ReactNode {
  const [open, setOpen] = useState(false);
  return (
    <section className={styles.runStepsBlock} data-run-steps-block={id}>
      <Button
        variant="link"
        size="sm"
        aria-expanded={open}
        aria-controls={`suggestion-${id}-steps`}
        data-steps-toggle
        onClick={() => {
          setOpen(!open);
        }}
      >
        {open ? <ChevronDown aria-hidden /> : <ChevronRight aria-hidden />}
        {t(open ? 'SuggestionsPage.Steps.Hide' : 'SuggestionsPage.Steps.Show')}
      </Button>
      {open && <RunSteps id={id} entries={entries} follow={false} />}
    </section>
  );
}

/**
 * Continues the run in the Claude desktop app: its own session while Claude Code keeps it, else a
 * new session in its folder with its last message. The main process says whether it can (the app
 * is installed, the agent knows the session); until it says yes nothing is shown.
 */
function ContinueInClaude({
  id,
  status,
}: {
  readonly id: string;
  readonly status: string;
}): ReactNode {
  const [available, setAvailable] = useState<'resume' | 'new' | null>(null);
  const [opening, setOpening] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  useEffect(() => {
    let current = true;
    setAvailable(null);
    setFailure(null);
    void window.constructAgent
      .canContinueSuggestion(id)
      .then((result) => {
        if (current && result.ok) {
          setAvailable(result.available ? result.mode : null);
        }
      })
      .catch(() => undefined);
    return () => {
      current = false;
    };
  }, [id, status]);
  if (available === null) {
    return null;
  }
  const open = (): void => {
    setOpening(true);
    setFailure(null);
    void window.constructAgent
      .continueSuggestion(id)
      .catch(() => ({ ok: false as const, error: 'the app could not ask the agent' }))
      .then((result) => {
        setOpening(false);
        setFailure(result.ok ? null : result.error);
      });
  };
  return (
    <div className={styles.continueClaude} data-continue={id}>
      <Button variant="outline" disabled={opening} onClick={open}>
        {t('SuggestionsPage.Continue')}
      </Button>
      <Text typography="meta" tone="muted" render={<span />}>
        {t(
          available === 'resume'
            ? 'SuggestionsPage.Continue.Hint'
            : 'SuggestionsPage.Continue.HintNew',
        )}
      </Text>
      {failure !== null && (
        <Text typography="meta" role="alert" data-continue-failed>
          {t('SuggestionsPage.Continue.Failed', { reason: failure })}
        </Text>
      )}
    </div>
  );
}

/** The line at the top of In progress: what is going on now, and how many have been finished. */
function ProgressSummary({
  working,
  done,
}: {
  readonly working: number;
  readonly done: number;
}): ReactNode {
  return (
    <p
      className={styles.suggestionSummary}
      data-progress-summary
      aria-label={t('SuggestionsPage.Summary')}
    >
      <span className={working > 0 ? styles.summaryWorking : undefined} data-summary="working">
        {t('SuggestionsPage.Summary.Working', { count: working })}
      </span>
      <span aria-hidden="true">{' · '}</span>
      <span className={styles.summaryDone} data-summary="done">
        <CircleCheck aria-hidden />
        {t('SuggestionsPage.Summary.Done', { count: done })}
      </span>
    </p>
  );
}

/**
 * The bar over the list, on every tab, while a run goes on: whoever opens the section sees that
 * something runs and what it does, without going to In progress. One run shows its title and its
 * latest step, the line its row shows; several show how many, and the latest step of the first
 * that has one. A click opens In progress. On that tab the bar only tells, as there is nowhere
 * else to go.
 */
function RunningBar({
  running,
  steps,
  supported,
  onShow,
}: {
  readonly running: readonly Suggestion[];
  readonly steps: Readonly<Record<string, RunProgress>>;
  /** False when the agent cannot tell the steps (an older one): the bar shows no step. */
  readonly supported: boolean;
  /** `null` on In progress itself. */
  readonly onShow: (() => void) | null;
}): ReactNode {
  const [lead] = running;
  if (lead === undefined) {
    return null;
  }
  const many = running.length > 1;
  const head = many
    ? t('SuggestionsPage.Bar.Many', { count: running.length })
    : t('SuggestionsPage.Bar.One', { what: lead.what });
  // The runs that have a step, in the order of the list: the first one speaks for the others.
  const [ahead] = running.flatMap((s) => {
    const step = latestStep(steps[s.id]);
    return step === null ? [] : [{ what: s.what, step }];
  });
  let latest: string | null = null;
  if (supported) {
    if (ahead === undefined) {
      latest = t('SuggestionsPage.Steps.Starting');
    } else {
      latest = many ? t('SuggestionsPage.Bar.Latest', ahead) : ahead.step;
    }
  }
  const content = (
    <>
      <span className={styles.runningBarLoader}>
        <Spinner aria-hidden="true" role="presentation" data-bar-loader />
      </span>
      <span className={styles.runningBarText}>
        <span className={styles.runningBarHead} data-bar-head title={head}>
          {head}
        </span>
        {latest !== null && (
          <span className={styles.runningBarLatest} data-bar-latest title={latest}>
            {latest}
          </span>
        )}
      </span>
      {onShow !== null && (
        <span className={styles.runningBarShow} data-bar-show>
          <span>{t('SuggestionsPage.Bar.Show')}</span>
          <ChevronRight aria-hidden />
        </span>
      )}
    </>
  );
  return (
    <div className={styles.runningBarHost}>
      {onShow === null ? (
        <div className={styles.runningBar} data-running-bar={many ? 'many' : 'one'}>
          {content}
        </div>
      ) : (
        <button
          type="button"
          className={`${styles.runningBar} ${styles.runningBarButton}`}
          data-running-bar={many ? 'many' : 'one'}
          onClick={onShow}
        >
          {content}
        </button>
      )}
    </div>
  );
}

/** Everything a suggestion holds, on a page of its own with a way back to the list. */
function SuggestionDetail({
  suggestion,
  failure,
  settleFailure,
  onBack,
  onDismiss,
  onClose,
  onChoose,
  draft,
  onDraft,
  refocus,
  onRefocused,
  onReply,
  onInstruct,
  onOpenThing,
  progress,
  stepsSupported,
}: {
  readonly suggestion: Suggestion;
  readonly progress: RunProgress | undefined;
  readonly stepsSupported: boolean;
  readonly draft: string;
  readonly onDraft: (id: string, text: string) => void;
  /** The field of the card is to take the keyboard focus, once it is there. */
  readonly refocus: boolean;
  readonly onRefocused: () => void;
  readonly onInstruct: (id: string, text: string) => void;
  readonly failure: string | null;
  readonly settleFailure: string | null;
  readonly onBack: () => void;
  readonly onDismiss: (id: string) => void;
  readonly onClose: (id: string) => void;
  readonly onChoose: (id: string, option: string) => void;
  readonly onReply: (id: string, text: string) => void;
  readonly onOpenThing: (id: string) => void;
}): ReactNode {
  const { choices } = suggestion;
  const group = groupOf(suggestion);
  const next = followUp(suggestion);
  return (
    <article
      className={styles.suggestionDetail}
      data-suggestion={suggestion.id}
      data-group={group ?? undefined}
    >
      <BackHeader
        id="suggestions-back"
        title={suggestion.what}
        description={
          suggestion.source === TIME_TRACKER_SOURCE
            ? t('SuggestionsPage.FromTimeTracker')
            : suggestion.kind === 'idea'
              ? t('SuggestionsPage.Idea')
              : t('SuggestionsPage.From', { name: suggestion.from })
        }
        onBack={onBack}
      />
      {group === 'running' && (
        <WorkingNow id={suggestion.id} progress={progress} supported={stepsSupported} />
      )}
      {suggestion.line !== '' && <p className={styles.cardSummary}>{suggestion.line}</p>}
      {(suggestion.pending?.length ?? 0) > 0 &&
        (group === 'new' || (group === 'done' && suggestion.logged !== 'all')) && (
          <PlannedLines lines={suggestion.pending ?? []} group={group} />
        )}
      <Text typography="meta" tone="muted">
        {whereText(suggestion, true)}
      </Text>
      {suggestion.quote !== '' && (
        <blockquote className={styles.suggestionQuote}>{suggestion.quote}</blockquote>
      )}
      {suggestion.links.length > 0 && (
        <div className={styles.suggestionLinks}>
          <Text typography="meta" tone="muted" render={<span />}>
            {t('SuggestionsPage.Linked')}
          </Text>
          {suggestion.links.map((link) => (
            <Button
              key={link.id}
              variant="link"
              onClick={() => {
                onOpenThing(link.id);
              }}
            >
              {link.name}
            </Button>
          ))}
        </div>
      )}
      <Knows suggestion={suggestion} />
      {group !== 'running' && (progress?.entries.length ?? 0) > 0 && (
        <FinishedSteps id={suggestion.id} entries={progress?.entries ?? []} />
      )}
      {group === 'new' && suggestion.run?.status === 'failed' && (
        <Text typography="meta" tone="muted">
          {t('SuggestionsPage.RunFailed', { reason: suggestion.run.message })}
        </Text>
      )}
      {loggedBadge(suggestion) !== null && (
        <div data-detail-logged={suggestion.logged}>
          <Badge variant="warning" dot>
            {t(`SuggestionsPage.Row.Logged.${loggedBadge(suggestion) ?? 'unknown'}`)}
          </Badge>
        </div>
      )}
      {suggestion.run?.status === 'done' && suggestion.run.message !== '' && (
        <div
          className={styles.finalMessage}
          id={`suggestion-${suggestion.id}-final`}
          role="region"
          aria-label={t('SuggestionsPage.FinalMessage')}
        >
          <Markdown
            text={suggestion.run.message}
            onOpenLink={(address) => void window.constructAgent.openLink(address)}
            imageLabel={t('Markdown.Image')}
          />
        </div>
      )}
      {group === 'done' && suggestion.run?.status === 'done' && (
        <UsedSkills suggestion={suggestion} />
      )}
      {next !== null && (
        <ul className={styles.suggestionOptions} aria-label={t('SuggestionsPage.Next')}>
          <OptionItem
            choice={next}
            onPick={() => {
              onChoose(suggestion.id, next.id);
            }}
          />
        </ul>
      )}
      {next !== null && <RunPreview id={suggestion.id} option={next.id} />}
      {canReply(suggestion) && (
        <WordsField
          id={suggestion.id}
          field="reply"
          label={t('SuggestionsPage.ReplyLabel')}
          placeholder={t('SuggestionsPage.ReplyPlaceholder')}
          hint={t(
            suggestion.run?.status === 'failed'
              ? 'SuggestionsPage.ReplyHint.Failed'
              : 'SuggestionsPage.ReplyHint',
          )}
          draft={draft}
          onDraft={onDraft}
          onSend={onReply}
          refocus={refocus}
          onRefocused={onRefocused}
        >
          <div className={styles.suggestionWordsActions}>
            {canClose(suggestion) && (
              <Button
                variant="outline"
                id={`suggestion-${suggestion.id}-close`}
                onClick={() => {
                  onClose(suggestion.id);
                }}
              >
                {t('SuggestionsPage.Close')}
              </Button>
            )}
            <ContinueInClaude id={suggestion.id} status={suggestion.run?.status ?? ''} />
          </div>
        </WordsField>
      )}
      {!canReply(suggestion) && group !== 'running' && hasSession(suggestion) && (
        <ContinueInClaude id={suggestion.id} status={suggestion.run?.status ?? ''} />
      )}
      {settleFailure !== null && (
        <Alert variant="destructive" role="alert">
          {t('SuggestionsPage.SettleFailed', { reason: settleFailure })}
        </Alert>
      )}
      {canInstruct(suggestion) && (
        <WordsField
          id={suggestion.id}
          field="instruction"
          label={t('SuggestionsPage.Instruct')}
          placeholder={t('SuggestionsPage.InstructPlaceholder')}
          hint={t('SuggestionsPage.Instruct.Hint')}
          draft={draft}
          onDraft={onDraft}
          onSend={onInstruct}
          refocus={refocus}
          onRefocused={onRefocused}
        >
          <RunPreview id={suggestion.id} option={INSTRUCT_OPTION} instruction={draft.trim()} />
        </WordsField>
      )}
      {group === 'new' && choices.length > 0 && (
        <ul className={styles.suggestionOptions} aria-label={t('SuggestionsPage.Options')}>
          {choices.map((choice) => (
            <OptionItem
              key={choice.id}
              choice={choice}
              onPick={() => {
                if (choice.id === 'dismiss') {
                  onDismiss(suggestion.id);
                } else {
                  onChoose(suggestion.id, choice.id);
                }
              }}
            />
          ))}
        </ul>
      )}
      {group === 'new' && runOption(suggestion) !== null && (
        <RunPreview id={suggestion.id} option={runOption(suggestion) ?? ''} />
      )}
      {failure !== null && (
        <Alert variant="destructive" role="alert">
          {t('SuggestionsPage.DismissFailed', { reason: failure })}
        </Alert>
      )}
    </article>
  );
}

/**
 * One suggestion as one row, the same for every suggestion: the title in full, where it was seen
 * under it, and the actions by name, each as long as its label. A click on the row opens the
 * suggestion; a click on an action does only the action. A wide list puts the actions at the end
 * of the row, a narrow one under the text.
 */
function SuggestionRow({
  suggestion,
  latest,
  failure,
  settleFailure,
  onOpen,
  onDismiss,
  onChoose,
}: {
  readonly suggestion: Suggestion;
  /** The latest thing its run did, for a row that is running; `null` when it is not known. */
  readonly latest: string | null;
  readonly failure: string | null;
  readonly settleFailure: string | null;
  readonly onOpen: (id: string) => void;
  readonly onDismiss: (id: string) => void;
  readonly onChoose: (id: string, option: string) => void;
}): ReactNode {
  const group = groupOf(suggestion);
  const next = followUp(suggestion);
  // A new one offers its options; a done one, the step that follows; a running one, only its status
  // and its loader.
  const actions = group === 'new' ? suggestion.choices : next === null ? [] : [next];
  const problem = failure !== null || settleFailure !== null;
  const running = group === 'running';
  const logged = loggedBadge(suggestion);
  return (
    <li
      className={styles.suggestionRow}
      data-suggestion={suggestion.id}
      data-group={group ?? undefined}
    >
      <button
        type="button"
        className={styles.suggestionRowMain}
        data-suggestion-open={suggestion.id}
        onClick={() => {
          onOpen(suggestion.id);
        }}
      >
        {running ? (
          <span className={styles.suggestionRowLoader} data-row-loader>
            <RunLoader />
          </span>
        ) : (
          <ChevronRight aria-hidden />
        )}
        <span className={styles.suggestionRowText}>
          <span className={styles.suggestionRowTitle} data-row-title>
            {suggestion.what}
          </span>
          {running && latest !== null && (
            <span className={styles.suggestionRowLatest} data-row-latest title={latest}>
              {latest}
            </span>
          )}
          <span className={styles.suggestionRowWhere}>{whereText(suggestion, false)}</span>
        </span>
      </button>
      {(running || problem || logged !== null || actions.length > 0) && (
        <div className={styles.suggestionRowEnd}>
          {running && (
            <Badge variant="info" className={styles.suggestionRowStatus} data-row-status>
              {t('SuggestionsPage.Row.Running')}
            </Badge>
          )}
          {problem && (
            <Badge variant="warning" dot data-row-problem>
              {t('SuggestionsPage.Row.Problem')}
            </Badge>
          )}
          {logged !== null && (
            <Badge variant="warning" dot data-row-logged={logged}>
              {t(`SuggestionsPage.Row.Logged.${logged}`)}
            </Badge>
          )}
          {actions.length > 0 && (
            <ul className={styles.suggestionRowActions} aria-label={t('SuggestionsPage.Options')}>
              {actions.map((choice) => (
                <li
                  key={choice.id}
                  data-option={choice.id}
                  className={
                    choice.id === LOG_CHECKED_OPTION ? styles.suggestionRowOption : undefined
                  }
                >
                  <Button
                    size="sm"
                    variant={choice.id === 'dismiss' ? 'outline' : 'secondary'}
                    onClick={() => {
                      if (choice.id === 'dismiss') {
                        onDismiss(suggestion.id);
                      } else {
                        onChoose(suggestion.id, choice.id);
                      }
                    }}
                  >
                    {choice.label}
                  </Button>
                  {choice.id === LOG_CHECKED_OPTION && (
                    <Text
                      typography="meta"
                      tone="muted"
                      render={<span />}
                      className={styles.suggestionRowDoes}
                      data-option-does
                    >
                      {choice.does}
                    </Text>
                  )}
                </li>
              ))}
            </ul>
          )}
        </div>
      )}
    </li>
  );
}

/** What scrolls the page: the nearest ancestor that has more to show than it holds, else the window. */
function scroller(from: HTMLElement | null): HTMLElement | null {
  for (let node = from?.parentElement ?? null; node !== null; node = node.parentElement) {
    if (
      /(auto|scroll)/.test(getComputedStyle(node).overflowY) &&
      node.scrollHeight > node.clientHeight
    ) {
      return node;
    }
  }
  return document.scrollingElement as HTMLElement | null;
}

/** What Construct found to do about the person's requests and ideas: new ones first. */
export function SuggestionsPage({
  state,
  onDismiss,
  onClose,
  onChoose,
  onReply,
  onInstruct,
  drafts,
  onDraft,
  onOpenThing,
}: {
  readonly state: SuggestionsState;
  readonly onDismiss: (id: string) => void;
  readonly onClose: (id: string) => void;
  readonly onChoose: (id: string, option: string) => void;
  readonly onReply: (id: string, text: string) => Promise<boolean>;
  /** Answers true when the run of the words ended well. */
  readonly onInstruct: (id: string, text: string) => Promise<boolean>;
  /** The words typed in the card fields, kept by the app so they survive leaving the page. */
  readonly drafts: Readonly<Record<string, string>>;
  readonly onDraft: (id: string, text: string) => void;
  readonly onOpenThing: (id: string) => void;
}): ReactNode {
  // The card whose field is to have the keyboard focus again: its words were refused or its run
  // failed, and the field comes back without the focus the Send had.
  const [refocus, setRefocus] = useState<string | null>(null);
  const [tab, setTab] = useState<SuggestionGroup>('new');
  const [openId, setOpenId] = useState<string | null>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const place = useRef<number | null>(null);
  const keeping =
    (send: (id: string, text: string) => Promise<boolean>) =>
    (id: string, text: string): void => {
      void send(id, text).then((taken) => {
        if (!taken) {
          setRefocus(id);
        }
      });
    };
  const reply = keeping(onReply);
  const instruct = keeping(onInstruct);
  const groups = groupSuggestions(state.kind === 'ready' ? state.suggestions : []);
  const opened =
    state.kind === 'ready' && openId !== null
      ? (state.suggestions.find((s) => s.id === openId && groupOf(s) !== null) ?? null)
      : null;
  const shown = groups.find((g) => g.group === tab)?.items ?? [];
  const total = groups.reduce((sum, g) => sum + g.items.length, 0);
  const runningNow = groups.find((g) => g.group === 'running')?.items ?? [];
  const working = runningNow.length;
  const finished = groups.find((g) => g.group === 'done')?.items.length ?? 0;
  const listShown = state.kind === 'ready' && opened === null;
  // What the runs on the page have done, asked about while the page is open and they go on: the
  // bar over the list shows it on every tab, not only the rows of In progress.
  const openedRunning = opened !== null && groupOf(opened) === 'running';
  const goingIds =
    opened !== null
      ? openedRunning
        ? [opened.id]
        : []
      : listShown
        ? runningNow.map((s) => s.id)
        : [];
  const feed = useRunProgress(
    goingIds,
    opened === null ? null : { id: opened.id, running: openedRunning },
  );
  // Back to the list puts it where the person left it.
  useLayoutEffect(() => {
    if (listShown && place.current !== null) {
      const frame = scroller(listRef.current);
      if (frame !== null) {
        frame.scrollTop = place.current;
      }
      place.current = null;
    }
  }, [listShown]);
  const open = (id: string): void => {
    place.current = scroller(listRef.current)?.scrollTop ?? null;
    setRefocus(null);
    setOpenId(id);
  };
  const back = (): void => {
    setRefocus(null);
    setOpenId(null);
  };
  if (opened !== null) {
    const openedGroup = groupOf(opened) ?? tab;
    return (
      <SuggestionDetail
        key={opened.id}
        suggestion={opened}
        failure={
          state.kind === 'ready' && state.dismissFailed?.id === opened.id
            ? state.dismissFailed.reason
            : null
        }
        settleFailure={
          state.kind === 'ready' && state.settleFailed?.id === opened.id
            ? state.settleFailed.reason
            : null
        }
        onBack={() => {
          setTab(openedGroup);
          back();
        }}
        onDismiss={onDismiss}
        onClose={onClose}
        onChoose={onChoose}
        draft={drafts[opened.id] ?? ''}
        onDraft={onDraft}
        refocus={refocus === opened.id}
        onRefocused={() => {
          setRefocus(null);
        }}
        onReply={reply}
        onInstruct={instruct}
        onOpenThing={onOpenThing}
        progress={feed.steps[opened.id]}
        stepsSupported={feed.supported}
      />
    );
  }
  return (
    <>
      <Heading typography="display" render={<h1 />}>
        {t('SuggestionsPage.Title')}
      </Heading>
      {state.kind === 'failed' && (
        <Alert id="suggestions-failed" variant="destructive">
          {t('SuggestionsPage.Unavailable', { reason: state.reason })}
        </Alert>
      )}
      {state.kind === 'absent' && (
        <Alert id="suggestions-absent" variant="destructive">
          {t('SuggestionsPage.Unavailable.Agent')}
        </Alert>
      )}
      <DelayedLoader
        waiting={state.kind === 'reading'}
        id="suggestions-reading"
        label={t('SuggestionsPage.Reading')}
      >
        {state.kind === 'ready' && (
          <div ref={listRef}>
            <RunningBar
              running={runningNow}
              steps={feed.steps}
              supported={feed.supported}
              onShow={
                tab === 'running'
                  ? null
                  : () => {
                      setTab('running');
                    }
              }
            />
            <Tabs
              value={tab}
              onValueChange={(value) => {
                setTab(value as SuggestionGroup);
              }}
            >
              <TabsList size="sm" aria-label={t('SuggestionsPage.Tabs')}>
                {groups.map((group) => (
                  <TabsTrigger key={group.group} value={group.group} data-tab={group.group}>
                    {t(`SuggestionsPage.Group.${group.group}`)}
                    <Badge
                      size="xs"
                      variant={group.group === tab ? 'info' : 'ghost'}
                      data-tab-count={group.group}
                    >
                      {group.items.length}
                    </Badge>
                  </TabsTrigger>
                ))}
              </TabsList>
            </Tabs>
            {tab === 'running' && working + finished > 0 && (
              <ProgressSummary working={working} done={finished} />
            )}
            {shown.length === 0 ? (
              <Empty id="suggestions-empty" className={styles.suggestionEmpty} data-tab-empty={tab}>
                <EmptyHeader>
                  <EmptyTitle>
                    {t(
                      total === 0 ? 'SuggestionsPage.Empty.Title' : `SuggestionsPage.Empty.${tab}`,
                    )}
                  </EmptyTitle>
                  {total === 0 && (
                    <EmptyDescription>{t('SuggestionsPage.Empty.Description')}</EmptyDescription>
                  )}
                </EmptyHeader>
              </Empty>
            ) : (
              <div id="suggestions-list" className={styles.suggestionGroups} data-group={tab}>
                {ageGroups(shown, new Date()).map(({ age, items }) => (
                  <section
                    key={age}
                    className={styles.suggestionGroup}
                    data-age={age}
                    aria-labelledby={`suggestions-age-${age}`}
                  >
                    <h2 id={`suggestions-age-${age}`} className={styles.suggestionGroupTitle}>
                      {t(`SuggestionsPage.Age.${age}`)}
                      <span className={styles.suggestionGroupCount}>{items.length}</span>
                    </h2>
                    <ul className={styles.suggestionList}>
                      {items.map((suggestion) => (
                        <SuggestionRow
                          key={suggestion.id}
                          suggestion={suggestion}
                          latest={
                            feed.supported
                              ? (latestStep(feed.steps[suggestion.id]) ??
                                t('SuggestionsPage.Steps.Starting'))
                              : null
                          }
                          failure={
                            state.dismissFailed?.id === suggestion.id
                              ? state.dismissFailed.reason
                              : null
                          }
                          settleFailure={
                            state.settleFailed?.id === suggestion.id
                              ? state.settleFailed.reason
                              : null
                          }
                          onOpen={open}
                          onDismiss={onDismiss}
                          onChoose={onChoose}
                        />
                      ))}
                    </ul>
                  </section>
                ))}
              </div>
            )}
          </div>
        )}
      </DelayedLoader>
    </>
  );
}
