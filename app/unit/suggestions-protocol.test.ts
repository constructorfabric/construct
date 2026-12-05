import { describe, expect, it } from 'vitest';
import {
  dismissLine,
  groupByState,
  isSuggestionId,
  orderedChoices,
  parseDismissReply,
  parseSuggestionsReply,
} from '../src/suggestions-protocol';

const one = (state: string, id = '00000000000000aa') => ({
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
});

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
    const parsed = parseSuggestionsReply(
      JSON.stringify({
        suggestions: [
          one('dismissed', '1'),
          one('open', '2'),
          one('closed', '3'),
          one('open', '4'),
        ],
      }),
    );
    if (!parsed.ok) throw new Error('not ok');
    const groups = groupByState(parsed.suggestions);
    expect(groups.map((g) => g.state)).toEqual(['open', 'closed', 'dismissed']);
    expect(groups[0]?.items.map((s) => s.id)).toEqual(['2', '4']);
  });

  it('puts Dismiss last among the options', () => {
    const choices = one('open').choices;
    expect(orderedChoices(choices).map((c) => c.id)).toEqual(['do_it', 'dismiss']);
  });

  it('puts only an id of the agent’s shape in a command', () => {
    expect(isSuggestionId('00000000000000aa')).toBe(true);
    expect(isSuggestionId('aa; settings-set')).toBe(false);
    expect(isSuggestionId(7)).toBe(false);
    expect(dismissLine('00000000000000aa')).toBe('suggestion-dismiss 00000000000000aa');
  });
});
