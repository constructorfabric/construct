import { useChatDetail } from './ChatProvider';
import {
  Alert,
  Bubble,
  BubbleContent,
  Button,
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
  InputGroup,
  InputGroupAddon,
  InputGroupTextarea,
  Marker,
  MarkerContent,
  MarkerIcon,
  Message,
  MessageContent,
  MessageScroller,
  MessageScrollerButton,
  MessageScrollerContent,
  MessageScrollerItem,
  MessageScrollerProvider,
  MessageScrollerViewport,
  Spinner,
  Text,
  useMessageScroller,
  useMessageScrollerScrollable,
} from '@gears-frontx/ui-kit';
import { ArrowUp, Brain, ChevronDown, ChevronRight, Code, Square } from 'lucide-react';
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import type { KeyboardEvent, ReactNode, RefObject } from 'react';
import { t } from '../translation';
import styles from './app.module.css';
import { reasonText } from './chat-reasons';
import { activeThread, isAnswering, isMoving, isWaiting, threadRows } from './chat-state';
import type { Failed } from './chat-state';
import symbol from './components/construct-symbol.png';
import { useDelayedLoader } from './components/useDelayedLoader';
import { greeting } from './greeting';
import { Markdown } from './markdown';
import type { Chat } from './useChat';

/** How far from the bottom the thread still counts as "at the bottom", in pixels. */
const bottomSlackPx = 48;

const isAtBottom = (thread: HTMLElement): boolean =>
  thread.scrollHeight - thread.scrollTop - thread.clientHeight <= bottomSlackPx;

/**
 * Where the reader left a thread. It is kept above the page, which is gone while the person is on
 * another page, so that coming back finds the thread where it was.
 */
export interface ThreadPosition {
  atBottom: boolean;
  top: number;
}

/** The place of each conversation in its thread: a conversation keeps its own. */
export type ThreadPositions = Map<string, ThreadPosition>;

function positionOf(positions: ThreadPositions, place: string): ThreadPosition {
  let position = positions.get(place);
  if (position === undefined) {
    position = { atBottom: true, top: 0 };
    positions.set(place, position);
  }
  return position;
}

/** The id of one of the failures shown: the first keeps the plain id, the rest are numbered. */
function failureId(base: string, index: number): string {
  return index === 0 ? base : `${base}-${String(index + 1)}`;
}

/**
 * The starter cards. A card is here only when the app can do what it says: both ask the agent about
 * what it remembers of the person, which it does with no other source connected.
 */
const starters = [
  { title: 'EmptyChat.ExampleKnow', why: 'EmptyChat.KnowWhy', icon: <Brain aria-hidden /> },
  { title: 'EmptyChat.ExampleRust', why: 'EmptyChat.RustWhy', icon: <Code aria-hidden /> },
] as const;

function today(): string {
  return new Date().toLocaleDateString('en-GB', { weekday: 'long', day: 'numeric', month: 'long' });
}

