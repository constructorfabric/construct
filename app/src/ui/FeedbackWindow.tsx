import { Alert, Button, Heading, InputGroup, InputGroupTextarea, Text } from '@gears-frontx/ui-kit';
import { ThumbsDown, ThumbsUp } from 'lucide-react';
import { useState } from 'react';
import type { ReactNode } from 'react';
import { t } from '../translation';
import styles from './app.module.css';
import { ButtonRow } from './components/ButtonRow';

type Outcome =
  | { readonly kind: 'editing' | 'sending' | 'sent' }
  | { readonly kind: 'failed'; readonly error: string };

/** The window the Send Feedback item opens: a text, a like or a dislike, and Send. */
export function FeedbackWindow(): ReactNode {
  const [text, setText] = useState('');
  const [liked, setLiked] = useState<boolean | null>(null);
  const [outcome, setOutcome] = useState<Outcome>({ kind: 'editing' });
  const locked = outcome.kind === 'sending' || outcome.kind === 'sent';

  const send = (): void => {
    setOutcome({ kind: 'sending' });
    void window.constructAgent.sendFeedback({ text, liked }).then((result) => {
      setOutcome(result.ok ? { kind: 'sent' } : { kind: 'failed', error: result.error });
    });
  };
  const choose = (value: boolean): void => {
    setLiked((current) => (current === value ? null : value));
  };

  return (
    <main className={styles.feedback}>
      <Heading typography="display" render={<h1 />}>
        {t('Feedback.Title')}
      </Heading>
      <Text>{t('Feedback.Description')}</Text>
      <InputGroup>
        <InputGroupTextarea
          rows={5}
          autoFocus
          value={text}
          disabled={locked}
          placeholder={t('Feedback.Placeholder')}
          aria-label={t('Feedback.Label')}
          onChange={(event) => {
            setText(event.target.value);
          }}
        />
      </InputGroup>
      <div role="group" aria-label={t('Feedback.Rating')} className={styles.feedbackRating}>
        <Button
          variant={liked === true ? 'default' : 'outline'}
          aria-pressed={liked === true}
          disabled={locked}
          onClick={() => {
            choose(true);
          }}
        >
          <ThumbsUp aria-hidden="true" />
          {t('Feedback.Like')}
        </Button>
        <Button
          variant={liked === false ? 'default' : 'outline'}
          aria-pressed={liked === false}
          disabled={locked}
          onClick={() => {
            choose(false);
          }}
        >
          <ThumbsDown aria-hidden="true" />
          {t('Feedback.Dislike')}
        </Button>
      </div>
      {outcome.kind === 'sent' && <Alert role="status">{t('Feedback.Sent')}</Alert>}
      {outcome.kind === 'failed' && (
        <Alert variant="destructive" role="alert">
          {t('Feedback.Failed', { reason: outcome.error })}
        </Alert>
      )}
      <ButtonRow>
        {outcome.kind !== 'sent' && (
          <Button disabled={text.trim() === '' || locked} onClick={send}>
            {outcome.kind === 'sending' ? t('Feedback.Sending') : t('Feedback.Send')}
          </Button>
        )}
        <Button
          variant="outline"
          onClick={() => {
            void window.constructAgent.closeFeedback();
          }}
        >
          {t('Feedback.Close')}
        </Button>
      </ButtonRow>
    </main>
  );
}
