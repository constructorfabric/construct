import {
  Alert,
  Button,
  Checkbox,
  Heading,
  Input,
  InputGroup,
  InputGroupTextarea,
  Text,
} from '@gears-frontx/ui-kit';
import {
  CircleCheck,
  ImageOff,
  Info,
  Pencil,
  Send,
  ThumbsDown,
  ThumbsUp,
  Trash2,
} from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import type { KeyboardEvent, ReactNode } from 'react';
import { isEmail } from '../feedback-draft';
import type { FeedbackContext, FeedbackDraft, FeedbackMark } from '../feedback-protocol';
import { t } from '../translation';
import styles from './app.module.css';
import { ButtonRow } from './components/ButtonRow';
import { onMac } from './ChatDock';
import { FeedbackEditor } from './FeedbackEditor';
import { cropOf, renderMarked } from './feedback-marks';
import { canvasPng, drawPicture } from './feedback-picture';

type Outcome =
  | { readonly kind: 'editing' | 'sending' }
  | { readonly kind: 'sent'; readonly withShot: boolean; readonly email: string | null }
  | { readonly kind: 'failed'; readonly error: string };

const emptyDraft: FeedbackDraft = {
  text: '',
  liked: null,
  contact: false,
  email: '',
  shot: true,
  marks: [],
};

/**
 * The window Send Feedback opens: a like or a dislike, a text, the screenshot of the app's window
 * (to draw on, delete or add back), whether the person may be contacted and at which email, and
 * what else goes with it. What the person filled in is kept when the window closes without a send.
 */