export function ChatPage({
  modelSet,
  profileAvailable,
  onOpenSettings,
  positions,
  userName,
  focusToken,
  asPage,
  onboarding,
  onboardingStage,
  onScreen,
  onOpenLink,
}: {
  /** Whether the chat is on screen. A hidden chat loses its scroll offset, so it is put back on show. */
  readonly onScreen: boolean;
  /** Whether the chat is the page itself: only then its greeting is the heading of the window. */
  readonly asPage: boolean;
  /** The first-run walk-through, shown before the messages while the first start is not over. */
  readonly onboarding: ReactNode;
  /** Where the walk-through stands: another value is a step the person just went on to. */
  readonly onboardingStage: string;
  /** The person's first name for the greeting of the empty chat; empty when it is not known. */
  readonly userName: string;
  /** Changes whenever the composer should take the focus, such as when the chat is opened. */
  readonly focusToken: number;
  readonly positions: ThreadPositions;
  /** Whether the agent has a model; `false` only when it says so. */
  readonly modelSet: boolean;
  /** Whether the Construct gear can give the profile; `false` only when the agent says so. */
  readonly profileAvailable: boolean;
  readonly onOpenSettings: () => void;
  /** Opens an address of an answer beside the chat: a web address or a page of the app. */
  readonly onOpenLink: (address: string) => void;
}): ReactNode {
  const chat = useChatDetail();
  const thread = activeThread(chat.state);
  const { messages, loading, loadError, failures } = thread;
  const active = thread.key;
  // A conversation that reads quickly shows no loader. Each conversation has its own wait, so
  // opening the next one never takes over the loader of the last. The messages are never held
  // back for the loader; a read that failed ends it.
  const delayed = useDelayedLoader(loading, active);
  const showLoader = delayed && loadError === null;
  const last = messages.at(-1);
  const noModelFailure = failures.some(
    ({ failure }) => failure.kind === 'reason' && failure.reason === 'no model',
  );
  const empty = messages.length === 0 && !loading && loadError === null && failures.length === 0;
  // What follows the messages in the thread; the last of them is what the thread follows down.
  const trailing: { readonly id: string; readonly node: ReactNode }[] = [];
  // A tool line that shimmers already says that the agent works.
  if (isWaiting(thread) && last?.role !== 'tool') {
    trailing.push({
      id: 'waiting',
      node: <Spinner id="chat-waiting" aria-label={t('Thread.Waiting')} />,
    });
  }
  if (showLoader) {
    trailing.push({
      id: 'loading',
      node: <Spinner id="chat-loading" aria-label={t('ChatPage.Loading')} />,
    });
  }
  if (loadError !== null) {
    trailing.push({
      id: 'load-error',
      node: <Alert variant="destructive">{t('ChatPage.LoadFailed', { reason: loadError })}</Alert>,
    });
  }
  failures.forEach((failed, index) => {
    trailing.push({
      id: `failure-${failed.call}`,
      node: (
        <FailureMessage
          failed={failed}
          index={index}
          onRetry={chat.retry}
          onOpenSettings={onOpenSettings}
        />
      ),
    });
  });
  const lastId = trailing.at(-1)?.id ?? `message-${messages.length - 1}`;
  // Where the reader is in each conversation: the place of a conversation is its own, and a new
  // chat has none until the agent names it.
  const place = thread.conversation === '' ? thread.key : thread.conversation;
  const shown = useRef({ thread: thread.key, place });
  if (shown.current.thread === thread.key && shown.current.place !== place) {
    // The agent named the new chat that is open: it is the same thread, with the place it has.
    positions.set(place, positionOf(positions, shown.current.place));
    positions.delete(shown.current.place);
    shown.current = { thread: thread.key, place };
  }
  const position = positionOf(positions, place);
  // Whether the reader is at the bottom: only then does a growing answer pull the thread down.
  const atBottom = useRef(position.atBottom);
  // What the thread was scrolled to when it came back; used once, by the first thing shown.
  const returnedTo = useRef<number | null>(position.atBottom ? null : position.top);
  // Where the thread is put back once its messages are there, which may be after a read.
  const restore = useRef<number | null>(returnedTo.current);
  if (shown.current.thread !== thread.key) {
    // Another thread is open: what the reader left there comes back with it.
    shown.current = { thread: thread.key, place };
    atBottom.current = position.atBottom;
    returnedTo.current = position.atBottom ? null : position.top;
    restore.current = returnedTo.current;
  }
  const viewport = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    if (restore.current !== null && !loading && viewport.current !== null) {
      viewport.current.scrollTop = restore.current;
      restore.current = null;
    }
  }, [active, loading]);
  // A hidden element has no layout, and Chromium drops its scroll offset: the chat comes back
  // where the reader left it, or at the end if the reader was there while answers streamed in.
  useLayoutEffect(() => {
    const element = viewport.current;
    if (onScreen && element !== null && !loading) {
      element.scrollTop = position.atBottom ? element.scrollHeight : position.top;
    }
    // Only a change of `onScreen` matters; the thread's own restore is above.
  }, [onScreen]);

  const noteScroll = useCallback(
    (element: HTMLElement): void => {
      atBottom.current = isAtBottom(element);
      position.atBottom = atBottom.current;
      position.top = element.scrollTop;
    },
    [position],
  );
  const content = useRef<HTMLDivElement>(null);
  // The sizes `FollowOnboarding` last followed; null while there is no walk-through.
  const followed = useRef<string | null>(null);

  return (
    <div className={styles.chat}>
      {/* A new conversation is a new transcript, so it gets a new scroller. */}
      <MessageScrollerProvider key={active} scrollEdgeThreshold={bottomSlackPx}>
        <MessageScroller className={styles.thread}>
          <MessageScrollerViewport
            ref={viewport}
            id="chat-thread"
            role="log"
            aria-label={t('Thread.Label')}
            onScroll={(event) => {
              // A thread that got shorter is scrolled by the browser, which tells it a frame later:
              // what was added by then is no sign that the person scrolled up. `FollowOnboarding`
              // is about to hear of the new size, and settles it.
              if (followed.current === null || followed.current === sizesOf(content, viewport)) {
                noteScroll(event.currentTarget);
              }
            }}
          >
            <MessageScrollerContent ref={content} className={styles.threadContent}>
              {onboarding === null ? null : (
                <FollowOnboarding
                  stage={onboardingStage}
                  viewport={viewport}
                  content={content}
                  followed={followed}
                  atBottom={atBottom}
                  onScrolled={noteScroll}
                >
                  {onboarding}
                </FollowOnboarding>
              )}
              {threadRows(messages).map((row) => {
                if (row.kind === 'tools') {
                  return (
                    <MessageScrollerItem
                      // Messages are only ever added at the end or grown, so the position of a
                      // row's first message is its identity.
                      key={row.first}
                      messageId={`message-${row.last}`}
                      scrollAnchor={`message-${row.last}` === lastId}
                    >
                      <ToolRun lines={row.lines} moving={isMoving(thread, row.last)} />
                    </MessageScrollerItem>
                  );
                }
                const { index, message } = row;
                return (
                  <MessageScrollerItem
                    key={index}
                    messageId={`message-${index}`}
                    scrollAnchor={`message-${index}` === lastId}
                  >
                    {message.role === 'tool' ? (
                      // Only the newest line of a running answer moves; the rest are still.
                      <ToolLine text={message.text} moving={isMoving(thread, index)} />
                    ) : (
                      <Message
                        align={message.role === 'user' ? 'end' : 'start'}
                        data-role={message.role}
                      >
                        <MessageContent>
                          <Bubble
                            variant={message.role === 'user' ? 'default' : 'outline'}
                            className={message.role === 'user' ? undefined : styles.answerBubble}
                            align={message.role === 'user' ? 'end' : 'start'}
                          >
                            {message.role === 'user' ? (
                              <BubbleContent className={styles.messageText}>
                                {message.text}
                              </BubbleContent>
                            ) : (
                              <BubbleContent className={styles.answerText}>
                                <Markdown
                                  text={message.text}
                                  onOpenLink={onOpenLink}
                                  pages
                                  imageLabel={t('Markdown.Image')}
                                />
                              </BubbleContent>
                            )}
                          </Bubble>
                        </MessageContent>
                      </Message>
                    )}
                  </MessageScrollerItem>
                );
              })}
              {trailing.map((item) => (
                <MessageScrollerItem
                  key={item.id}
                  messageId={item.id}
                  scrollAnchor={item.id === lastId}
                >
                  {item.node}
                </MessageScrollerItem>
              ))}
              {empty && onboarding === null ? (
                <EmptyChat onExample={chat.send} userName={userName} asPage={asPage} />
              ) : null}
            </MessageScrollerContent>
          </MessageScrollerViewport>
          <JumpToEnd />
          <FollowNewest
            lastId={lastId}
            size={messages.reduce((total, message) => total + message.text.length, 0)}
            lastIsUser={last?.role === 'user'}
            viewport={viewport}
            content={content}
            position={position}
            atBottom={atBottom}
            onScrolled={noteScroll}
            returnedTo={returnedTo}
          />
        </MessageScroller>
      </MessageScrollerProvider>
      <div className={styles.composerArea}>
        {profileAvailable || onboarding !== null ? null : (
          <Alert id="chat-no-profile" role="status">
            {t('NoProfile.Text')}
          </Alert>
        )}
        {onboarding === null && !modelSet && !noModelFailure ? (
          <Alert id="chat-no-model">
            <span className={styles.alertContent}>
              {t('NoModel.Text')}
              <Button id="chat-open-settings" variant="outline" size="sm" onClick={onOpenSettings}>
                {t('NoModel.OpenSettings')}
              </Button>
            </span>
          </Alert>
        ) : null}
        <Composer chat={chat} focusToken={focusToken} />
      </div>
    </div>
  );
}

