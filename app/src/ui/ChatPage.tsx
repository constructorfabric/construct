import {
  Alert,
  Bubble,
  BubbleContent,
  Button,
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
  Empty,
  EmptyActions,
  EmptyHeader,
  EmptyTitle,
  InputGroup,
  InputGroupAddon,
  InputGroupTextarea,
  Marker,
  MarkerContent,
  Message,
  MessageContent,
  MessageScroller,
  MessageScrollerButton,
  MessageScrollerContent,
  MessageScrollerItem,
  MessageScrollerProvider,
  MessageScrollerViewport,
  Spinner,
  useMessageScroller,
  useMessageScrollerScrollable,
} from '@gears-frontx/ui-kit';
import { ArrowUp, ChevronRight, Square } from 'lucide-react';
import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import type { KeyboardEvent, ReactNode, RefObject } from 'react';
import { t } from '../translation';
import styles from './app.module.css';
import { reasonText } from './chat-reasons';
import { activeThread, isAnswering, isMoving, isWaiting } from './chat-state';
import type { Failed } from './chat-state';
import { useDelayedLoader } from './components/useDelayedLoader';
import { Markdown } from './markdown';
import type { Chat } from './useChat';

/** Opens an address in the panel beside the chat; the window itself never leaves its page. */
function openLink(address: string): void {
  void window.constructAgent.openInPanel(address);
}

/** How far from the bottom the thread still counts as "at the bottom", in pixels. */
const bottomSlackPx = 48;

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

const exampleKeys = ['EmptyChat.ExampleKnow', 'EmptyChat.ExampleRust'] as const;

