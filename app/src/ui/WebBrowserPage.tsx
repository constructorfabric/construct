import { Button, Input, Spinner } from '@gears-frontx/ui-kit';
import { ArrowLeft, ArrowRight, ExternalLink, Plus, RotateCw, Star, X } from 'lucide-react';
import { useCallback, useEffect, useRef, useState } from 'react';
import type { FormEvent, ReactNode } from 'react';
import type { Bounds } from '../glasshouse';
import { t } from '../translation';
import type { WebBrowserState } from '../web-browser';
import { BrowserBox, boxMessage } from './BrowserBox';
import { ChromeSignInOffer, ChromeSignInStatus } from './ChromeSignIn';
import tabStyles from './glasshouse.module.css';
import styles from './web-browser.module.css';

const hideBrowser = (): void => {
  void window.constructAgent.hideBrowser();
};

/** The tabs of the browser, each one's title, which shows it, and a button that closes it. */
function Tabs({ state }: { readonly state: WebBrowserState | null }): ReactNode {
  return (
    <ul id="browser-tabs" className={tabStyles.tabs} aria-label={t('WebBrowser.Tabs')}>
      {(state?.tabs ?? []).map((tab) => {
        const active = tab.id === state?.activeTab;
        const title = tab.title === '' ? t('WebBrowser.NewTab') : tab.title;
        return (
          <li
            key={tab.id}
            className={active ? `${tabStyles.tab} ${tabStyles.tabActive}` : tabStyles.tab}
          >
            <button
              type="button"
              className={tabStyles.tabOpen}
              aria-current={active ? 'true' : undefined}
              title={title}
              onClick={() => {
                void window.constructAgent.selectBrowserTab(tab.id);
              }}
            >
              {title}
            </button>
            <Button
              type="button"
              variant="ghost"
              size="sm"
              className={tabStyles.tabClose}
              aria-label={t('WebBrowser.CloseTab', { title })}
              icon={<X />}
              onClick={() => {
                void window.constructAgent.closeBrowserTab(tab.id);
              }}
            />
          </li>
        );
      })}
      <li className={styles.newTab}>
        <Button
          id="browser-new-tab"
          type="button"
          variant="ghost"
          size="sm"
          aria-label={t('WebBrowser.AddTab')}
          title={t('WebBrowser.AddTab')}
          icon={<Plus />}
          onClick={() => {
            void window.constructAgent.newBrowserTab();
          }}
        />
      </li>
    </ul>
  );
}

/**
 * The app's own browser: tabs, an address bar with back, forward, reload and the system browser, and
 * the web page below it. It is the Glasshouse page without its restrictions, and it opens with the
 * app. Each page is a view of the main process that this component only gives a box to, so it keeps
 * running while another tab or another page of the app is open.
 */