/** The quiet status line of one tool call; the text comes from the agent. */
function ToolLine({
  text,
  moving,
}: {
  readonly text: string;
  readonly moving: boolean;
}): ReactNode {
  return (
    <Marker role="status" data-role="tool">
      <MarkerContent className={moving ? 'shimmer' : undefined}>{text}</MarkerContent>
    </Marker>
  );
}

/**
 * Tool lines in a row, folded under one line that opens to all of them. While the answer is on the
 * newest call, the line is that call, moving; then it says how many tools were used.
 */
function ToolRun({
  lines,
  moving,
}: {
  readonly lines: readonly string[];
  readonly moving: boolean;
}): ReactNode {
  const [open, setOpen] = useState(false);
  return (
    <Collapsible open={open} onOpenChange={setOpen} data-role="tool-run">
      <Marker role="status">
        <CollapsibleTrigger className={styles.toolRunTrigger}>
          <MarkerIcon>{open ? <ChevronDown /> : <ChevronRight />}</MarkerIcon>
          <MarkerContent className={moving ? 'shimmer' : undefined}>
            {moving ? lines.at(-1) : t('ToolRun.Used', { count: lines.length })}
          </MarkerContent>
        </CollapsibleTrigger>
      </Marker>
      <CollapsibleContent className={styles.toolRunLines}>
        {lines.map((line, index) => (
          // The lines of a run are only ever added at the end.
          <ToolLine key={index} text={line} moving={false} />
        ))}
      </CollapsibleContent>
    </Collapsible>
  );
}

