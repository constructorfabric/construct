/**
 * The pages of the app that a `construct://` address names. A chat answer links to one: the panel
 * beside the chat shows it, with the same back, forward and close as a web page has, except
 * Glasshouse, which has a browser of its own and opens as its page.
 */
export type ConstructPage = 'plan' | 'time-tracker' | 'projects' | 'glasshouse';

const pages: ReadonlySet<string> = new Set<ConstructPage>([
  'plan',
  'time-tracker',
  'projects',
  'glasshouse',
]);

/**
 * The page a `construct://<page>` address names, or `null` when it is not one of the app's pages.
 * Nothing else of the address counts: a path, a query or a login makes it another address.
 */
export function constructPage(raw: unknown): ConstructPage | null {
  if (typeof raw !== 'string') {
    return null;
  }
  const match = /^construct:\/\/([a-z-]+)\/?$/i.exec(raw.trim());
  const name = match?.[1]?.toLowerCase();
  return name !== undefined && pages.has(name) ? (name as ConstructPage) : null;
}

/** The address of a page, as the panel shows it. */
export function constructAddress(page: ConstructPage): string {
  return `construct://${page}`;
}
