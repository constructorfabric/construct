import { describe, expect, it } from 'vitest';
import {
  activeThread,
  answeringConversations,
  canSend,
  chatReducer,
  initialChatState,
  isAnswering,
  isMoving,
  isWaiting,
  threadRows,
} from '../src/ui/chat-state';
import type { ChatAction, ChatState, Thread } from '../src/ui/chat-state';

function run(actions: readonly ChatAction[], from: ChatState = initialChatState): ChatState {
  return actions.reduce(chatReducer, from);
}

/** The thread that shows `conversation`, open or not. */
function threadOf(state: ChatState, conversation: string): Thread | undefined {
  return state.threads.find((thread) => thread.conversation === conversation);
}

const send = (call: string, message: string, retry: string | null = null): ChatAction => ({
  type: 'sending',
  call,
  message,
  retry,
});
const start = (call: string, conversation: string): ChatAction => ({
  type: 'started',
  call,
  conversation,
});
const delta = (call: string, text: string): ChatAction => ({ type: 'delta', call, text });
const done = (call: string, stopped = false): ChatAction => ({ type: 'done', call, stopped });

describe('chatReducer, one answer', () => {
  it('grows one assistant message from the pieces', () => {
    const state = run([send('a', 'hi'), start('a', 'c1'), delta('a', 'Hel'), delta('a', 'lo')]);
    const thread = activeThread(state);
    expect(thread.messages).toEqual([
      { role: 'user', text: 'hi' },
      { role: 'assistant', text: 'Hello' },
    ]);
    expect(thread.conversation).toBe('c1');
    expect(isAnswering(thread)).toBe(true);
    expect(isWaiting(thread)).toBe(false);
  });

  it('waits until the first piece, and a tool line says that the answer works', () => {
    const waiting = run([send('a', 'hi'), start('a', 'c1')]);
    expect(isWaiting(activeThread(waiting))).toBe(true);
    const working = run([{ type: 'tool', call: 'a', line: 'Read notes.txt' }], waiting);
    expect(isWaiting(activeThread(working))).toBe(false);
    expect(isMoving(activeThread(working), 1)).toBe(true);
    expect(isMoving(activeThread(working), 0)).toBe(false);
  });

  it('puts a tool line between the messages and starts a new one with the next text', () => {
    const state = run([
      send('a', 'hi'),
      start('a', 'c1'),
      delta('a', 'Let me look.'),
      { type: 'tool', call: 'a', line: 'Read notes.txt' },
      { type: 'tool', call: 'a', line: 'Wrote out.txt' },
      delta('a', 'Done'),
      delta('a', '.'),
    ]);
    expect(activeThread(state).messages).toEqual([
      { role: 'user', text: 'hi' },
      { role: 'assistant', text: 'Let me look.' },
      { role: 'tool', text: 'Read notes.txt' },
      { role: 'tool', text: 'Wrote out.txt' },
      { role: 'assistant', text: 'Done.' },
    ]);
  });

  it('keeps a tool line that ends the answer, and ignores one when no answer runs', () => {
    const ended = run([
      send('a', 'hi'),
      { type: 'tool', call: 'a', line: 'Read notes.txt' },
      done('a'),
    ]);
    expect(activeThread(ended).messages.at(-1)).toEqual({ role: 'tool', text: 'Read notes.txt' });
    expect(isAnswering(activeThread(ended))).toBe(false);
    expect(chatReducer(ended, { type: 'tool', call: 'a', line: 'late' })).toBe(ended);
  });

  it('keeps the part after Stop and offers Try again', () => {
    const thread = activeThread(
      run([send('a', 'hi'), start('a', 'c1'), delta('a', 'Hel'), done('a', true)]),
    );
    expect(isAnswering(thread)).toBe(false);
    expect(thread.failures).toEqual([
      { call: 'a', failure: { kind: 'stopped' }, message: 'hi', stored: true },
    ]);
    expect(thread.messages.at(-1)).toEqual({ role: 'assistant', text: 'Hel' });
  });

  it('does not repeat a message the agent refused before storing it', () => {
    const refused = run([send('a', 'hi'), { type: 'failed', call: 'a', reason: 'no model' }]);
    const again = run([send('b', 'hi', 'a')], refused);
    expect(activeThread(again).messages).toEqual([{ role: 'user', text: 'hi' }]);
    expect(activeThread(again).failures).toEqual([]);
  });

  it('repeats a message the agent stored, as the agent will have it twice', () => {
    const failed = run([
      send('a', 'hi'),
      start('a', 'c1'),
      { type: 'failed', call: 'a', reason: 'key refused' },
    ]);
    const again = run([send('b', 'hi', 'a')], failed);
    expect(activeThread(again).messages).toEqual([
      { role: 'user', text: 'hi' },
      { role: 'user', text: 'hi' },
    ]);
  });

  it('ignores a piece of a call that is not running', () => {
    expect(run([delta('a', 'late')])).toEqual(initialChatState);
  });

  it('ignores a conversation that came late, after the user went elsewhere', () => {
    const state = run([
      { type: 'open', conversation: 'a' },
      { type: 'new-chat' },
      { type: 'opened', conversation: 'a', messages: [{ role: 'user', text: 'old' }] },
    ]);
    expect(activeThread(state).messages).toEqual([]);
    expect(activeThread(state).conversation).toBe('');
    expect(threadOf(state, 'a')).toBeUndefined();
  });
});

