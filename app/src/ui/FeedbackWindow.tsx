import { Alert, Button, Heading, InputGroup, InputGroupTextarea, Text } from '@gears-frontx/ui-kit';
import { ThumbsDown, ThumbsUp, Trash2 } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import type { ReactNode } from 'react';
import { t } from '../translation';
import styles from './app.module.css';
import { ButtonRow } from './components/ButtonRow';
import { canvasPng, drawPicture } from './feedback-picture';

type Outcome =
  | { readonly kind: 'editing' | 'sending' | 'sent' }
  | { readonly kind: 'failed'; readonly error: string };

/** The window the Send Feedback item opens: a text, a like or a dislike, and Send. */
export function FeedbackWindow(): ReactNode {
  const [text, setText] = useState('');
  const [liked, setLiked] = useState<boolean | null>(null);
  const [outcome, setOutcome] = useState<Outcome>({ kind: 'editing' });
  // 'pending' until main answers, then 'none' (no picture), or the picture's way through.
  const [pictureState, setPictureState] = useState<
    'pending' | 'none' | 'drawing' | 'ready' | 'removed'
  >('pending');
  const canvas = useRef<HTMLCanvasElement>(null);
  const locked = outcome.kind === 'sending' || outcome.kind === 'sent';

  useEffect(() => {
    let current = true;
    void window.constructAgent
      .getFeedbackPicture()
      .then(async (taken) => {
        if (!current) {
          return;
        }
        if (taken === null) {
          setPictureState('none');
          return;
        }
        const target = canvas.current;
        if (target === null) {
          setPictureState('none');
          return;
        }
        setPictureState('drawing');
        await drawPicture(taken, target);
        if (current) {
          setPictureState((now) => (now === 'drawing' ? 'ready' : now));
        }
      })
      .catch((error: unknown) => {
        console.error('the screenshot was not drawn:', error);
        if (current) {
          setPictureState('none');
        }
      });
    return () => {
      current = false;
    };
  }, []);

  const send = (): void => {
    setOutcome({ kind: 'sending' });
    const screenshot =
      pictureState === 'ready' && canvas.current !== null ? canvasPng(canvas.current) : '';
    if (pictureState === 'ready' && screenshot === '') {
      setOutcome({ kind: 'failed', error: t('Feedback.ScreenshotUnreadable') });
      return;
    }
    void window.constructAgent
      .sendFeedback({ text, liked, screenshot: screenshot === '' ? null : screenshot })
      .then((result) => {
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
      <figure
        className={styles.feedbackPicture}
        hidden={pictureState !== 'drawing' && pictureState !== 'ready'}
      >
        <canvas ref={canvas} aria-label={t('Feedback.Screenshot')} role="img" />
        <Button
          variant="outline"
          disabled={locked}
          onClick={() => {
            setPictureState('removed');
          }}
        >
          <Trash2 aria-hidden="true" />
          {t('Feedback.RemoveScreenshot')}
        </Button>
      </figure>
      {outcome.kind === 'sent' && <Alert role="status">{t('Feedback.Sent')}</Alert>}
      {outcome.kind === 'failed' && (
        <Alert variant="destructive" role="alert">
          {t('Feedback.Failed', { reason: outcome.error })}
        </Alert>
      )}
      <ButtonRow>
        {outcome.kind !== 'sent' && (
          <Button
            disabled={
              text.trim() === '' ||
              locked ||
              pictureState === 'pending' ||
              pictureState === 'drawing'
            }
            onClick={send}
          >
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
