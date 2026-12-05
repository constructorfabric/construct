import { describe, expect, it } from 'vitest';
import {
  canReply,
  closeLine,
  dismissLine,
  failureWhileNew,
  groupOf,
  groupSuggestions,
  isSuggestionId,
  newCount,
  parseDismissReply,
  parseSuggestionsReply,
  replyLine,
  chooseLine,
  isOptionId,
  withReplying,
} from '../src/suggestions-protocol';
import type { Suggestion } from '../src/suggestions-protocol';

const one = (state: string, id = '00000000000000aa', run?: unknown) => ({
  id,
  kind: 'request',
  from: 'Anna',
  what: 'Send the numbers',
  line: 'Construct would send them.',
  source: 'claude-code',
  session: 's1',
  time: '2026-12-05T10:00:00Z',
  quote: 'Please send the Q3 numbers',
  choices: [
    { id: 'dismiss', label: 'Dismiss', does: 'Hides it.' },
    { id: 'do_it', label: 'Do it', does: 'Runs it.' },
  ],
  state,
  ...(run === undefined ? {} : { run }),
});

function read(...suggestions: unknown[]): readonly Suggestion[] {
  const parsed = parseSuggestionsReply(JSON.stringify({ suggestions }));
  if (!parsed.ok) {
    throw new Error(parsed.error);
  }
  return parsed.suggestions;
}

describe('the suggestions reply', () => {
  it('is read with its options, and no links when the agent sends none', () => {
    const result = parseSuggestionsReply(JSON.stringify({ suggestions: [one('open')] }));
    expect(result.ok).toBe(true);
    if (result.ok) {
      expect(result.suggestions[0]).toMatchObject({ from: 'Anna', state: 'open', links: [] });
      expect(result.suggestions[0]?.choices).toHaveLength(2);
    }
  });

  it('keeps the links the agent sends and drops malformed ones', () => {
    const withLinks = { ...one('open'), links: [{ id: 'f1', name: 'Q3' }, { id: 2 }, 'x'] };
    const result = parseSuggestionsReply(JSON.stringify({ suggestions: [withLinks] }));
    expect(result.ok && result.suggestions[0]?.links).toEqual([{ id: 'f1', name: 'Q3' }]);
  });

  it('gives the error of the agent as it is', () => {
    expect(parseSuggestionsReply('{"error":"suggestions are not available"}')).toEqual({
      ok: false,
      error: 'suggestions are not available',
    });
  });

  it('refuses a suggestion with a state it does not know', () => {
    expect(() => parseSuggestionsReply(JSON.stringify({ suggestions: [one('lost')] }))).toThrow();
    expect(() => parseSuggestionsReply('{"nothing":1}')).toThrow();
    // A run is not a state of the suggestion: the agent keeps it beside the state.
    expect(() =>
      parseSuggestionsReply(JSON.stringify({ suggestions: [one('running')] })),
    ).toThrow();
  });

  it('keeps the status of a run, and no run for one the agent does not describe', () => {
    const [failed, plain, odd] = read(
      one('open', '1', { option: 'do_it', status: 'failed', message: 'stopped by the person' }),
      one('open', '2'),
      one('open', '3', { status: 'lost' }),
    );
    expect(failed?.run).toEqual({ status: 'failed', message: 'stopped by the person' });
    expect(plain?.run).toBeNull();
    expect(odd?.run).toBeNull();
  });
});

describe('the dismiss reply', () => {
  it('is ok with the changed suggestion and an error otherwise', () => {
    expect(parseDismissReply(JSON.stringify({ suggestion: one('dismissed') }))).toEqual({
      ok: true,
    });
    expect(parseDismissReply('{"error":"no open suggestion has this id"}')).toEqual({
      ok: false,
      error: 'no open suggestion has this id',
    });
  });
});

