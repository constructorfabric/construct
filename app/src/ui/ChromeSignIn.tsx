import { Button } from '@gears-frontx/ui-kit';
import { LogIn, X } from 'lucide-react';
import type { ReactNode } from 'react';
import { signInScope } from '../link-panel';
import type { ChromeSignInProblem, LinkPanelState } from '../link-panel';
import { t } from '../translation';
import styles from './link-panel.module.css';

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
 */
export function ChromeSignInOffer({
  state,
}: {
  readonly state: Pick<LinkPanelState, 'signInSites' | 'chromeSignIn'>;
}): ReactNode {
  if (state.signInSites.length === 0) {
    return null;
  }
  const sites = scopes(state.signInSites);
  return (
    <>
      <Button
        type="button"
        id="link-panel-chrome-button"
        variant="outline"
        size="sm"
        disabled={state.chromeSignIn.status === 'working'}
        onClick={() => void window.constructAgent.signInWithChrome()}
        icon={<LogIn />}
      >
        {t('LinkPanel.ChromeSignIn.Button')}
      </Button>
      <p id="link-panel-chrome-offer" className={styles.noticeNote}>
        {t('LinkPanel.ChromeSignIn.Offer', { sites })}
      </p>
    </>
  );
}

type Outcome = Exclude<LinkPanelState['chromeSignIn'], { readonly status: 'idle' }>;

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
}: {
  readonly state: Pick<LinkPanelState, 'chromeSignIn'>;
}): ReactNode {
  const chrome = state.chromeSignIn;
  if (chrome.status === 'idle') {
    return null;
  }
  return (
    <div id="link-panel-chrome" role="status" className={styles.notice}>
      <p>{sentencesOf(chrome).join(' ')}</p>
      {chrome.status === 'working' ? null : (
        <Button
          type="button"
          variant="ghost"
          size="sm"
          aria-label={t('LinkPanel.ChromeSignIn.Dismiss')}
          title={t('LinkPanel.ChromeSignIn.Dismiss')}
          onClick={() => void window.constructAgent.dismissChromeSignIn()}
          icon={<X />}
        />
      )}
    </div>
  );
}
