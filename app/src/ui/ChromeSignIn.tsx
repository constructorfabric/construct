import { Button } from '@gears-frontx/ui-kit';
import { LogIn, X } from 'lucide-react';
import type { ReactNode } from 'react';
import { signInScope } from '../link-panel';
import type { ChromeSignInProblem, ChromeSignInState } from '../link-panel';
import { t } from '../translation';
import styles from './chrome-sign-in.module.css';

/** What the link panel and the Browser page both tell about the copy of Chrome's sign-in. */
export interface ChromeSignInView {
  readonly signInSites: readonly string[];
  readonly chromeSignIn: ChromeSignInState;
}

/** The domains the cookies come from, each once, as the person reads them. */
const scopes = (hosts: readonly string[]): string =>
  [...new Set(hosts.map(signInScope))].join(', ');

const problemText = {
  'no-chrome': 'LinkPanel.ChromeSignIn.NoChrome',
  'no-cookies': 'LinkPanel.ChromeSignIn.NoCookies',
  keychain: 'LinkPanel.ChromeSignIn.Keychain',
  unreadable: 'LinkPanel.ChromeSignIn.Unreadable',
  failed: 'LinkPanel.ChromeSignIn.Failed',
} as const satisfies Record<ChromeSignInProblem, string>;

/**
 * The button that copies the person's Chrome sign-in for the sites it names, with the sentence that
 * says what it will do. It stands in the notice about a passkey, beside "Open in system browser".
 * `prefix` starts the ids of the page it stands on; `onSignIn` is the page's own call to the main process.
 */
export function ChromeSignInOffer({
  state,
  prefix,
  onSignIn,
}: {
  readonly state: ChromeSignInView;
  readonly prefix: string;
  readonly onSignIn: () => void;
}): ReactNode {
  if (state.signInSites.length === 0) {
    return null;
  }
  const sites = scopes(state.signInSites);
  return (
    <>
      <Button
        type="button"
        id={`${prefix}-chrome-button`}
        variant="outline"
        size="sm"
        disabled={state.chromeSignIn.status === 'working'}
        onClick={onSignIn}
        icon={<LogIn />}
      >
        {t('LinkPanel.ChromeSignIn.Button')}
      </Button>
      <span id={`${prefix}-chrome-offer`} className={styles.note}>
        {t('LinkPanel.ChromeSignIn.Offer', { sites })}
      </span>
    </>
  );
}

type Outcome = Exclude<ChromeSignInState, { readonly status: 'idle' }>;

/** What the panel says of a copy that is going on or over. */
function sentencesOf(chrome: Outcome): string[] {
  const sites = scopes(chrome.sites);
  if (chrome.status === 'working') {
    return [t('LinkPanel.ChromeSignIn.Working', { sites })];
  }
  if (chrome.status === 'failed') {
    return [t(problemText[chrome.problem], { sites }), t('LinkPanel.ChromeSignIn.Instead')];
  }
  // A site of a domain that Chrome had something for is not said to be missing.
  const had = new Set(chrome.sites.map(signInScope));
  const missing = scopes(chrome.missing.filter((host) => !had.has(signInScope(host))));
  return [
    t('LinkPanel.ChromeSignIn.Done', { sites, profile: chrome.profile }),
    ...(missing === '' ? [] : [t('LinkPanel.ChromeSignIn.Missing', { sites: missing })]),
    t('LinkPanel.ChromeSignIn.Instead'),
  ];
}

/** How the last copy of Chrome's sign-in went, until the person dismisses it. */
export function ChromeSignInStatus({
  state,
  prefix,
  onDismiss,
}: {
  readonly state: Pick<ChromeSignInView, 'chromeSignIn'>;
  readonly prefix: string;
  readonly onDismiss: () => void;
}): ReactNode {
  const chrome = state.chromeSignIn;
  if (chrome.status === 'idle') {
    return null;
  }
  return (
    <div id={`${prefix}-chrome`} role="status" className={styles.status}>
      <p>{sentencesOf(chrome).join(' ')}</p>
      {chrome.status === 'working' ? null : (
        <Button
          type="button"
          variant="ghost"
          size="sm"
          aria-label={t('LinkPanel.ChromeSignIn.Dismiss')}
          title={t('LinkPanel.ChromeSignIn.Dismiss')}
          onClick={onDismiss}
          icon={<X />}
        />
      )}
    </div>
  );
}