export function WebBrowserPage(): ReactNode {
  const [state, setState] = useState<WebBrowserState | null>(null);
  const [draft, setDraft] = useState('');
  const [refused, setRefused] = useState(false);
  const address = state?.address ?? '';

  // The address bar follows the page, redirects included, and the tab that is shown; what the
  // person is typing stays where it is while the page goes on, until they submit it or change tab.
  const editing = useRef(false);
  const activeTab = state?.activeTab;
  const shownTab = useRef(activeTab);
  useEffect(() => {
    const switched = shownTab.current !== activeTab;
    shownTab.current = activeTab;
    if (switched || !editing.current) {
      editing.current = false;
      setDraft(address);
    }
  }, [address, activeTab]);

  useEffect(() => {
    const api = window.constructAgent;
    const stop = api.onBrowserState(setState);
    // A window that was reloaded finds the browser as the main process kept it.
    void api.getBrowser().then(setState);
    return stop;
  }, []);
  const show = useCallback((bounds: Bounds) => {
    void window.constructAgent.showBrowser(bounds).then(setState);
  }, []);

  const submit = (event: FormEvent): void => {
    event.preventDefault();
    editing.current = false;
    void window.constructAgent.goBrowser(draft).then((result) => {
      setRefused(result === 'refused');
    });
  };
  const step = (which: 'back' | 'forward' | 'reload') => () => {
    void window.constructAgent.stepBrowser(which);
  };
  // The address goes through the same gate as any other link to the system browser.
  const openOutside = (): void => {
    void window.constructAgent.openLink(state?.outsideAddress ?? '');
  };

  const bookmarked = state?.bookmarks.some((each) => each.url === address) ?? false;
  const toggleBookmark = (): void => {
    void window.constructAgent.toggleBookmark(address);
  };

  const problem = state?.problem ?? null;
  const empty = state !== null && address === '' && problem === null;
  return (
    <section id="browser" className={tabStyles.page} aria-label={t('App.Browser')}>
      <Tabs state={state} />
      <form className={tabStyles.bar} onSubmit={submit}>
        <Button
          type="button"
          variant="ghost"
          size="sm"
          aria-label={t('WebBrowser.Back')}
          disabled={!state?.canGoBack}
          onClick={step('back')}
          icon={<ArrowLeft />}
        />
        <Button
          type="button"
          variant="ghost"
          size="sm"
          aria-label={t('WebBrowser.Forward')}
          disabled={!state?.canGoForward}
          onClick={step('forward')}
          icon={<ArrowRight />}
        />
        <Button
          type="button"
          variant="ghost"
          size="sm"
          aria-label={t('WebBrowser.Reload')}
          disabled={address === ''}
          onClick={step('reload')}
          icon={<RotateCw />}
        />
        <Input
          id="browser-address"
          aria-label={t('WebBrowser.Address')}
          aria-invalid={refused || undefined}
          spellCheck={false}
          autoCapitalize="off"
          value={draft}
          onBlur={() => {
            editing.current = false;
          }}
          onValueChange={(value) => {
            editing.current = true;
            setDraft(value);
            setRefused(false);
          }}
        />
        {state?.loading ? <Spinner aria-label={t('WebBrowser.Loading')} /> : null}
        <Button
          id="browser-bookmark"
          type="button"
          variant="ghost"
          size="sm"
          aria-label={bookmarked ? t('WebBrowser.Unbookmark') : t('WebBrowser.Bookmark')}
          title={bookmarked ? t('WebBrowser.Unbookmark') : t('WebBrowser.Bookmark')}
          aria-pressed={bookmarked}
          disabled={address === ''}
          onClick={toggleBookmark}
          icon={<Star fill={bookmarked ? 'currentColor' : 'none'} />}
        />
        <Button
          id="browser-open-outside"
          type="button"
          variant="ghost"
          size="sm"
          aria-label={t('WebBrowser.OpenOutside')}
          title={t('WebBrowser.OpenOutside')}
          disabled={state?.outsideAddress === undefined || state.outsideAddress === ''}
          onClick={openOutside}
          icon={<ExternalLink />}
        />
      </form>
      {state?.downloadRefused ? (
        <p id="browser-download" role="status" className={tabStyles.info}>
          {t('WebBrowser.DownloadRefused')}
        </p>
      ) : null}
      {state?.passkeyWaiting ? (
        <div id="browser-passkey" role="status" className={styles.notice}>
          <p>{t('LinkPanel.Passkey.Notice')}</p>
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={openOutside}
            icon={<ExternalLink />}
          >
            {t('WebBrowser.OpenOutside')}
          </Button>
          {state === null ? null : (
            <ChromeSignInOffer
              state={state}
              prefix="browser"
              onSignIn={() => void window.constructAgent.signInBrowserWithChrome(state.signInSites)}
            />
          )}
        </div>
      ) : null}
      {state === null ? null : (
        <ChromeSignInStatus
          state={state}
          prefix="browser"
          onDismiss={() => void window.constructAgent.dismissBrowserChromeSignIn()}
        />
      )}
      {refused ? (
        <p id="browser-refused" role="alert" className={tabStyles.note}>
          {t('WebBrowser.Refused')}
        </p>
      ) : null}
      <BrowserBox
        id="browser"
        problem={problem}
        show={show}
        hide={hideBrowser}
        reload={step('reload')}
      >
        {empty ? (
          <div id="browser-empty" className={boxMessage}>
            <p id="browser-hint">{t('WebBrowser.Empty')}</p>
            {state.bookmarks.length === 0 ? null : (
              <ul
                id="browser-bookmarks"
                className={styles.bookmarks}
                aria-label={t('WebBrowser.Bookmarks')}
              >
                {state.bookmarks.map((bookmark) => (
                  <li key={bookmark.url}>
                    <button
                      type="button"
                      className={styles.bookmark}
                      title={bookmark.url}
                      onClick={() => {
                        void window.constructAgent.goBrowser(bookmark.url);
                      }}
                    >
                      {bookmark.title}
                    </button>
                  </li>
                ))}
              </ul>
            )}
          </div>
        ) : null}
      </BrowserBox>
    </section>
  );
}