describe('the page model', () => {
  it('groups new first, then running, done and dismissed, and skips empty groups', () => {
    const groups = groupSuggestions(
      read(one('dismissed', '1'), one('open', '2'), one('closed', '3'), one('open', '4')),
    );
    expect(groups.map((g) => g.group)).toEqual(['new', 'done', 'dismissed']);
    expect(groups[0]?.items.map((s) => s.id)).toEqual(['2', '4']);
    expect(groupSuggestions([])).toEqual([]);
  });

  it('puts an open suggestion by its run: running, done, or new again after a failure', () => {
    const [none, running, done, failed, closed, dismissed] = read(
      one('open', '1'),
      one('open', '2', { status: 'running' }),
      one('open', '3', { status: 'done', message: 'Sent.' }),
      one('open', '4', { status: 'failed', message: 'no folder' }),
      one('closed', '5', { status: 'done' }),
      one('dismissed', '6', { status: 'failed' }),
    );
    expect([none, running, done, failed, closed, dismissed].map((s) => s && groupOf(s))).toEqual([
      'new',
      'running',
      'done',
      'new',
      'done',
      'dismissed',
    ]);
  });

  it('counts only the new ones, for the sidebar', () => {
    const all = read(
      one('open', '1'),
      one('open', '2', { status: 'running' }),
      one('open', '3', { status: 'failed', message: 'x' }),
      one('closed', '4'),
      one('dismissed', '5'),
    );
    expect(newCount(all)).toBe(2);
    expect(newCount([])).toBe(0);
  });

  it('tells a failed Dismiss only while its suggestion is still new', () => {
    const failure = { id: '1', reason: 'not available' };
    const stillNew = read(one('open', '1'), one('open', '2'));
    expect(failureWhileNew(stillNew, failure)).toBe(failure);
    // Failed run: back among the new ones, so the failure still has a card to sit on.
    expect(
      failureWhileNew(read(one('open', '1', { status: 'failed', message: 'x' })), failure),
    ).toBe(failure);
    // The suggestion moved on another way, or is gone, or nothing failed.
    for (const moved of [
      read(one('closed', '1')),
      read(one('dismissed', '1')),
      read(one('open', '1', { status: 'running' })),
      read(one('open', '2')),
      [],
    ]) {
      expect(failureWhileNew(moved, failure)).toBeNull();
    }
    expect(failureWhileNew(stillNew, null)).toBeNull();
  });

  it('puts only an id of the agent’s shape in a command', () => {
    expect(isSuggestionId('00000000000000aa')).toBe(true);
    expect(isSuggestionId('aa; settings-set')).toBe(false);
    expect(isSuggestionId(7)).toBe(false);
    expect(dismissLine('00000000000000aa')).toBe('suggestion-dismiss 00000000000000aa');
  });

  it('puts a close in a command by id, and a reply as one JSON line whatever it holds', () => {
    expect(closeLine('00000000000000aa')).toBe('suggestion-close 00000000000000aa');
    const line = replyLine('00000000000000aa', 'Yes,\nthen send it\nto "Tom"');
    expect(line.includes('\n')).toBe(false);
    expect(JSON.parse(line.slice('suggestion-reply '.length))).toEqual({
      id: '00000000000000aa',
      reply: 'Yes,\nthen send it\nto "Tom"',
    });
  });

  it('puts an option in a command: Add as my item by its own, any other as one JSON line', () => {
    expect(chooseLine('00000000000000aa', 'add_item')).toBe('suggestion-add-item 00000000000000aa');
    expect(chooseLine('00000000000000aa', 'do_it')).toBe(
      'suggestion-run {"id":"00000000000000aa","option":"do_it"}',
    );
    expect(['do_it', 'create_task', 'add_item'].every(isOptionId)).toBe(true);
    for (const option of ['', 'Do it', 'do it\nsettings-get', '1x', 'a'.repeat(40), 7, undefined]) {
      expect(isOptionId(option)).toBe(false);
    }
  });

  it('keeps the final message of a done run', () => {
    const [done] = read(one('open', '1', { status: 'done', message: 'The deck is ready.' }));
    expect(done?.run).toEqual({ status: 'done', message: 'The deck is ready.' });
  });

  it('lets the person reply and close only an open suggestion whose run is done', () => {
    const all = read(
      one('open', '1', { status: 'done', message: 'x' }),
      one('open', '2', { status: 'running' }),
      one('open', '3', { status: 'failed', message: 'x' }),
      one('open', '4'),
      one('closed', '5', { status: 'done', message: 'x' }),
      one('dismissed', '6', { status: 'done', message: 'x' }),
    );
    expect(all.map(canReply)).toEqual([true, false, false, false, false, false]);
  });

  it('shows a suggestion as running, with no message, while its reply is answered', () => {
    const all = read(
      one('open', '1', { status: 'done', message: 'The old final message.' }),
      one('open', '2', { status: 'done', message: 'Another.' }),
    );
    const shown = withReplying(all, new Set(['1']));
    expect(shown[0]?.run).toEqual({ status: 'running', message: '' });
    expect(groupOf(shown[0] as Suggestion)).toBe('running');
    expect(shown[1]).toBe(all[1]);
    expect(canReply(shown[0] as Suggestion)).toBe(false);
  });

  it('shows a suggestion with no run yet as running while its first run is answered', () => {
    const all = read(one('open', '1'), one('open', '2'));
    const shown = withReplying(all, new Set(['1']));
    expect(groupOf(shown[0] as Suggestion)).toBe('running');
    expect(groupOf(shown[1] as Suggestion)).toBe('new');
  });
});
