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
  Text,
} from '@gears-frontx/ui-kit';
import type { ReactNode } from 'react';
import { groupOf, groupSuggestions } from '../suggestions-protocol';
import type { Suggestion } from '../suggestions-protocol';
import { t } from '../translation';
import styles from './app.module.css';
import { DelayedLoader } from './components/DelayedLoader';
import { connectorName } from './connector-name';
import { agoText } from './memory-model';
import type { SuggestionsState } from './useSuggestions';

function whenText(time: string): string {
  const at = new Date(time);
  return Number.isNaN(at.getTime()) ? time : agoText(at, new Date());
}

function SuggestionCard({
  suggestion,
  failure,
  onDismiss,
  onOpenThing,
}: {
  readonly suggestion: Suggestion;
  readonly failure: string | null;
  readonly onDismiss: (id: string) => void;
  readonly onOpenThing: (id: string) => void;
}): ReactNode {
  const { choices } = suggestion;
  const group = groupOf(suggestion);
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
        {group === 'running' && (
          <Text typography="meta" tone="muted">
            {t('SuggestionsPage.Running')}
          </Text>
        )}
        {group === 'new' && suggestion.run?.status === 'failed' && (
          <Text typography="meta" tone="muted">
            {t('SuggestionsPage.RunFailed', { reason: suggestion.run.message })}
          </Text>
        )}
        {group === 'new' && choices.length > 0 && (
          <ul className={styles.suggestionOptions} aria-label={t('SuggestionsPage.Options')}>
            {choices.map((choice) => {
              // The agent has no command yet that starts the run of an option from the app, so
              // only Dismiss can be chosen.
              const available = choice.id === 'dismiss';
              return (
                <li key={choice.id} data-option={choice.id}>
                  <Button
                    variant={available ? 'outline' : 'secondary'}
                    disabled={!available}
                    title={available ? undefined : t('SuggestionsPage.Soon')}
                    onClick={
                      available
                        ? () => {
                            onDismiss(suggestion.id);
                          }
                        : undefined
                    }
                  >
                    {choice.label}
                  </Button>
                  <Text typography="meta" tone="muted" render={<span />}>
                    {choice.does}
                  </Text>
                </li>
              );
            })}
          </ul>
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
  onOpenThing,
}: {
  readonly state: SuggestionsState;
  readonly onDismiss: (id: string) => void;
  readonly onOpenThing: (id: string) => void;
}): ReactNode {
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
                  onDismiss={onDismiss}
                  onOpenThing={onOpenThing}
                />
              ))}
            </section>
          ))}
      </DelayedLoader>
    </>
  );
}
