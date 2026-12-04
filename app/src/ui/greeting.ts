import { t } from '../translation';

/** The greeting of the empty chat for an hour of the day, by name; without a name, the plain question. */
export function greeting(hour: number, name: string): string {
  if (name === '') {
    return t('EmptyChat.Title');
  }
  const key =
    hour >= 5 && hour < 12
      ? 'EmptyChat.Morning'
      : hour >= 12 && hour < 18
        ? 'EmptyChat.Afternoon'
        : 'EmptyChat.Evening';
  return t(key, { name });
}
