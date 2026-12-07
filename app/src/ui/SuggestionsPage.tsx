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
import { ArrowLeft, ArrowUp, ChevronDown, ChevronRight, CircleCheck } from 'lucide-react';
import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import type { KeyboardEvent, ReactNode } from 'react';
import {
  ADD_ITEM_OPTION,
  canClose,
  canReply,
  followUp,
  groupOf,
  groupSuggestions,
  hasSession,
  latestStep,
  maxReplyText,
} from '../suggestions-protocol';
import type {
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

/** The option that runs the agent first on a card; `null` when the card has none. */
function runOption(suggestion: Suggestion): string | null {
  return suggestion.choices.find((c) => c.id !== 'dismiss' && c.id !== ADD_ITEM_OPTION)?.id ?? null;
}

/**
 * What the run will use: the skills and the preferences the agent lists for the option, the same
 * list its prompt carries. Nothing is shown while the agent has not answered or cannot.
 */
function RunPreview({ id, option }: { readonly id: string; readonly option: string }): ReactNode {
  const [uses, setUses] = useState<SuggestionUses | null>(null);
  const [place, setPlace] = useState<SuggestionPlace | null>(null);
  useEffect(() => {
    let current = true;
    void window.constructAgent
      .previewSuggestion(id, option)
      .then((result) => {
        if (current && result.ok) {
          setUses(result.uses);
          setPlace(result.place);
        }
      })
      .catch(() => undefined);
    return () => {
      current = false;
    };
  }, [id, option]);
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

/** The one field of a finished suggestion: Enter sends, Shift+Enter is a new line. */
function ReplyField({
  id,
  draft,
  onDraft,
  onReply,
}: {
  readonly id: string;
  /** Kept by the page, so a reply the agent refuses comes back with its text. */
  readonly draft: string;
  readonly onDraft: (id: string, text: string) => void;
  readonly onReply: (id: string, text: string) => void;
}): ReactNode {
  const send = (): void => {
    if (draft.trim() !== '') {
      onReply(id, draft.trim());
    }
  };
  const onKeyDown = (event: KeyboardEvent): void => {
    if (event.key === 'Enter' && !event.shiftKey && !event.nativeEvent.isComposing) {
      event.preventDefault();
      send();
    }
  };
  return (
    <InputGroup>
      <InputGroupTextarea
        id={`suggestion-${id}-reply`}
        rows={2}
        maxLength={maxReplyText}
        value={draft}
        onChange={(event) => {
          onDraft(id, event.target.value);
        }}
        onKeyDown={onKeyDown}
        placeholder={t('SuggestionsPage.ReplyPlaceholder')}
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

/** Everything a suggestion holds, on a page of its own with a way back to the list. */
function SuggestionDetail({
  suggestion,
  backLabel,
  failure,
  settleFailure,
  onBack,
  onDismiss,
  onClose,
  onChoose,
  draft,
  onDraft,
  onReply,
  onOpenThing,
  progress,
  stepsSupported,
}: {
  readonly suggestion: Suggestion;
  readonly backLabel: string;
  readonly progress: RunProgress | undefined;
  readonly stepsSupported: boolean;
  readonly draft: string;
  readonly onDraft: (id: string, text: string) => void;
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
      <Button
        id="suggestions-back"
        variant="link"
        size="sm"
        onClick={onBack}
        className={styles.backLink}
      >
        <ArrowLeft aria-hidden />
        {backLabel}
      </Button>
      <header className={styles.suggestionDetailHeader}>
        <Heading typography="heading-1" render={<h2 />}>
          {suggestion.what}
        </Heading>
        <Text typography="meta" tone="muted">
          {suggestion.kind === 'idea'
            ? t('SuggestionsPage.Idea')
            : t('SuggestionsPage.From', { name: suggestion.from })}
        </Text>
      </header>
      {group === 'running' && (
        <WorkingNow id={suggestion.id} progress={progress} supported={stepsSupported} />
      )}
      {suggestion.line !== '' && <p className={styles.cardSummary}>{suggestion.line}</p>}
      <Text typography="meta" tone="muted">
        {t('SuggestionsPage.Where', {
          source: connectorName(suggestion.source),
          time: whenText(suggestion.time),
        })}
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
        <div className={styles.suggestionReply} data-reply={suggestion.id}>
          <Text typography="label" render={<label htmlFor={`suggestion-${suggestion.id}-reply`} />}>
            {t('SuggestionsPage.ReplyLabel')}
          </Text>
          <ReplyField id={suggestion.id} draft={draft} onDraft={onDraft} onReply={onReply} />
          <Text typography="meta" tone="muted">
            {t(
              suggestion.run?.status === 'failed'
                ? 'SuggestionsPage.ReplyHint.Failed'
                : 'SuggestionsPage.ReplyHint',
            )}
          </Text>
          <div className={styles.suggestionReplyActions}>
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
        </div>
      )}
      {!canReply(suggestion) && group !== 'running' && hasSession(suggestion) && (
        <ContinueInClaude id={suggestion.id} status={suggestion.run?.status ?? ''} />
      )}
      {settleFailure !== null && (
        <Alert variant="destructive" role="alert">
          {t('SuggestionsPage.SettleFailed', { reason: settleFailure })}
        </Alert>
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
          <span className={styles.suggestionRowWhere}>
            {t('SuggestionsPage.Where', {
              source: connectorName(suggestion.source),
              time: whenText(suggestion.time),
            })}
          </span>
        </span>
      </button>
      {(running || problem || actions.length > 0) && (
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
          {actions.length > 0 && (
            <ul className={styles.suggestionRowActions} aria-label={t('SuggestionsPage.Options')}>
              {actions.map((choice) => (
                <li key={choice.id} data-option={choice.id}>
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
  onOpenThing,
}: {
  readonly state: SuggestionsState;
  readonly onDismiss: (id: string) => void;
  readonly onClose: (id: string) => void;
  readonly onChoose: (id: string, option: string) => void;
  readonly onReply: (id: string, text: string) => Promise<boolean>;
  readonly onOpenThing: (id: string) => void;
}): ReactNode {
  const [drafts, setDrafts] = useState<Readonly<Record<string, string>>>({});
  const [tab, setTab] = useState<SuggestionGroup>('new');
  const [openId, setOpenId] = useState<string | null>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const place = useRef<number | null>(null);
  const setDraft = (id: string, text: string): void => {
    setDrafts((current) => ({ ...current, [id]: text }));
  };
  // The text stays until the agent has taken the reply, so a refused one can be sent again.
  const reply = (id: string, text: string): void => {
    void onReply(id, text).then((taken) => {
      if (taken) {
        setDraft(id, '');
      }
    });
  };
  const groups = groupSuggestions(state.kind === 'ready' ? state.suggestions : []);
  const opened =
    state.kind === 'ready' && openId !== null
      ? (state.suggestions.find((s) => s.id === openId && groupOf(s) !== null) ?? null)
      : null;
  const shown = groups.find((g) => g.group === tab)?.items ?? [];
  const total = groups.reduce((sum, g) => sum + g.items.length, 0);
  const working = groups.find((g) => g.group === 'running')?.items.length ?? 0;
  const finished = groups.find((g) => g.group === 'done')?.items.length ?? 0;
  const listShown = state.kind === 'ready' && opened === null;
  // What the runs on the page have done, asked about while the page is open and they go on.
  const openedRunning = opened !== null && groupOf(opened) === 'running';
  const goingIds =
    opened !== null
      ? openedRunning
        ? [opened.id]
        : []
      : listShown && tab === 'running'
        ? (groups.find((g) => g.group === 'running')?.items.map((s) => s.id) ?? [])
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
    setOpenId(id);
  };
  const back = (): void => {
    setOpenId(null);
  };
  if (opened !== null) {
    const openedGroup = groupOf(opened) ?? tab;
    return (
      <SuggestionDetail
        key={opened.id}
        suggestion={opened}
        backLabel={t('SuggestionsPage.Back', { tab: t(`SuggestionsPage.Group.${openedGroup}`) })}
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
        onDraft={setDraft}
        onReply={reply}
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