/** The button that brings a reader who scrolled up back to the newest message. */
function JumpToEnd(): ReactNode {
  const { end } = useMessageScrollerScrollable();
  return end ? <MessageScrollerButton direction="end" aria-label={t('Thread.ToEnd')} /> : null;
}

/**
 * Takes the thread to the end when a message is added or the answer grows, as long as the reader
 * is at the bottom; one who scrolled up to read is left where they are. A new message lands at the
 * top of the viewport, not the bottom, so this is also what shows it. It renders nothing.
 */
function FollowNewest({
  lastId,
  size,
  lastIsUser,
  viewport,
  content,
  position,
  atBottom,
  onScrolled,
  returnedTo,
}: {
  readonly lastId: string;
  /** The length of the last message: it changes as the answer grows. */
  readonly size: number;
  readonly lastIsUser: boolean;
  readonly viewport: RefObject<HTMLDivElement | null>;
  readonly content: RefObject<HTMLDivElement | null>;
  /** Where the thread was when it was last heard of. */
  readonly position: ThreadPosition;
  readonly atBottom: RefObject<boolean>;
  /** Told where the thread is after it was followed, before the browser tells of the scroll. */
  readonly onScrolled: (viewport: HTMLElement) => void;
  /** Set while the page has just come back to a thread the reader had scrolled up in. */
  readonly returnedTo: RefObject<number | null>;
}): ReactNode {
  const { scrollToEnd } = useMessageScroller();
  const previous = useRef<string | null>(null);
  // The browser tells of a scroll a frame late. So the thread is asked here, before what is new is in
  // it, whether the reader has just scrolled up.
  const thread = viewport.current;
  const left = useRef(false);
  left.current = thread !== null && thread.scrollTop < position.top && !isAtBottom(thread);
  // The frame waited for while the thread settles after a follow; 0 when it has settled.
  const settling = useRef(0);
  const follow = useCallback((): void => {
    scrollToEnd({ behavior: 'instant' });
    if (viewport.current !== null) {
      onScrolled(viewport.current);
    }
    cancelAnimationFrame(settling.current);
    settling.current = requestAnimationFrame(() => {
      settling.current = requestAnimationFrame(() => {
        settling.current = 0;
      });
    });
  }, [viewport, onScrolled, scrollToEnd]);
  // A message has its real height only once it is in view, and following is what brings it there.
  // So the thread follows once more when its size changes right after; not when it changes later, as
  // it does when the person opens something in it.
  useEffect(() => {
    if (content.current === null) {
      return;
    }
    const observer = new ResizeObserver(() => {
      if (settling.current !== 0 && atBottom.current) {
        follow();
      }
    });
    observer.observe(content.current);
    return () => {
      observer.disconnect();
    };
  }, [content, atBottom, follow]);
  // The thread follows before the page is painted: a scroll told of between the growth and the follow
  // would find it away from its end, which looks like a reader who scrolled up.
  useLayoutEffect(() => {
    if (left.current) {
      atBottom.current = false;
    }
    const newMessage = lastId !== previous.current;
    if (newMessage) {
      // A question the user has just sent is always shown, and so is a thread that was just opened.
      if (lastIsUser || (previous.current === null && returnedTo.current === null)) {
        atBottom.current = true;
      }
      returnedTo.current = null;
      previous.current = lastId;
    }
    if (!atBottom.current) {
      return;
    }
    if (!newMessage) {
      // The answer only grew: follow at once, or a fast stream leaves the thread behind.
      follow();
      return;
    }
    // A new message: two frames land after the scroller's own adjustment has painted.
    let frame = requestAnimationFrame(() => {
      frame = requestAnimationFrame(follow);
    });
    return () => {
      cancelAnimationFrame(frame);
    };
  }, [lastId, size, lastIsUser, atBottom, follow]);
  return null;
}