export function ChatPage({
  chat,
  modelSet,
  profileAvailable,
  onOpenSettings,
  positions,
}: {
  readonly chat: Chat;
  readonly positions: ThreadPositions;
  /** Whether the agent has a model; `false` only when it says so. */
  readonly modelSet: boolean;
  /** Whether the Construct gear can give the profile; `false` only when the agent says so. */
  readonly profileAvailable: boolean;
  readonly onOpenSettings: () => void;
}): ReactNode {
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
              const element = event.currentTarget;
              atBottom.current =
                element.scrollHeight - element.scrollTop - element.clientHeight <= bottomSlackPx;
              position.atBottom = atBottom.current;
              position.top = element.scrollTop;
            }}
          >
            <MessageScrollerContent className={styles.threadContent}>
              {blocksOf(messages).map((block) => {
                const index = block.kind === 'message' ? block.index : block.end;
                const message = messages[index];
                if (message === undefined) {
                  return null;
                }
                return (
                  <MessageScrollerItem
                    // Messages are only ever added at the end or grown, so the position of the
                    // first of a block is its identity.
                    key={block.kind === 'message' ? block.index : block.start}
                    messageId={`message-${index}`}
                    scrollAnchor={`message-${index}` === lastId}
                  >
                    {block.kind === 'tools' ? (
                      // The run is one unit; it moves while its newest line is the one that moves.
                      <ToolGroup
                        lines={messages.slice(block.start, block.end + 1).map((m) => m.text)}
                        moving={isMoving(thread, block.end)}
                      />
                    ) : (
                      <Message
                        align={message.role === 'user' ? 'end' : 'start'}
                        data-role={message.role}
                      >
                        <MessageContent>
                          <Bubble
                            variant={message.role === 'user' ? 'outline' : 'ghost'}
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
                                  onOpenLink={openLink}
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
              {empty ? <EmptyChat onExample={chat.send} /> : null}
            </MessageScrollerContent>
          </MessageScrollerViewport>
          <JumpToEnd />
          <FollowNewest
            lastId={lastId}
            size={messages.reduce((total, message) => total + message.text.length, 0)}
            lastIsUser={last?.role === 'user'}
            atBottom={atBottom}
            returnedTo={returnedTo}
          />
        </MessageScroller>
      </MessageScrollerProvider>
      <div className={styles.composerArea}>
        {profileAvailable ? null : (
          <Alert id="chat-no-profile" role="status">
            {t('NoProfile.Text')}
          </Alert>
        )}
        {!modelSet && !noModelFailure ? (
          <Alert id="chat-no-model">
            <span className={styles.alertContent}>
              {t('NoModel.Text')}
              <Button id="chat-open-settings" variant="outline" size="sm" onClick={onOpenSettings}>
                {t('NoModel.OpenSettings')}
              </Button>
            </span>
          </Alert>
        ) : null}
        <Composer chat={chat} />
      </div>
    </div>
  );
}

/**
 * The run of tool calls between two pieces of the answer, as one folded unit. While the answer
 * goes on it shows the current call (the newest line, shimmering); when the answer has moved on or
 * ended it says how many tools were used. It opens to the full list of lines. The records keep one
 * line per call: only the showing is folded.
 */
function ToolGroup({
  lines,
  moving,
}: {
  readonly lines: readonly string[];
  readonly moving: boolean;
}): ReactNode {
  const [open, setOpen] = useState(false);
  const label = moving
    ? (lines.at(-1) ?? '')
    : t(lines.length === 1 ? 'Thread.ToolsUsed.One' : 'Thread.ToolsUsed.Many', {
        count: lines.length,
      });
  return (
    <Collapsible open={open} onOpenChange={setOpen} className={styles.toolGroup} data-role="tools">
      <CollapsibleTrigger className={styles.toolGroupTrigger}>
        <ChevronRight aria-hidden size={14} />
        <span
          role="status"
          className={moving ? `${styles.toolGroupLabel} shimmer` : styles.toolGroupLabel}
        >
          {label}
        </span>
      </CollapsibleTrigger>
      <CollapsibleContent className={styles.toolGroupLines}>
        {lines.map((line, index) => (
          // The lines of a run only ever grow at the end, so the position is their identity.
          <ToolLine key={index} text={line} moving={false} />
        ))}
      </CollapsibleContent>
    </Collapsible>
  );
}

/** One run of the thread: a message, or the tool lines that follow one another. */
type Block =
  | { readonly kind: 'message'; readonly index: number }
  | { readonly kind: 'tools'; readonly start: number; readonly end: number };

/** The thread as blocks: every run of tool lines is one block, whatever its length. */
function blocksOf(messages: readonly { readonly role: string }[]): Block[] {
  const blocks: Block[] = [];
  messages.forEach((message, index) => {
    const previous = blocks.at(-1);
    if (message.role !== 'tool') {
      blocks.push({ kind: 'message', index });
    } else if (previous?.kind === 'tools') {
      blocks[blocks.length - 1] = { kind: 'tools', start: previous.start, end: index };
    } else {
      blocks.push({ kind: 'tools', start: index, end: index });
    }
  });
  return blocks;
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
  atBottom,
  returnedTo,
}: {
  readonly lastId: string;
  /** The length of the last message: it changes as the answer grows. */
  readonly size: number;
  readonly lastIsUser: boolean;
  readonly atBottom: RefObject<boolean>;
  /** Set while the page has just come back to a thread the reader had scrolled up in. */
  readonly returnedTo: RefObject<number | null>;
}): ReactNode {
  const { scrollToEnd } = useMessageScroller();
  const previous = useRef<string | null>(null);
  useEffect(() => {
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
      scrollToEnd({ behavior: 'instant' });
      return;
    }
    // A new message: two frames land after the scroller's own adjustment has painted.
    let frame = requestAnimationFrame(() => {
      frame = requestAnimationFrame(() => {
        scrollToEnd({ behavior: 'instant' });
      });
    });
    return () => {
      cancelAnimationFrame(frame);
    };
  }, [lastId, size, lastIsUser, atBottom, scrollToEnd]);
  return null;
}

function EmptyChat({ onExample }: { readonly onExample: (message: string) => void }): ReactNode {
  return (
    <Empty id="chat-empty" className={styles.empty}>
      <EmptyHeader>
        <EmptyTitle render={<h1 />}>{t('EmptyChat.Title')}</EmptyTitle>
      </EmptyHeader>
      <EmptyActions>
        {exampleKeys.map((key) => (
          <Button
            key={key}
            variant="outline"
            onClick={() => {
              onExample(t(key));
            }}
          >
            {t(key)}
          </Button>
        ))}
      </EmptyActions>
    </Empty>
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

function Composer({ chat }: { readonly chat: Chat }): ReactNode {
  const [draft, setDraft] = useState('');
  const input = useRef<HTMLTextAreaElement>(null);
  const thread = activeThread(chat.state);
  const answering = isAnswering(thread);

  // Typing is for a thread that is open: a new chat or a chosen conversation. The box is never
  // shut while an answer runs, since the person may send another message at any time.
  useEffect(() => {
    input.current?.focus();
  }, [thread.key]);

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
    <InputGroup>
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
      <InputGroupAddon align="block-end">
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
