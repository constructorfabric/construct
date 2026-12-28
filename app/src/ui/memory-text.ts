import english from '../en.json';
import { t } from '../translation';
import { fieldName } from './memory-model';
import type { Space, Thing } from './memory-model';

type Key = keyof typeof english;

function known(key: string): key is Key {
  return Object.hasOwn(english, key);
}

/** The name of a kind for one thing: "Project", "Colleague". A kind with no name shows as its own name, with a capital. */
export function kindNoun(kind: string, space: Space): string {
  const key = kind === 'person' ? `MemoryPage.Kind.person.${space}` : `MemoryPage.Kind.${kind}`;
  return known(key) ? t(key) : fieldName(kind);
}

/** The label of a tab: "Projects", "Colleagues". */
export function tabLabel(kind: string, space: Space): string {
  const key = kind === 'person' ? `MemoryPage.Tab.person.${space}` : `MemoryPage.Tab.${kind}`;
  if (known(key)) {
    return t(key);
  }
  return plural(fieldName(kind));
}

/** Nouns whose plural no rule gives: the irregular ones, and the ones that stay the same. */
const irregular: ReadonlyMap<string, string> = new Map([
  ['child', 'children'],
  ['person', 'people'],
  ['man', 'men'],
  ['woman', 'women'],
  ['quiz', 'quizzes'],
  ['criterion', 'criteria'],
  ['data', 'data'],
  ['media', 'media'],
  ['information', 'information'],
  ['feedback', 'feedback'],
  ['knowledge', 'knowledge'],
  ['research', 'research'],
  ['software', 'software'],
  ['equipment', 'equipment'],
]);

/** The plural of a name of one or more words: its last word changes, "Code repository" gives "Code repositories". */
function plural(noun: string): string {
  const head = noun.slice(0, noun.lastIndexOf(' ') + 1);
  return head + pluralWord(noun.slice(head.length));
}

function pluralWord(word: string): string {
  const lower = word.toLowerCase();
  const known = irregular.get(lower);
  if (known !== undefined) {
    return word === lower ? known : known.charAt(0).toUpperCase() + known.slice(1);
  }
  if (/[^aeiou]y$/i.test(word)) {
    return `${word.slice(0, -1)}ies`;
  }
  if (/sis$/i.test(word)) {
    return `${word.slice(0, -2)}es`;
  }
  if (/(?:ss|as|us|zz|x|ch|sh)$/i.test(word)) {
    return `${word}es`;
  }
  return word.endsWith('s') ? word : `${word}s`;
}

/** The list a thing's page belongs to: "Work · Products"; Memory while the thing is not known. */
export function pathLabel(thing: Pick<Thing, 'kind' | 'space'> | undefined): string {
  return thing === undefined
    ? t('MemoryPage.Title')
    : `${t(`MemoryPage.Space.${thing.space}`)} · ${tabLabel(thing.kind, thing.space)}`;
}