/** The height of the thread and of the part of it that is shown, to tell whether either changed. */
function sizesOf(
  content: RefObject<HTMLElement | null>,
  viewport: RefObject<HTMLElement | null>,
): string {
  return `${String(content.current?.offsetHeight)}/${String(viewport.current?.clientHeight)}`;
}

/**
 * Keeps the walk-through in view, as `FollowNewest` does the messages. A step the person went on to
 * is always shown: to its end, or from the start of its question when that does not fit. After that
 * the thread follows what the step adds, and a chat that gets another size, as long as the person
 * is at the bottom; one who scrolled up is left where they are.
 */
function FollowOnboarding({
  stage,
  viewport,
  content,
  followed,
  atBottom,
  onScrolled,
  children,
}: {
  readonly stage: string;
  readonly viewport: RefObject<HTMLDivElement | null>;
  readonly content: RefObject<HTMLDivElement | null>;
  /** Set to the sizes the thread was last followed at. */
  readonly followed: RefObject<string | null>;
  readonly atBottom: RefObject<boolean>;
  /** Told where the thread is after it was followed; a scroll that moves nothing gives no event. */
  readonly onScrolled: (viewport: HTMLElement) => void;
  readonly children: ReactNode;
}): ReactNode {
  const box = useRef<HTMLDivElement>(null);
  const shown = useRef(stage);
  useLayoutEffect(() => {
    const thread = viewport.current;
    if (shown.current === stage || thread === null) {
      return;
    }
    shown.current = stage;
    thread.scrollTop = thread.scrollHeight;
    const question = box.current?.querySelector('[data-question]');
    if (question) {
      const above = thread.getBoundingClientRect().top - question.getBoundingClientRect().top;
      thread.scrollTop -= Math.max(0, above);
    }
    onScrolled(thread);
  }, [stage, viewport, onScrolled]);
  useEffect(() => {
    const thread = viewport.current;
    if (content.current === null || thread === null) {
      return;
    }
    const observer = new ResizeObserver(() => {
      // A closed chat has no size; it is put back where it was when it is shown again.
      if (thread.clientHeight === 0) {
        return;
      }
      if (atBottom.current) {
        thread.scrollTop = thread.scrollHeight;
      }
      followed.current = sizesOf(content, viewport);
      onScrolled(thread);
    });
    observer.observe(content.current);
    observer.observe(thread);
    return () => {
      observer.disconnect();
      followed.current = null;
    };
  }, [viewport, content, followed, atBottom, onScrolled]);
  return <div ref={box}>{children}</div>;
}