export function FeedbackWindow(): ReactNode {
  const [draft, setDraft] = useState<FeedbackDraft | null>(null);
  const [context, setContext] = useState<FeedbackContext | null>(null);
  const [outcome, setOutcome] = useState<Outcome>({ kind: 'editing' });
  // 'pending' until main answers, then 'none' (no picture) or 'ready' (drawn on `source`).
  const [picture, setPicture] = useState<'pending' | 'none' | 'ready'>('pending');
  const [editing, setEditing] = useState(false);
  const [emailTouched, setEmailTouched] = useState(false);
  // The screenshot as it was taken; the marks are drawn over a copy of it.
  const source = useRef<HTMLCanvasElement>(document.createElement('canvas'));
  const preview = useRef<HTMLCanvasElement>(null);
  const locked = outcome.kind === 'sending' || outcome.kind === 'sent';

  useEffect(() => {
    let current = true;
    void Promise.all([
      window.constructAgent.getFeedbackDraft(),
      window.constructAgent.getFeedbackContext(),
    ]).then(([kept, said]) => {
      if (current) {
        setDraft(kept ?? emptyDraft);
        setContext(said);
      }
    });
    void window.constructAgent
      .getFeedbackPicture()
      .then(async (taken) => {
        if (taken === null) {
          if (current) {
            setPicture('none');
          }
          return;
        }
        await drawPicture(taken, source.current);
        if (current) {
          setPicture('ready');
        }
      })
      .catch((error: unknown) => {
        console.error('the screenshot was not drawn:', error);
        if (current) {
          setPicture('none');
        }
      });
    return () => {
      current = false;
    };
  }, []);

  // What the person fills in is kept in main, for the next time the window opens.
  useEffect(() => {
    if (draft !== null && outcome.kind !== 'sent') {
      void window.constructAgent.saveFeedbackDraft(draft);
    }
  }, [draft, outcome.kind]);

  const shotShown = picture === 'ready' && draft?.shot === true;
  const marks = draft?.marks ?? [];
  useEffect(() => {
    if (shotShown && preview.current !== null && !editing) {
      renderMarked(source.current, marks, preview.current);
    }
  }, [shotShown, marks, editing]);

  if (draft === null) {
    return <main className={styles.feedback} aria-busy="true" />;
  }

  const change = (next: Partial<FeedbackDraft>): void => {
    setDraft((now) => (now === null ? now : { ...now, ...next }));
  };
  const emailBad = draft.contact && !isEmail(draft.email);
  const ready = draft.text.trim() !== '' && !emailBad && !locked && picture !== 'pending';

  const send = (): void => {
    if (!ready) {
      return;
    }
    setOutcome({ kind: 'sending' });
    let screenshot: string | null = null;
    if (shotShown) {
      const out = document.createElement('canvas');
      renderMarked(source.current, draft.marks, out);
      screenshot = canvasPng(out);
      if (screenshot === '') {
        setOutcome({ kind: 'failed', error: t('Feedback.ScreenshotUnreadable') });
        return;
      }
    }
    const email = draft.contact ? draft.email.trim() : null;
    void window.constructAgent
      .sendFeedback({ text: draft.text, liked: draft.liked, screenshot, email })
      .then((result) => {
        if (result.ok) {
          setOutcome({ kind: 'sent', withShot: screenshot !== null, email });
          void window.constructAgent.saveFeedbackDraft(null);
        } else {
          setOutcome({ kind: 'failed', error: result.error });
        }
      });
  };
  const keys = (event: KeyboardEvent): void => {
    if (event.key === 'Enter' && (event.metaKey || event.ctrlKey)) {
      event.preventDefault();
      send();
    }
  };
  const close = (): void => {
    void window.constructAgent.closeFeedback();
  };
  const edit = (): void => {
    setEditing(true);
    void window.constructAgent.sizeFeedback('editor');
  };
  const leaveEditor = (next?: FeedbackMark[]): void => {
    if (next !== undefined) {
      change({ marks: next });
    }
    setEditing(false);
    void window.constructAgent.sizeFeedback('form');
  };

  if (editing) {
    return (
      <FeedbackEditor
        source={source.current}
        marks={draft.marks}
        onCancel={() => {
          leaveEditor();
        }}
        onDone={leaveEditor}
      />
    );
  }

  if (outcome.kind === 'sent') {
    return (
      <main className={styles.feedback}>
        <div className={styles.feedbackDone} role="status">
          <CircleCheck aria-hidden="true" />
          <Heading typography="heading-1" render={<h1 />}>
            {t('Feedback.SentTitle')}
          </Heading>
          <Text>
            {outcome.withShot ? t('Feedback.SentWhereWithShot') : t('Feedback.SentWhere')}
            {outcome.email === null
              ? ''
              : ` ${t('Feedback.SentContact', { email: outcome.email })}`}
          </Text>
        </div>
        <ButtonRow>
          <Button onClick={close}>{t('Feedback.Close')}</Button>
        </ButtonRow>
      </main>
    );
  }

  const markCount = draft.marks.filter((mark) => mark.kind !== 'crop').length;
  const cropped = cropOf(draft.marks) !== null;
  const shotNote = (() => {
    const parts = [
      markCount === 0
        ? null
        : t(markCount === 1 ? 'Feedback.ShotMarks.One' : 'Feedback.ShotMarks.Many', {
            count: markCount,
          }),
      cropped ? t('Feedback.ShotCropped') : null,
    ].filter((part) => part !== null);
    if (parts.length === 0) {
      return t('Feedback.ShotAttached');
    }
    const said = parts.join(', ');
    return `${said.charAt(0).toUpperCase()}${said.slice(1)}. ${t('Feedback.ShotPrivate')}`;
  })();
  const page = context?.page === '' || context === null ? t('App.Chat') : context.page;

  return (
    <main className={styles.feedback} onKeyDown={keys}>
      <Heading typography="display" render={<h1 />}>
        {t('Feedback.Title')}
      </Heading>
      <div className={styles.feedbackRating}>
        <Text render={<span id="feedback-rating" />}>{t('Feedback.Rating')}</Text>
        <div
          role="group"
          aria-labelledby="feedback-rating"
          className={styles.feedbackRatingButtons}
        >
          {([true, false] as const).map((value) => (
            <Button
              key={String(value)}
              size="sm"
              variant={draft.liked === value ? 'default' : 'outline'}
              aria-pressed={draft.liked === value}
              disabled={locked}
              onClick={() => {
                change({ liked: draft.liked === value ? null : value });
              }}
            >
              {value ? <ThumbsUp aria-hidden="true" /> : <ThumbsDown aria-hidden="true" />}
              {value ? t('Feedback.Like') : t('Feedback.Dislike')}
            </Button>
          ))}
        </div>
      </div>
      <InputGroup>
        <InputGroupTextarea
          rows={4}
          autoFocus
          value={draft.text}
          disabled={locked}
          placeholder={t('Feedback.Placeholder')}
          aria-label={t('Feedback.Label')}
          onChange={(event) => {
            change({ text: event.target.value });
          }}
        />
      </InputGroup>
      {picture === 'ready' &&
        (draft.shot ? (
          <figure className={styles.feedbackShot}>
            <button
              type="button"
              className={styles.feedbackShotThumb}
              title={t('Feedback.EditScreenshot')}
              disabled={locked}
              onClick={edit}
            >
              <canvas ref={preview} role="img" aria-label={t('Feedback.Screenshot')} />
            </button>
            <figcaption className={styles.feedbackShotText}>
              <Text>{t('Feedback.ShotTitle', { page })}</Text>
              <Text className={styles.feedbackMuted}>{shotNote}</Text>
            </figcaption>
            <div className={styles.feedbackShotActions}>
              <Button
                variant="ghost"
                size="sm"
                aria-label={t('Feedback.EditScreenshot')}
                title={t('Feedback.EditScreenshot')}
                disabled={locked}
                onClick={edit}
              >
                <Pencil aria-hidden="true" />
              </Button>
              <Button
                variant="ghost"
                size="sm"
                aria-label={t('Feedback.RemoveScreenshot')}
                title={t('Feedback.RemoveScreenshot')}
                disabled={locked}
                onClick={() => {
                  change({ shot: false, marks: [] });
                }}
              >
                <Trash2 aria-hidden="true" />
              </Button>
            </div>
          </figure>
        ) : (
          <div className={`${styles.feedbackShot} ${styles.feedbackShotOff}`}>
            <ImageOff aria-hidden="true" />
            <Text className={`${styles.feedbackShotText} ${styles.feedbackMuted}`}>
              {t('Feedback.NoScreenshot')}
            </Text>
            <Button
              variant="ghost"
              size="sm"
              disabled={locked}
              onClick={() => {
                change({ shot: true });
              }}
            >
              {t('Feedback.AddScreenshot')}
            </Button>
          </div>
        ))}
      <div className={styles.feedbackContact}>
        <label className={styles.feedbackCheck}>
          <Checkbox
            checked={draft.contact}
            disabled={locked}
            onCheckedChange={(checked) => {
              change({ contact: checked });
            }}
          />
          {t('Feedback.Contact')}
        </label>
        {draft.contact && (
          <div className={styles.feedbackEmail}>
            <Input
              type="email"
              autoComplete="email"
              value={draft.email}
              disabled={locked}
              placeholder={t('Feedback.EmailPlaceholder')}
              aria-label={t('Feedback.Email')}
              aria-invalid={emailTouched && emailBad}
              aria-describedby={emailTouched && emailBad ? 'feedback-email-error' : undefined}
              onChange={(event) => {
                change({ email: event.target.value });
              }}
              onBlur={() => {
                setEmailTouched(true);
              }}
            />
            {emailTouched && emailBad && (
              <Text id="feedback-email-error" className={styles.feedbackError}>
                {t('Feedback.EmailInvalid')}
              </Text>
            )}
          </div>
        )}
      </div>
      {context !== null && (
        <Text className={`${styles.feedbackAlso} ${styles.feedbackMuted}`}>
          <Info aria-hidden="true" />
          {t('Feedback.AlsoSends', {
            version: context.appVersion,
            system: context.system,
            page,
          })}
        </Text>
      )}
      {outcome.kind === 'failed' && (
        <Alert variant="destructive" role="alert">
          {t('Feedback.Failed', { reason: outcome.error })}
        </Alert>
      )}
      <ButtonRow>
        <Button variant="outline" onClick={close}>
          {t('Feedback.Cancel')}
        </Button>
        <Button
          disabled={!ready}
          title={t('Feedback.SendHint', { keys: onMac() ? '⌘Enter' : 'Ctrl+Enter' })}
          onClick={send}
        >
          <Send aria-hidden="true" />
          {outcome.kind === 'sending' ? t('Feedback.Sending') : t('Feedback.Send')}
        </Button>
      </ButtonRow>
    </main>
  );
}
