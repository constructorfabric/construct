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
  const noun = fieldName(kind);
  return noun.endsWith('s') ? noun : `${noun}s`;
}

/** The list a thing's page belongs to: "Work · Products"; Memory while the thing is not known. */
export function pathLabel(thing: Pick<Thing, 'kind' | 'space'> | undefined): string {
  return thing === undefined
    ? t('MemoryPage.Title')
    : `${t(`MemoryPage.Space.${thing.space}`)} · ${tabLabel(thing.kind, thing.space)}`;
}