describe('chatReducer, several answers', () => {
  it('keeps the text of two conversations apart while both go on', () => {
    // A answers, the person starts a new chat, and B answers there: the pieces interleave.
    const state = run([
      send('a', 'question a'),
      start('a', 'cA'),
      delta('a', 'A1 '),
      { type: 'new-chat' },
      send('b', 'question b'),
      start('b', 'cB'),
      delta('b', 'B1 '),
      delta('a', 'A2 '),
      delta('b', 'B2'),
      delta('a', 'A3'),
    ]);
    expect(threadOf(state, 'cA')?.messages).toEqual([
      { role: 'user', text: 'question a' },
      { role: 'assistant', text: 'A1 A2 A3' },
    ]);
    expect(threadOf(state, 'cB')?.messages).toEqual([
      { role: 'user', text: 'question b' },
      { role: 'assistant', text: 'B1 B2' },
    ]);
    expect(activeThread(state).conversation).toBe('cB');
    expect(answeringConversations(state)).toEqual(new Set(['cA', 'cB']));
  });

  it('shows the answer of a conversation whole when the person is back in it', () => {
    const away = run([
      send('a', 'hi'),
      start('a', 'cA'),
      delta('a', 'Hel'),
      { type: 'new-chat' },
      delta('a', 'lo'),
      done('a'),
    ]);
    // The answer ended in the background and no one has to read it: the thread is let go.
    expect(threadOf(away, 'cA')).toBeUndefined();
    const back = run([{ type: 'open', conversation: 'cA' }], away);
    expect(activeThread(back).loading).toBe(true);
    const shown = run(
      [
        {
          type: 'opened',
          conversation: 'cA',
          messages: [
            { role: 'user', text: 'hi' },
            { role: 'assistant', text: 'Hello' },
          ],
        },
      ],
      back,
    );
    expect(activeThread(shown).messages.at(-1)).toEqual({ role: 'assistant', text: 'Hello' });
  });

  it('opens a conversation that still answers at once, with the text so far', () => {
    const state = run([
      send('a', 'hi'),
      start('a', 'cA'),
      delta('a', 'Hel'),
      { type: 'new-chat' },
      { type: 'open', conversation: 'cA' },
    ]);
    const thread = activeThread(state);
    expect(thread.conversation).toBe('cA');
    expect(thread.loading).toBe(false);
    expect(thread.messages.at(-1)).toEqual({ role: 'assistant', text: 'Hel' });
    // The blank chat that was left is gone.
    expect(state.threads).toHaveLength(1);
  });

  it('answers two messages sent one after the other in one conversation, each in its place', () => {
    const state = run([
      send('a', 'first'),
      start('a', 'c1'),
      delta('a', 'A1 '),
      send('b', 'second'),
      start('b', 'c1'),
      delta('a', 'A2'),
      delta('b', 'B1'),
      done('a'),
      delta('b', ' B2'),
      done('b'),
    ]);
    const thread = activeThread(state);
    expect(thread.messages).toEqual([
      { role: 'user', text: 'first' },
      { role: 'assistant', text: 'A1 A2' },
      { role: 'user', text: 'second' },
      { role: 'assistant', text: 'B1 B2' },
    ]);
    expect(isAnswering(thread)).toBe(false);
  });

  it('takes a second message in a new chat only once the agent has named it', () => {
    const sent = run([send('a', 'first')]);
    expect(canSend(activeThread(sent))).toBe(false);
    expect(canSend(activeThread(run([start('a', 'c1')], sent)))).toBe(true);
    expect(canSend(activeThread(run([done('a')], sent)))).toBe(true);
  });

  it('does not take a message while the conversation is read', () => {
    const state = run([{ type: 'open', conversation: 'c1' }]);
    expect(canSend(activeThread(state))).toBe(false);
  });

  it('gives Try again to the call that failed, and leaves the other failure', () => {
    const failed = run([
      send('a', 'first'),
      start('a', 'c1'),
      send('b', 'second'),
      { type: 'failed', call: 'a', reason: 'key refused' },
      { type: 'failed', call: 'b', reason: 'timeout' },
    ]);
    expect(activeThread(failed).failures.map((f) => [f.call, f.message])).toEqual([
      ['a', 'first'],
      ['b', 'second'],
    ]);
    const retried = run([send('c', 'second', 'b')], failed);
    expect(activeThread(retried).failures.map((f) => f.call)).toEqual(['a']);
    expect(isAnswering(activeThread(retried))).toBe(true);
  });

  it('keeps a failure in the background until the person has seen it', () => {
    const state = run([
      send('a', 'hi'),
      start('a', 'cA'),
      { type: 'new-chat' },
      { type: 'failed', call: 'a', reason: 'key refused' },
    ]);
    expect(threadOf(state, 'cA')?.failures).toHaveLength(1);
    const seen = run([{ type: 'open', conversation: 'cA' }], state);
    expect(activeThread(seen).failures).toHaveLength(1);
    // Leaving it again lets it go: the failure was shown.
    const left = run([{ type: 'new-chat' }], seen);
    expect(threadOf(left, 'cA')).toBeUndefined();
  });

  it('lets go of every answer when all chats are deleted, and ignores what they still say', () => {
    const state = run([
      send('a', 'hi'),
      start('a', 'cA'),
      { type: 'new-chat' },
      send('b', 'hi'),
      start('b', 'cB'),
      { type: 'deleted-all' },
    ]);
    expect(state.threads).toHaveLength(1);
    expect(activeThread(state).messages).toEqual([]);
    expect(answeringConversations(state).size).toBe(0);
    expect(chatReducer(state, delta('a', 'late'))).toBe(state);
    expect(chatReducer(state, done('b'))).toBe(state);
  });

  it('drops the thread of a deleted conversation and opens a new chat when it was open', () => {
    const state = run([
      send('a', 'hi'),
      start('a', 'cA'),
      done('a'),
      { type: 'deleted', conversation: 'cA' },
    ]);
    expect(threadOf(state, 'cA')).toBeUndefined();
    expect(activeThread(state).conversation).toBe('');
  });

  it('keeps an answering thread when the agent’s list does not have it yet', () => {
    const state = run([
      send('a', 'hi'),
      start('a', 'cA'),
      { type: 'new-chat' },
      { type: 'reloaded', conversations: [] },
    ]);
    expect(threadOf(state, 'cA')).toBeDefined();
  });
});

