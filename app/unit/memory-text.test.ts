import { expect, it } from 'vitest';
import { pathLabel } from '../src/ui/memory-text';

it('names the list a page belongs to by its space and its tab', () => {
  expect(pathLabel({ kind: 'product', space: 'work' })).toBe('Work · Products');
  expect(pathLabel({ kind: 'person', space: 'personal' })).toBe('Personal · People');
  // A page whose thing is not known yet belongs to Memory.
  expect(pathLabel(undefined)).toBe('Memory');
});
