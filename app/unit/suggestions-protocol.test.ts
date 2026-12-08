import { describe, expect, it } from 'vitest';
import {
  canClose,
  canInstruct,
  canReply,
  closeLine,
  dismissLine,
  failureWhileNew,
  followUp,
  groupOf,
  groupSuggestions,
  hasSession,
  instructLine,
  isSuggestionId,
  latestStep,
  mergeProgress,
  newCount,
  parseDismissReply,
  parseInstructReply,
  parsePreviewReply,
  previewLine,
  parseProgressReply,
  parseSessionReply,
  parseSuggestionsReply,
  parseTimeCardReply,
  progressLine,
  replyLine,
  sessionLine,
  timeCardLine,
  timeCardOf,
  LOG_TIME_OPTION,
  TIME_TRACKER_SOURCE,
  chooseLine,
  isOptionId,
  withReplying,
} from '../src/suggestions-protocol';
import type { ProgressEntry, RunProgress, Suggestion } from '../src/suggestions-protocol';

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
      began: false,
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
    const [none, running, done, failed, closed, replying, dismissed] = read(
      one('open', '1'),
      one('open', '2', { status: 'running' }),
      one('open', '3', { status: 'done', message: 'Sent.' }),
      one('open', '4', { status: 'failed', message: 'no folder' }),
      one('closed', '5', { status: 'done' }),
      one('closed', '6', { status: 'running' }),
      one('dismissed', '7', { status: 'failed' }),
    );
    expect(
      [none, running, done, failed, closed, replying, dismissed].map((s) => s && groupOf(s)),
    ).toEqual(['new', 'running', 'done', 'new', 'done', 'running', null]);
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
      began: false,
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

  it('lets the person reply to an open suggestion whose run is done, and close only that one', () => {
    const all = read(
      one('open', '1', { status: 'done', message: 'x' }),
      one('open', '2', { status: 'running' }),
      one('open', '3', { status: 'failed', message: 'x' }),
      one('open', '4'),
      one('closed', '5', { status: 'done', message: 'x' }),
      one('dismissed', '6', { status: 'done', message: 'x' }),
    );
    expect(all.map(canReply)).toEqual([true, false, false, false, true, false]);
    expect(all.map(canClose)).toEqual([true, false, false, false, false, false]);
  });

  it('lets the person reply to a closed suggestion only when its run is done', () => {
    const all = read(
      one('closed', '1', { status: 'done', message: 'x' }),
      one('closed', '2', { status: 'running' }),
      one('closed', '3', { status: 'failed', message: 'x', began: true }),
      one('closed', '4'),
      one('dismissed', '5', { status: 'done', message: 'x' }),
    );
    expect(all.map(canReply)).toEqual([true, false, false, false, false]);
  });

  it('shows a closed suggestion in progress while a reply to it is answered, then done again', () => {
    const all = read(one('closed', '1', { status: 'done', message: 'The old final message.' }));
    expect(groupOf(all[0] as Suggestion)).toBe('done');
    const [replying] = withReplying(all, new Set(['1']));
    expect(replying?.run).toMatchObject({ status: 'running', message: '' });
    expect(groupOf(replying as Suggestion)).toBe('running');
    expect(canReply(replying as Suggestion)).toBe(false);
    // What the agent lists while it runs, and after it: the same state, with the new message.
    const [going, again] = read(
      one('closed', '3', { status: 'running' }),
      one('closed', '4', { status: 'done', message: 'The new final message.' }),
    );
    expect([going, again].map((s) => s && groupOf(s))).toEqual(['running', 'done']);
    expect(again?.run?.message).toBe('The new final message.');
    // A closed suggestion with no run (kept in Memory) is done, and has no reply.
    const [kept] = read(one('closed', '2'));
    expect(groupOf(kept as Suggestion)).toBe('done');
    expect(canReply(kept as Suggestion)).toBe(false);
  });

  it('lets the person reply to a run that failed only when the agent had started', () => {
    const all = read(
      one('open', '1', { status: 'failed', message: 'Stopped', began: true }),
      one('open', '2', { status: 'failed', message: 'Claude Code is not installed', began: false }),
      // An older agent says nothing of it: no reply to a failure.
      one('open', '3', { status: 'failed', message: 'Stopped' }),
      one('open', '4', { status: 'failed', message: 'x', began: 'yes' }),
      one('dismissed', '5', { status: 'failed', message: 'Stopped', began: true }),
    );
    expect(all.map(canReply)).toEqual([true, false, false, false, false]);
    // Closing with the reply is for a finished run only.
    expect(all.map(canClose)).toEqual([false, false, false, false, false]);
    expect(all.map(hasSession)).toEqual([true, false, false, false, true]);
    const done = read(one('open', '6', { status: 'done', message: 'x' }));
    expect(done.map(canClose)).toEqual([true]);
  });

  it('keeps what is known of the session of a run that is shown as replied to', () => {
    const all = read(one('open', '1', { status: 'failed', message: 'Stopped', began: true }));
    const [shown] = withReplying(all, new Set(['1']));
    expect(shown?.run).toMatchObject({ status: 'running', began: true });
  });

  it('puts what the person typed in a run command as one JSON line whatever it holds', () => {
    const line = instructLine('00000000000000aa', 'Fix it,\nthen "push"');
    expect(line.includes('\n')).toBe(false);
    expect(line.startsWith('suggestion-run ')).toBe(true);
    expect(JSON.parse(line.slice('suggestion-run '.length))).toEqual({
      id: '00000000000000aa',
      option: 'instruct',
      instruction: 'Fix it,\nthen "push"',
    });
  });

  it('asks for the preview with the words typed so far only when there are some', () => {
    expect(previewLine('00000000000000aa', 'do_it')).toBe(
      'suggestion-preview {"id":"00000000000000aa","option":"do_it"}',
    );
    const line = previewLine('00000000000000aa', 'instruct', 'Fix "it"\nnow');
    expect(line.includes('\n')).toBe(false);
    expect(JSON.parse(line.slice('suggestion-preview '.length))).toEqual({
      id: '00000000000000aa',
      option: 'instruct',
      instruction: 'Fix "it"\nnow',
    });
  });

  it('reads whether the run of an instruction ended in failure', () => {
    const answer = (run: unknown): string =>
      JSON.stringify({ suggestion: { id: '00000000000000aa', run } });
    expect(parseInstructReply(answer({ status: 'done', message: 'ok' }))).toEqual({
      ok: true,
      failed: false,
    });
    expect(parseInstructReply(answer({ status: 'failed', message: 'No claude' }))).toEqual({
      ok: true,
      failed: true,
    });
    expect(parseInstructReply('{"error":"an instruction is needed"}')).toEqual({
      ok: false,
      error: 'an instruction is needed',
    });
  });

  it('lets the person say what to do only about a new suggestion with nothing to run', () => {
    const bare = [
      { id: 'add_item', label: 'Add as my item', does: 'Keeps it.' },
      { id: 'dismiss', label: 'Dismiss', does: 'Hides it.' },
    ];
    const none = { ...one('open', '1'), choices: bare };
    const all = read(
      none,
      { ...none, id: '2', run: { status: 'failed', message: 'x' } },
      { ...none, id: '3', run: { status: 'running' } },
      { ...none, id: '4', run: { status: 'done', message: 'x' } },
      { ...none, id: '5', state: 'closed' },
      { ...none, id: '6', state: 'dismissed' },
      one('open', '7'),
      {
        ...none,
        id: '8',
        choices: [...bare, { id: 'implement', label: 'Implement it', does: '' }],
      },
      // A run that failed after the agent started is gone on with by a reply, as any run is.
      { ...none, id: '9', run: { status: 'failed', message: 'Stopped', began: true } },
    );
    expect(all.map(canInstruct)).toEqual([
      true,
      true,
      false,
      false,
      false,
      false,
      false,
      false,
      false,
    ]);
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
    expect(s?.run).toEqual({ ...made, skills: [], began: false });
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
      began: false,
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

describe('the steps of a run', () => {
  const entry = (
    seq: number,
    text: string,
    kind: ProgressEntry['kind'] = 'tool',
  ): ProgressEntry => ({
    seq,
    kind,
    text,
  });
  const progress = (
    entries: readonly ProgressEntry[],
    over: Partial<RunProgress> = {},
  ): RunProgress => ({
    running: true,
    session: 's1',
    last: entries.at(-1)?.seq ?? 0,
    entries,
    ...over,
  });
  const id = '00000000000000aa';

  it('asks for the entries after the last one it has, with an id of the agent’s shape', () => {
    expect(progressLine(id, 0)).toBe(`suggestion-progress {"id":"${id}","after":0}`);
    expect(progressLine(id, 41)).toBe(`suggestion-progress {"id":"${id}","after":41}`);
  });

  it('reads the entries of a reply, and leaves out what it cannot read', () => {
    const line = JSON.stringify({
      running: true,
      session: 's1',
      last: 4,
      entries: [
        { seq: 1, kind: 'text', text: 'I will read the readme.' },
        { seq: 2, kind: 'tool', text: 'Reading README.md' },
        { seq: 3, kind: 'reply', text: '' },
        { seq: 0, kind: 'tool', text: 'no number' },
        { seq: 1.5, kind: 'tool', text: 'a fraction' },
        { seq: 5, kind: 'thinking', text: 'a kind it does not know' },
        { seq: 6, kind: 'tool' },
        'a string',
        null,
      ],
    });
    expect(parseProgressReply(line)).toEqual({
      ok: true,
      running: true,
      session: 's1',
      last: 4,
      entries: [
        { seq: 1, kind: 'text', text: 'I will read the readme.' },
        { seq: 2, kind: 'tool', text: 'Reading README.md' },
        { seq: 3, kind: 'reply', text: '' },
        { seq: 6, kind: 'tool', text: '' },
      ],
    });
  });

  it('takes the answer of an older agent as an error, and a reply that is no progress as a failure', () => {
    expect(
      parseProgressReply('{"error":"unknown command","command":"suggestion-progress"}'),
    ).toEqual({ ok: false, error: 'unknown command' });
    expect(parseProgressReply('{"error":"no suggestion has this id"}')).toEqual({
      ok: false,
      error: 'no suggestion has this id',
    });
    expect(() => parseProgressReply('{"running":true}')).toThrow();
    expect(() => parseProgressReply('{"entries":[]}')).toThrow();
    expect(() => parseProgressReply('[]')).toThrow();
  });

  it('adds the new entries to the ones it has, once each', () => {
    const have = progress([entry(1, 'Reading a'), entry(2, 'Reading b')]);
    const merged = mergeProgress(
      have,
      progress([entry(3, 'Reading c')], { last: 3, running: false }),
    );
    expect(merged.entries.map((e) => e.seq)).toEqual([1, 2, 3]);
    expect(merged.running).toBe(false);
    // The same entries again add nothing.
    expect(
      mergeProgress(merged, progress([entry(2, 'Reading b'), entry(3, 'Reading c')], { last: 3 }))
        .entries,
    ).toHaveLength(3);
    // Nothing new: what it has stays.
    expect(mergeProgress(have, progress([], { last: 2 })).entries).toEqual(have.entries);
  });

  it('starts over for another session, and for an agent that has started over', () => {
    const have = progress([entry(1, 'old'), entry(2, 'old too')], { session: 'old' });
    const other = mergeProgress(have, progress([entry(1, 'new')], { session: 'new' }));
    expect(other.entries.map((e) => e.text)).toEqual(['new']);
    // The same session, but a latest number below what it had: the agent forgot, and began again.
    const restarted = mergeProgress(
      have,
      progress([entry(1, 'again')], { session: 'old', last: 1 }),
    );
    expect(restarted.entries.map((e) => e.text)).toEqual(['again']);
    // Nothing known yet.
    expect(mergeProgress(null, progress([entry(1, 'first')])).entries).toHaveLength(1);
  });

  it('keeps the most entries the agent keeps', () => {
    const many = Array.from({ length: 230 }, (_, at) => entry(at + 1, `step ${at + 1}`));
    const merged = mergeProgress(null, progress(many));
    expect(merged.entries).toHaveLength(200);
    expect(merged.entries[0]?.seq).toBe(31);
    expect(merged.last).toBe(230);
  });

  it('gives the latest step as one line for a row', () => {
    expect(latestStep(undefined)).toBeNull();
    expect(latestStep(progress([]))).toBeNull();
    expect(latestStep(progress([entry(1, 'Reading a'), entry(2, 'Running git push')]))).toBe(
      'Running git push',
    );
    // The first line of a text, and a mark of a reply is no step.
    expect(
      latestStep(
        progress([
          entry(1, 'Reading a'),
          entry(2, '\n  First line\nsecond', 'text'),
          entry(3, '', 'reply'),
        ]),
      ),
    ).toBe('First line');
    expect(latestStep(progress([entry(1, '', 'reply')]))).toBeNull();
  });
});

describe('where the last run left its session', () => {
  const id = '00000000000000aa';

  it('asks the agent about a suggestion by its id alone', () => {
    expect(sessionLine(id)).toBe(`suggestion-session {"id":"${id}"}`);
  });

  it('reads the session, whether Claude Code keeps it, the folder and the last message', () => {
    expect(
      parseSessionReply(
        '{"session":"0f8c-1","kept":true,"folder":"/Users/anna/atlas","last":"The script is ready."}',
      ),
    ).toEqual({
      ok: true,
      session: '0f8c-1',
      kept: true,
      folder: '/Users/anna/atlas',
      last: 'The script is ready.',
    });
    expect(parseSessionReply('{"session":"s","kept":false}')).toEqual({
      ok: true,
      session: 's',
      kept: false,
      folder: '',
      last: '',
    });
  });

  it('takes an error of the agent as one, and a reply that is no session as a failure', () => {
    expect(parseSessionReply('{"error":"this run has no session to continue"}')).toEqual({
      ok: false,
      error: 'this run has no session to continue',
    });
    expect(parseSessionReply('{"error":"unknown command"}')).toEqual({
      ok: false,
      error: 'unknown command',
    });
    expect(() => parseSessionReply('{"session":"s"}')).toThrow();
    expect(() => parseSessionReply('{"kept":true}')).toThrow();
  });
});

/** The suggestion Log my time as the agent keeps it: no quote, no session, a period it counts. */
const logMyTime = (
  state: string,
  id = '00000000000000bb',
  run?: unknown,
  outcome?: string,
  more: Record<string, unknown> = {},
) => ({
  id,
  kind: 'request',
  from: '',
  what: 'Submit spent time since 5 Dec 10:15',
  line: 'Puts the tracked time in your tracker.',
  source: 'time-tracker',
  session: '',
  time: '2026-12-08T09:00:00Z',
  quote: '',
  choices: [
    { id: 'dismiss', label: 'Dismiss', does: 'Hides it.' },
    { id: 'log_time', label: 'Submit it', does: 'Submits it.' },
  ],
  state,
  time_log: {
    since: '2026-12-05T09:15:00Z',
    until: '2026-12-08T09:00:00Z',
    ...(outcome === undefined ? {} : { outcome }),
    ...more,
  },
  ...(run === undefined ? {} : { run }),
});

describe('the suggestion Submit spent time', () => {
  it('is read with no quote and no session to go on in', () => {
    const [card] = read(logMyTime('open'));
    expect(card?.source).toBe(TIME_TRACKER_SOURCE);
    expect(card?.quote).toBe('');
    expect(card && hasSession(card)).toBe(false);
    expect(card?.choices.map((c) => c.id)).toContain(LOG_TIME_OPTION);
  });

  it('keeps how the last report of its run said it went, and only when it said it', () => {
    const outcomes = ['all', 'partly', 'nothing', 'unknown'];
    for (const outcome of outcomes) {
      const [card] = read(logMyTime('open', undefined, undefined, outcome));
      expect(card?.logged).toBe(outcome);
    }
    const [none] = read(logMyTime('open'));
    expect(none && 'logged' in none).toBe(false);
    const [odd] = read(logMyTime('open', undefined, undefined, 'most'));
    expect(odd && 'logged' in odd).toBe(false);
    // What the person looked at is no way a run ended: the card shows nothing of it.
    const [checked] = read(logMyTime('open', undefined, undefined, 'checked'));
    expect(checked && 'logged' in checked).toBe(false);
  });

  it('keeps the lines it would add and whether the period is unsure, and only when it says so', () => {
    const pending = [
      { ticket: 'PRJ-1', day: '2026-12-08', minutes: 40 },
      { ticket: 'PRJ-2', day: '2026-12-08', minutes: 20 },
    ];
    const [card] = read(
      logMyTime('open', undefined, undefined, 'unknown', { pending, unsure: true }),
    );
    expect(card?.pending).toEqual(pending);
    expect(card?.unsure).toBe(true);
    // A line that is not a ticket, a day and whole minutes is not kept; none at all is no list.
    const [odd] = read(
      logMyTime('open', undefined, undefined, undefined, {
        pending: [{ ticket: 'PRJ-1', day: '2026-12-08', minutes: 0 }, { ticket: 3 }, 'PRJ-1'],
        unsure: 'yes',
      }),
    );
    expect(odd && 'pending' in odd).toBe(false);
    expect(odd && 'unsure' in odd).toBe(false);
    const [plain] = read(logMyTime('open'));
    expect(plain && 'pending' in plain).toBe(false);
    expect(plain && 'unsure' in plain).toBe(false);
    const [other] = read(one('open'));
    expect(other && 'pending' in other).toBe(false);
  });

  it('runs its option for a period the person looked at like the option Submit it', () => {
    expect(isOptionId('log_checked')).toBe(true);
    expect(chooseLine('00000000000000b1', 'log_checked')).toBe(
      `suggestion-run ${JSON.stringify({ id: '00000000000000b1', option: 'log_checked' })}`,
    );
  });

  it('leaves the outcome out of any other suggestion', () => {
    const [card] = read(one('open'));
    expect(card && 'logged' in card).toBe(false);
  });

  it('stands in New, then In progress, then Done like any other card', () => {
    const done = { status: 'done', message: 'Logged 2 h on PRJ-1', session: '' };
    const running = { status: 'running', message: '', session: '' };
    const failed = { status: 'failed', message: 'no connector', session: '' };
    const all = read(
      logMyTime('open', '00000000000000b1'),
      logMyTime('open', '00000000000000b2', running),
      logMyTime('open', '00000000000000b3', done),
      logMyTime('open', '00000000000000b4', failed),
    );
    expect(all.map(groupOf)).toEqual(['new', 'running', 'done', 'new']);
    expect(newCount(all)).toBe(2);
  });

  it('is found by the button: the first one that is still on the page and not closed', () => {
    const done = { status: 'done', message: 'Logged', session: '' };
    const all = read(
      one('open', '00000000000000a1'),
      logMyTime('open', '00000000000000b2'),
      logMyTime('closed', '00000000000000b3', done),
      logMyTime('open', '00000000000000b4', done),
    );
    expect(timeCardOf(all)?.suggestion.id).toBe('00000000000000b2');
    expect(timeCardOf(all)?.group).toBe('new');
    // A closed one is out of the button's way: its report is not shown again.
    expect(timeCardOf(all.slice(2))?.suggestion.id).toBe('00000000000000b4');
    expect(timeCardOf(all.slice(2, 3))).toBeNull();
    const running = { status: 'running', message: '', session: '' };
    expect(timeCardOf(read(logMyTime('closed', '00000000000000b5', running)))?.group).toBe(
      'running',
    );
    expect(timeCardOf(read(one('open'), logMyTime('dismissed')))).toBeNull();
    expect(timeCardOf([])).toBeNull();
  });

  it('is asked for with one fixed line', () => {
    expect(timeCardLine).toBe('suggestion-time-card');
  });

  it('answers the button with its id and whether it already runs, or the line of why not', () => {
    const running = { status: 'running', message: '', session: '' };
    expect(parseTimeCardReply(JSON.stringify({ suggestion: logMyTime('open') }))).toEqual({
      ok: true,
      id: '00000000000000bb',
      running: false,
    });
    expect(
      parseTimeCardReply(JSON.stringify({ suggestion: logMyTime('open', undefined, running) })),
    ).toEqual({ ok: true, id: '00000000000000bb', running: true });
    expect(parseTimeCardReply('{"error":"Nothing to submit since 5 Dec 10:15"}')).toEqual({
      ok: false,
      error: 'Nothing to submit since 5 Dec 10:15',
    });
    expect(() => parseTimeCardReply('{"suggestion":{"id":"x y"}}')).toThrow();
    expect(() => parseTimeCardReply('{"nothing":1}')).toThrow();
  });
});