describe('threadRows', () => {
  const user = { role: 'user', text: 'hi' } as const;
  const answer = { role: 'assistant', text: 'Let me look.' } as const;
  const tool = (text: string) => ({ role: 'tool', text }) as const;

  it('puts tool lines in a row into one row and leaves a lone line and the messages as they are', () => {
    const messages = [
      user,
      tool('Grep time tracker'),
      tool('Read week.md'),
      tool('LS reports'),
      answer,
      tool('Read notes.txt'),
      answer,
      tool('Read a.md'),
      tool('Read b.md'),
    ];
    expect(threadRows(messages)).toEqual([
      { kind: 'message', index: 0, message: user },
      {
        kind: 'tools',
        first: 1,
        last: 3,
        lines: ['Grep time tracker', 'Read week.md', 'LS reports'],
      },
      { kind: 'message', index: 4, message: answer },
      { kind: 'message', index: 5, message: tool('Read notes.txt') },
      { kind: 'message', index: 6, message: answer },
      { kind: 'tools', first: 7, last: 8, lines: ['Read a.md', 'Read b.md'] },
    ]);
  });

  it('keeps every line of the thread: the rows only show them together', () => {
    const state = run([
      send('a', 'hi'),
      start('a', 'c1'),
      { type: 'tool', call: 'a', line: 'Grep time tracker' },
      { type: 'tool', call: 'a', line: 'Read week.md' },
    ]);
    const thread = activeThread(state);
    expect(thread.messages).toHaveLength(3);
    // The run ends on the newest line, which is the one that moves while the answer goes on.
    expect(threadRows(thread.messages).at(-1)).toMatchObject({ kind: 'tools', last: 2 });
    expect(isMoving(thread, 2)).toBe(true);
  });
});
