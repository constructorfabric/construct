import {
  Alert,
  Badge,
  Button,
  Card,
  CardContent,
  CardHeader,
  CardTitle,
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyTitle,
  Heading,
  InputGroup,
  InputGroupAddon,
  InputGroupTextarea,
  Text,
} from '@gears-frontx/ui-kit';
import { ArrowUp } from 'lucide-react';
import { useEffect, useState } from 'react';
import type { KeyboardEvent, ReactNode } from 'react';
import {
  ADD_ITEM_OPTION,
  canReply,
  followUp,
  groupOf,
  groupSuggestions,
  maxReplyText,
} from '../suggestions-protocol';
import type {
  Suggestion,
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
        aria-label={t('SuggestionsPage.Reply')}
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

function SuggestionCard({
  suggestion,
  failure,
  settleFailure,
  onDismiss,
  onClose,
  onChoose,
  draft,
  onDraft,
  onReply,
  onOpenThing,
}: {
  readonly suggestion: Suggestion;
  readonly draft: string;
  readonly onDraft: (id: string, text: string) => void;
  readonly failure: string | null;
  readonly settleFailure: string | null;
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
    <Card className={styles.suggestionCard} data-suggestion={suggestion.id} data-group={group}>
      <CardHeader>
        <CardTitle render={<h3 />}>{suggestion.what}</CardTitle>
        <Text typography="meta" tone="muted">
          {suggestion.kind === 'idea'
            ? t('SuggestionsPage.Idea')
            : t('SuggestionsPage.From', { name: suggestion.from })}
        </Text>
      </CardHeader>
      <CardContent>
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
        {group === 'running' && (
          <Text typography="meta" tone="muted">
            {t('SuggestionsPage.Running')}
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
          <div className={styles.suggestionReply}>
            <ReplyField id={suggestion.id} draft={draft} onDraft={onDraft} onReply={onReply} />
            <Button
              variant="outline"
              id={`suggestion-${suggestion.id}-close`}
              onClick={() => {
                onClose(suggestion.id);
              }}
            >
              {t('SuggestionsPage.Close')}
            </Button>
          </div>
        )}
        {settleFailure !== null && (
          <Alert variant="destructive" role="alert">
            {t('SuggestionsPage.SettleFailed', { reason: settleFailure })}
          </Alert>
        )}
        {group === 'new' && suggestion.run?.status === 'failed' && (
          <Text typography="meta" tone="muted">
            {t('SuggestionsPage.RunFailed', { reason: suggestion.run.message })}
          </Text>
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
      </CardContent>
    </Card>
  );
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
  const groups = state.kind === 'ready' ? groupSuggestions(state.suggestions) : [];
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
        {state.kind === 'ready' && groups.length === 0 && (
          <Empty id="suggestions-empty">
            <EmptyHeader>
              <EmptyTitle>{t('SuggestionsPage.Empty.Title')}</EmptyTitle>
              <EmptyDescription>{t('SuggestionsPage.Empty.Description')}</EmptyDescription>
            </EmptyHeader>
          </Empty>
        )}
        {state.kind === 'ready' &&
          groups.map((group) => (
            <section
              key={group.group}
              className={styles.suggestionGroup}
              aria-labelledby={`suggestions-${group.group}`}
              data-group={group.group}
            >
              <Heading typography="heading-2" render={<h2 id={`suggestions-${group.group}`} />}>
                {t(`SuggestionsPage.Group.${group.group}`)}{' '}
                <Badge variant="secondary">{group.items.length}</Badge>
              </Heading>
              {group.items.map((suggestion) => (
                <SuggestionCard
                  key={suggestion.id}
                  suggestion={suggestion}
                  failure={
                    state.dismissFailed?.id === suggestion.id ? state.dismissFailed.reason : null
                  }
                  settleFailure={
                    state.settleFailed?.id === suggestion.id ? state.settleFailed.reason : null
                  }
                  onDismiss={onDismiss}
                  onClose={onClose}
                  onChoose={onChoose}
                  draft={drafts[suggestion.id] ?? ''}
                  onDraft={setDraft}
                  onReply={reply}
                  onOpenThing={onOpenThing}
                />
              ))}
            </section>
          ))}
      </DelayedLoader>
    </>
  );
}