function EmptyChat({
  onExample,
  userName,
  asPage,
}: {
  readonly onExample: (message: string) => void;
  readonly userName: string;
  readonly asPage: boolean;
}): ReactNode {
  // Only the chat as the page has the heading of the window.
  const Title = asPage ? 'h1' : 'h2';
  return (
    <div id="chat-empty" className={styles.empty}>
      <div className={styles.emptyIn}>
        <img className={styles.emptyMark} src={symbol} alt="" />
        <Text typography="meta" tone="muted" className={styles.emptyDate} render={<p />}>
          {today()}
        </Text>
        <Title className={styles.emptyTitle}>{greeting(new Date().getHours(), userName)}</Title>
        {userName === '' ? null : (
          <Text tone="muted" className={styles.emptySub} render={<p />}>
            {t('EmptyChat.Sub')}
          </Text>
        )}
        <div className={styles.starters} role="list" aria-label={t('EmptyChat.Suggestions')}>
          {starters.map(({ title, why, icon }) => (
            <div key={title} role="listitem" className={styles.starterItem}>
              <button
                type="button"
                className={styles.starter}
                onClick={() => {
                  onExample(t(title));
                }}
              >
                <span className={styles.starterIcon}>{icon}</span>
                <span className={styles.starterText}>
                  <Text typography="label" render={<span />}>
                    {t(title)}
                  </Text>
                  <Text typography="meta" tone="muted" render={<span />}>
                    {t(why)}
                  </Text>
                </span>
              </button>
            </div>
          ))}
        </div>
      </div>
    </div>
  );
}

function FailureMessage({
  failed,
  index,
  onRetry,
  onOpenSettings,
}: {
  readonly failed: Failed;
  /** Its place among the failures of the thread: each one has ids of its own. */
  readonly index: number;
  readonly onRetry: (call: string) => void;
  readonly onOpenSettings: () => void;
}): ReactNode {
  const { failure } = failed;
  const retry = (
    <Button
      id={failureId('chat-retry', index)}
      variant="outline"
      size="sm"
      onClick={() => {
        onRetry(failed.call);
      }}
    >
      {t('FailureMessage.Retry')}
    </Button>
  );
  if (failure.kind === 'stopped') {
    return (
      <Alert id={failureId('chat-failure', index)}>
        <span className={styles.alertContent}>
          {t('FailureMessage.Stopped')}
          {retry}
        </span>
      </Alert>
    );
  }
  const text = reasonText(failure.reason);
  return (
    <Alert id={failureId('chat-failure', index)} variant="destructive">
      <span className={styles.alertContent}>
        {/* The reasons are fixed texts, and each of them has its key in the table. */}
        {t(text.key as Parameters<typeof t>[0], text.values)}
        {text.settings ? (
          <Button
            id={failureId('chat-failure-settings', index)}
            variant="outline"
            size="sm"
            onClick={onOpenSettings}
          >
            {t('FailureMessage.OpenSettings')}
          </Button>
        ) : null}
        {retry}
      </span>
    </Alert>
  );
}

function Composer({
  chat,
  focusToken,
}: {
  readonly chat: Chat;
  readonly focusToken: number;
}): ReactNode {
  const [draft, setDraft] = useState('');
  const input = useRef<HTMLTextAreaElement>(null);
  const thread = activeThread(chat.state);
  const answering = isAnswering(thread);

  // Typing is for a thread that is open: a new chat or a chosen conversation. The box is never
  // shut while an answer runs, since the person may send another message at any time.
  useEffect(() => {
    input.current?.focus();
  }, [thread.key, focusToken]);

  const send = (): void => {
    // The draft stays when the chat refuses it (a conversation is still being read, or a new chat
    // has not been named by the agent yet).
    if (chat.send(draft)) {
      setDraft('');
    }
  };

  const onKeyDown = (event: KeyboardEvent): void => {
    // Enter sends, Shift+Enter is a new line, and Enter that confirms an input method does neither.
    if (event.key === 'Enter' && !event.shiftKey && !event.nativeEvent.isComposing) {
      event.preventDefault();
      send();
    }
  };

  return (
    <InputGroup className={styles.composerGroup}>
      <InputGroupTextarea
        id="chat-input"
        ref={input}
        rows={1}
        className={styles.composerInput}
        value={draft}
        onChange={(event) => {
          setDraft(event.target.value);
        }}
        onKeyDown={onKeyDown}
        placeholder={t('Composer.Placeholder')}
        aria-label={t('Composer.Message')}
      />
      <InputGroupAddon align="block-end" className={styles.composerAddon}>
        <div className={styles.composerActions}>
          {answering ? (
            <Button
              id="chat-stop-button"
              variant="outline"
              icon={<Square />}
              aria-label={t('Composer.Stop')}
              onClick={chat.stop}
            />
          ) : null}
          <Button
            id="chat-send-button"
            icon={<ArrowUp />}
            aria-label={t('Composer.Send')}
            disabled={draft.trim() === ''}
            onClick={send}
          />
        </div>
      </InputGroupAddon>
    </InputGroup>
  );
}
