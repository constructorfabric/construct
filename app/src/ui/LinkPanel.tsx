import { Button, Spinner } from '@gears-frontx/ui-kit';
import { ArrowLeft, ArrowRight, ExternalLink, RotateCw, X } from 'lucide-react';
import type { ReactNode } from 'react';
import type { ConstructPage } from '../construct-pages';
import type { Bounds } from '../glasshouse';
import { t } from '../translation';
import { ChromeSignInOffer, ChromeSignInStatus } from './ChromeSignIn';
import { BrowserBox } from './BrowserBox';
import styles from './link-panel.module.css';
import type { LinkPanelView } from './useLinkPanel';

const showPanel = (bounds: Bounds): void => {
  void window.constructAgent.showLinkPanel(bounds);
};

const hidePanel = (): void => {
  void window.constructAgent.hideLinkPanel();
};

/**
 * The page a link of a chat answer opened, beside the chat: back, forward, reload, the address,
 * the system browser and close above it (a page of the app has neither reload nor the browser). A web page is a view of the main process that this
 * component only gives a box to; a `construct://` page is one of the app's own, drawn in `page`,
 * which is `null` for a page the app does not have yet. A web page opened over a page of the app
 * leaves `page` in its place, out of sight and not unmounted, so that it comes back as it was.
 */
export function LinkPanel({
  panel: state,
  page,
}: {
  readonly panel: LinkPanelView;
  readonly page: ReactNode;
}): ReactNode {
  const own = state.page !== null;
  // The page of the app that the panel shows, or holds under a web page.
  const held = state.page ?? state.parked;
  const step = (which: 'back' | 'forward' | 'reload') => () => {
    state.step(which);
  };
  return (
    <section id="link-panel" className={styles.panel} aria-label={t('LinkPanel.Label')}>
      <div className={styles.bar}>
        <Button
          type="button"
          variant="ghost"
          size="sm"
          aria-label={t('LinkPanel.Back')}
          disabled={!state.canGoBack}
          onClick={step('back')}
          icon={<ArrowLeft />}
        />
        <Button
          type="button"
          variant="ghost"
          size="sm"
          aria-label={t('LinkPanel.Forward')}
          disabled={!state.canGoForward}
          onClick={step('forward')}
          icon={<ArrowRight />}
        />
        {own ? null : (
          <Button
            type="button"
            variant="ghost"
            size="sm"
            aria-label={t('LinkPanel.Reload')}
            onClick={step('reload')}
            icon={<RotateCw />}
          />
        )}
        <span
          id="link-panel-address"
          className={styles.address}
          aria-label={t('LinkPanel.Address')}
          title={state.address}
        >
          <span className={styles.addressText}>{state.address}</span>
          {state.loading ? <Spinner aria-label={t('LinkPanel.Loading')} /> : null}
        </span>
        {own ? null : (
          <Button
            type="button"
            variant="ghost"
            size="sm"
            aria-label={t('LinkPanel.OpenOutside')}
            title={t('LinkPanel.OpenOutside')}
            // The address goes through the same gate as any other link to the system browser.
            onClick={() => void window.constructAgent.openLink(state.outsideAddress)}
            icon={<ExternalLink />}
          />
        )}
        <Button
          type="button"
          variant="ghost"
          size="sm"
          aria-label={t('LinkPanel.Close')}
          title={t('LinkPanel.Close')}
          onClick={state.close}
          icon={<X />}
        />
      </div>
      {state.downloadRefused ? (
        <p id="link-panel-download" role="status" className={styles.info}>
          {t('LinkPanel.DownloadRefused')}
        </p>
      ) : null}
      {state.passkeyWaiting ? (
        <div id="link-panel-passkey" role="status" className={styles.notice}>
          <p>{t('LinkPanel.Passkey.Notice')}</p>
          <Button
            type="button"
            variant="outline"
            size="sm"
            // The same gate as the button of the bar: only a web address leaves for the system browser.
            onClick={() => void window.constructAgent.openLink(state.outsideAddress)}
            icon={<ExternalLink />}
          >
            {t('LinkPanel.OpenOutside')}
          </Button>
          <ChromeSignInOffer
            state={state}
            prefix="link-panel"
            onSignIn={() => void window.constructAgent.signInWithChrome(state.signInSites)}
          />
        </div>
      ) : null}
      <ChromeSignInStatus
        state={state}
        prefix="link-panel"
        onDismiss={() => void window.constructAgent.dismissChromeSignIn()}
      />
      {held === null ? null : (
        <div id="link-panel-page" className={styles.page} hidden={!own}>
          {page ?? <ConstructPlaceholder page={held} />}
        </div>
      )}
      {own ? null : (
        <BrowserBox
          id="link-panel"
          problem={state.problem}
          show={showPanel}
          hide={hidePanel}
          reload={step('reload')}
        />
      )}
    </section>
  );
}

const placeholders = {
  plan: ['LinkPanel.Plan', 'LinkPanel.Plan.Text'],
  projects: ['LinkPanel.Projects', 'LinkPanel.Projects.Text'],
} as const satisfies Partial<Record<ConstructPage, readonly [string, string]>>;

/** A page of the app that has no screen yet: its name and what it will hold. */
function ConstructPlaceholder({ page }: { readonly page: ConstructPage }): ReactNode {
  if (page !== 'plan' && page !== 'projects') {
    // The other pages are drawn by the app or have a page of their own; none comes here.
    return null;
  }
  const [title, text] = placeholders[page];
  return (
    <div className={styles.placeholder}>
      <h2>{t(title)}</h2>
      <p>{t(text)}</p>
    </div>
  );
}
