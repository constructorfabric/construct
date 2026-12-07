import { differenceInCalendarDays } from 'date-fns';

/** How long ago a suggestion was seen, in the steps the list is cut by. */
export type SuggestionAge = 'hour' | 'today' | 'yesterday' | 'earlier';

export const ageOrder: readonly SuggestionAge[] = ['hour', 'today', 'yesterday', 'earlier'];

const hour = 3_600_000;

/** The step of a time: the last hour, the rest of today, yesterday, or before that. */
export function ageOf(time: string, now: Date): SuggestionAge {
  const at = new Date(time);
  if (Number.isNaN(at.getTime())) {
    return 'earlier';
  }
  if (now.getTime() - at.getTime() < hour) {
    return 'hour';
  }
  const days = differenceInCalendarDays(now, at);
  if (days <= 0) {
    return 'today';
  }
  return days === 1 ? 'yesterday' : 'earlier';
}

/** The suggestions cut into steps of age, newest step first, each in the order it came; a step with none is left out. */
export function ageGroups<T extends { readonly time: string }>(
  items: readonly T[],
  now: Date,
): readonly { readonly age: SuggestionAge; readonly items: readonly T[] }[] {
  return ageOrder
    .map((age) => ({ age, items: items.filter((item) => ageOf(item.time, now) === age) }))
    .filter((group) => group.items.length > 0);
}
