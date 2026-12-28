import { expect, it } from 'vitest';
import { kindNoun, pathLabel, tabLabel } from '../src/ui/memory-text';

it('names the list a page belongs to by its space and its tab', () => {
  expect(pathLabel({ kind: 'product', space: 'work' })).toBe('Work · Products');
  expect(pathLabel({ kind: 'person', space: 'personal' })).toBe('Personal · People');
  // A page whose thing is not known yet belongs to Memory.
  expect(pathLabel(undefined)).toBe('Memory');
});

it('names a thing of a kind the page has no name for by the kind, with a capital', () => {
  expect(kindNoun('code_repository', 'work')).toBe('Code repository');
});

it.each([
  ['repository', 'Repositories'],
  ['code_repository', 'Code repositories'],
  ['ritual', 'Rituals'],
  ['holiday', 'Holidays'],
  ['branch', 'Branches'],
  ['inbox', 'Inboxes'],
  ['process', 'Processes'],
  ['news', 'News'],
  ['quiz', 'Quizzes'],
  ['child', 'Children'],
  ['contact_person', 'Contact people'],
  ['criterion', 'Criteria'],
  ['analysis', 'Analyses'],
  ['index', 'Indexes'],
  ['status', 'Statuses'],
  ['alias', 'Aliases'],
  ['canvas', 'Canvases'],
  ['code_alias', 'Code aliases'],
  ['data', 'Data'],
  ['customer_data', 'Customer data'],
  ['information', 'Information'],
  ['media', 'Media'],
])('labels the tab of the kind %s the page has no name for as %s', (kind, label) => {
  expect(tabLabel(kind, 'work')).toBe(label);
});
