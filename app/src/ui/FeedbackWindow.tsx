import { Alert, Button, Heading, InputGroup, InputGroupTextarea, Text } from '@gears-frontx/ui-kit';
import { PenLine, ThumbsDown, ThumbsUp, Trash2 } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import type { ReactNode } from 'react';
import { t } from '../translation';
import styles from './app.module.css';
import { ButtonRow } from './components/ButtonRow';
import { onMac } from './ChatDock';
import { canvasPng, drawPicture, drawPng } from './feedback-picture';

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
  // Preview is being opened, or could not be.
  const [markUp, setMarkUp] = useState<'idle' | 'opening' | 'failed' | 'unreadable'>('idle');
  const canvas = useRef<HTMLCanvasElement>(null);
  // What the picture's state is now, for the events that arrive from main.
  const pictureNow = useRef(pictureState);
  pictureNow.current = pictureState;
  const locked = outcome.kind === 'sending' || outcome.kind === 'sent';
  const lockedNow = useRef(locked);
  lockedNow.current = locked;
  // A saved picture is being drawn, and the one that came meanwhile.
  const marking = useRef(false);
  const queued = useRef<string | null>(null);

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

  // The person saved the picture in Preview: the canvas shows that one, and that one is sent. A
  // save that comes while the one before is being drawn is drawn after it; a save that comes once
  // the screenshot is removed, or while the feedback goes out or has gone, changes nothing.
  useEffect(
    () =>
      window.constructAgent.onFeedbackPictureMarkedUp((png) => {
        if (marking.current) {
          queued.current = png;
          return;
        }
        if (canvas.current === null || pictureNow.current !== 'ready' || lockedNow.current) {
          return;
        }
        const target = canvas.current;
        marking.current = true;
        pictureNow.current = 'drawing';
        setPictureState('drawing');
        void (async () => {
          let next: string | null = png;
          while (next !== null) {
            queued.current = null;
            try {
              await drawPng(next, target);
              setMarkUp((now) => (now === 'unreadable' ? 'idle' : now));
            } catch {
              // The canvas still shows the screenshot as it was, and that one is kept.
              setMarkUp('unreadable');
            }
            next = queued.current;
          }
          marking.current = false;
          // Ready now, not at the next render, so a save that comes in between is drawn; but not
          // when the screenshot was removed meanwhile: that stays removed.
          if (pictureNow.current === 'drawing') {
            pictureNow.current = 'ready';
          }
          setPictureState((now) => (now === 'drawing' ? 'ready' : now));
        })();
      }),
    [],
  );

  const openPreview = (): void => {
    if (canvas.current === null) {
      return;
    }
    const screenshot = canvasPng(canvas.current);
    if (screenshot === '') {
      setMarkUp('failed');
      return;
    }
    setMarkUp('opening');
    window.constructAgent
      .markUpFeedbackPicture(screenshot)
      .then(() => {
        setMarkUp('idle');
      })
      .catch(() => {
        setMarkUp('failed');
      });
  };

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
        if (result.ok) {
          void window.constructAgent.endFeedbackMarkUp();
        }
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
        <ButtonRow>
          {onMac() && (
            <Button
              variant="outline"
              disabled={locked || pictureState !== 'ready' || markUp === 'opening'}
              onClick={openPreview}
            >
              <PenLine aria-hidden="true" />
              {t('Feedback.MarkUp')}
            </Button>
          )}
          <Button
            variant="outline"
            disabled={locked}
            onClick={() => {
              // At once, for a save that is on its way.
              pictureNow.current = 'removed';
              setPictureState('removed');
              void window.constructAgent.endFeedbackMarkUp();
            }}
          >
            <Trash2 aria-hidden="true" />
            {t('Feedback.RemoveScreenshot')}
          </Button>
        </ButtonRow>
        {markUp === 'failed' && <Text role="alert">{t('Feedback.MarkUpFailed')}</Text>}
        {markUp === 'unreadable' && <Text role="alert">{t('Feedback.MarkUpUnreadable')}</Text>}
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
