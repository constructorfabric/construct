import { describe, expect, it } from 'vitest';
import {
  canReply,
  closeLine,
  dismissLine,
  failureWhileNew,
  followUp,
  groupOf,
  groupSuggestions,
  isSuggestionId,
  newCount,
  parseDismissReply,
  parsePreviewReply,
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
    expect(failed?.run).toEqual({
      status: 'failed',
      message: 'stopped by the person',
      option: 'do_it',
      folder: '',
      skills: [],
    });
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
  it('groups new first, then running and done, keeps empty tabs and drops dismissed ones', () => {
    const groups = groupSuggestions(
      read(one('dismissed', '1'), one('open', '2'), one('closed', '3'), one('open', '4')),
    );
    expect(groups.map((g) => g.group)).toEqual(['new', 'running', 'done']);
    expect(groups.map((g) => g.items.map((s) => s.id))).toEqual([['2', '4'], [], ['3']]);
    expect(groupSuggestions([]).map((g) => g.items.length)).toEqual([0, 0, 0]);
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
      null,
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
    expect(done?.run).toEqual({
      status: 'done',
      message: 'The deck is ready.',
      option: '',
      folder: '',
      skills: [],
    });
  });

  it('reads the skills of a run, empty when the agent names none', () => {
    const [named, none, odd] = read(
      one('open', '1', { status: 'done', skills: ['review', 'slides', '', 7] }),
      one('open', '2', { status: 'done' }),
      one('open', '3', { status: 'done', skills: 'review' }),
    );
    expect(named?.run?.skills).toEqual(['review', 'slides']);
    expect(none?.run?.skills).toEqual([]);
    expect(odd?.run?.skills).toEqual([]);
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
    expect(shown[0]?.run).toMatchObject({ status: 'running', message: '' });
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

describe('what Construct knows of the work, and its task', () => {
  const made = {
    option: 'create_task',
    status: 'done',
    message: 'Made the task.',
    folder: '/work/atlas',
  };
  const withTask = (extra: unknown = {}) => ({
    ...one('open', '1', made),
    choices: [
      { id: 'do_it', label: 'Do it', does: 'Runs it.' },
      { id: 'implement', label: 'Implement it', does: 'Does the work of the task.' },
      { id: 'dismiss', label: 'Dismiss', does: 'Hides it.' },
    ],
    task: { id: 'PRJ-9', link: 'https://tracker.example/issue/PRJ-9' },
    ...(extra as object),
  });

  it('has no facts and no task when the agent sends none', () => {
    const [bare] = read(one('open'));
    expect(bare?.facts).toEqual([]);
    expect(bare?.task).toBeNull();
  });

  it('keeps the facts the agent sends, whatever their kind, and drops malformed ones', () => {
    const [s] = read({
      ...one('open'),
      facts: [
        { kind: 'project', name: 'Atlas', link: 'https://github.com/acme/atlas' },
        { kind: 'anything new', name: 'Whatever it is' },
        { kind: 'person', name: 'Anna', link: 'javascript:alert(1)' },
        { kind: '', name: 'no kind' },
        { kind: 'project', name: ' ' },
        { kind: 'project' },
        'x',
        7,
      ],
    });
    expect(s?.facts).toEqual([
      { kind: 'project', name: 'Atlas', link: 'https://github.com/acme/atlas' },
      { kind: 'anything new', name: 'Whatever it is', link: '' },
      // A link that is no web address is never kept, so it is never opened.
      { kind: 'person', name: 'Anna', link: '' },
    ]);
  });

  it('reads the task, its link only when it is a web address', () => {
    const [a, b, c, d] = read(
      withTask(),
      withTask({ task: { id: '#12', link: 'file:///etc/passwd' } }),
      withTask({ task: { id: ' ' } }),
      withTask({ task: 'PRJ-9' }),
    );
    expect(a?.task).toEqual({ id: 'PRJ-9', link: 'https://tracker.example/issue/PRJ-9' });
    expect(b?.task).toEqual({ id: '#12', link: '' });
    expect(c?.task).toBeNull();
    expect(d?.task).toBeNull();
  });

  it('keeps the option and the folder of a run', () => {
    const [s] = read(withTask());
    expect(s?.run).toEqual({ ...made, skills: [] });
  });

  it('goes on with Implement it after a run that made the task, and only then', () => {
    const [a, running, failed, implemented, noTask, closed, noOption] = read(
      withTask(),
      withTask({ run: { ...made, status: 'running' } }),
      withTask({ run: { ...made, status: 'failed', message: 'x' } }),
      withTask({ run: { ...made, option: 'implement' } }),
      withTask({ task: undefined }),
      withTask({ state: 'closed' }),
      withTask({
        choices: [{ id: 'do_it', label: 'Do it', does: 'Runs it.' }],
      }),
    );
    expect(a && followUp(a)?.id).toBe('implement');
    expect(a && groupOf(a)).toBe('done');
    // Not while a run is going, not after a failure (the card is new again, with its options),
    // not after Implement it itself, not with no task, not for a closed card.
    for (const other of [running, failed, implemented, noTask, closed, noOption]) {
      expect(other && followUp(other)).toBeNull();
    }
    expect(failed && groupOf(failed)).toBe('new');
  });

  it('sends Implement it as a run of that option', () => {
    expect(chooseLine('00000000000000aa', 'implement')).toBe(
      'suggestion-run {"id":"00000000000000aa","option":"implement"}',
    );
    expect(isOptionId('implement')).toBe(true);
  });

  it('keeps the option and the folder of a run while a reply to it goes on', () => {
    const all = read(withTask());
    const [shown] = withReplying(all, new Set(['1']));
    expect(shown?.run).toEqual({
      status: 'running',
      message: '',
      option: 'create_task',
      folder: '/work/atlas',
      skills: [],
    });
  });

  it('reads where the preview says the run would work, and none when it says nothing', () => {
    const uses = { skills: [], preferences: [] };
    expect(parsePreviewReply(JSON.stringify({ uses, folder: '/w/atlas', generic: false }))).toEqual(
      { ok: true, uses, place: { folder: '/w/atlas', generic: false } },
    );
    expect(parsePreviewReply(JSON.stringify({ uses, folder: '/home/x', generic: true }))).toEqual({
      ok: true,
      uses,
      place: { folder: '/home/x', generic: true },
    });
    expect(parsePreviewReply(JSON.stringify({ uses }))).toEqual({ ok: true, uses, place: null });
    expect(parsePreviewReply(JSON.stringify({ uses, folder: '' }))).toEqual({
      ok: true,
      uses,
      place: null,
    });
  });
});
