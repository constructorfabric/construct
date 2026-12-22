import { describe, expect, it } from 'vitest';
import { isEmail, isFeedbackDraft } from '../src/feedback-draft';

const draft = {
  text: 'The tracker is slow.',
  liked: false,
  contact: true,
  email: 'ada@example.com',
  shot: true,
  marks: [
    { kind: 'highlight', x: 10, y: 20, w: 30, h: 15 },
    { kind: 'crop', x: 0, y: 0, w: 80, h: 90 },
    {
      kind: 'pen',
      points: [
        [1, 2],
        [3, 4],
      ],
    },
  ],
};

describe('isFeedbackDraft', () => {
  it('takes a draft with every kind of mark', () => {
    expect(isFeedbackDraft(draft)).toBe(true);
  });

  it.each([
    ['null', null],
    ['a like that is no boolean', { ...draft, liked: 'yes' }],
    ['no email', { ...draft, email: undefined }],
    ['a mark of another kind', { ...draft, marks: [{ kind: 'arrow', x: 1, y: 1, w: 1, h: 1 }] }],
    ['a box past the picture', { ...draft, marks: [{ kind: 'crop', x: 0, y: 0, w: 101, h: 5 }] }],
    ['a stroke point that is no pair', { ...draft, marks: [{ kind: 'pen', points: [[1]] }] }],
    ['too many marks', { ...draft, marks: Array.from({ length: 201 }, () => draft.marks[0]) }],
  ])('refuses %s', (_name, value) => {
    expect(isFeedbackDraft(value)).toBe(false);
  });
});

describe('isEmail', () => {
  it.each(['ada@example.com', ' ada.l@mail.example.org '])('takes %j', (value) => {
    expect(isEmail(value)).toBe(true);
  });

  it.each(['', 'ada', 'ada@example', '@example.com', 'ada @example.com'])('refuses %j', (value) => {
    expect(isEmail(value)).toBe(false);
  });
});
