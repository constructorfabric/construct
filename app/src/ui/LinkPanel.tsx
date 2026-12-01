import { Button, Spinner } from '@gears-frontx/ui-kit';
import { ArrowLeft, ArrowRight, ExternalLink, RotateCw, X } from 'lucide-react';
import type { ReactNode } from 'react';
import type { Bounds } from '../glasshouse';
import type { LinkPanelState } from '../link-panel';
import { t } from '../translation';
import { BrowserBox } from './BrowserBox';
import styles from './link-panel.module.css';

const showPanel = (bounds: Bounds): void => {
  void window.constructAgent.showLinkPanel(bounds);
};

const hidePanel = (): void => {
  void window.constructAgent.hideLinkPanel();
};

/**
 * The page a link of a chat answer opened, beside the chat: back, forward, reload, the address,
 * the system browser and close above it. The page is a view of the main process that this
 * component only gives a box to.
 */
export function LinkPanel({ state }: { readonly state: LinkPanelState }): ReactNode {
  const step = (which: 'back' | 'forward' | 'reload') => () => {
    void window.constructAgent.stepLinkPanel(which);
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
        <Button
          type="button"
          variant="ghost"
          size="sm"
          aria-label={t('LinkPanel.Reload')}
          onClick={step('reload')}
          icon={<RotateCw />}
        />
        <span
          id="link-panel-address"
          className={styles.address}
          aria-label={t('LinkPanel.Address')}
          title={state.address}
        >
          <span className={styles.addressText}>{state.address}</span>
          {state.loading ? <Spinner aria-label={t('LinkPanel.Loading')} /> : null}
        </span>
        <Button
          type="button"
          variant="ghost"
          size="sm"
          aria-label={t('LinkPanel.OpenOutside')}
          title={t('LinkPanel.OpenOutside')}
          // The address goes through the same gate as any other link to the system browser.
          onClick={() => void window.constructAgent.openLink(state.address)}
          icon={<ExternalLink />}
        />
        <Button
          type="button"
          variant="ghost"
          size="sm"
          aria-label={t('LinkPanel.Close')}
          title={t('LinkPanel.Close')}
          onClick={() => void window.constructAgent.closeLinkPanel()}
          icon={<X />}
        />
      </div>
      {state.downloadRefused ? (
        <p id="link-panel-download" role="status" className={styles.info}>
          {t('LinkPanel.DownloadRefused')}
        </p>
      ) : null}
      <BrowserBox
        id="link-panel"
        problem={state.problem}
        show={showPanel}
        hide={hidePanel}
        reload={step('reload')}
      />
    </section>
  );
}
