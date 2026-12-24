import { events, reads } from './queries/bridge';
import { useNativeView } from './queries/snapshot';
import { useCommands } from './queries/commands';
import { Button, Input, Spinner } from '@gears-frontx/ui-kit';
import { ArrowLeft, ArrowRight, ExternalLink, Plus, RotateCw, Star, X } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import type { FormEvent, ReactNode } from 'react';

import { t } from '../translation';
import type { WebBrowserState } from '../web-browser';
import { BrowserBox, boxMessage } from './BrowserBox';
import tabStyles from './glasshouse.module.css';
import { PasskeyNotice } from './PasskeyNotice';
import styles from './web-browser.module.css';

/** The tabs of the browser, each one's title, which shows it, and a button that closes it. */
function Tabs({ state }: { readonly state: WebBrowserState | null }): ReactNode {
  const commands = useCommands();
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
                void commands.selectBrowserTab(tab.id);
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
                void commands.closeBrowserTab(tab.id);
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
            void commands.newBrowserTab();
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
  const commands = useCommands();
  const { state, show } = useNativeView(
    'browser',
    events().onBrowserState,
    commands.showBrowser,
    reads().getBrowser,
  );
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

  const submit = (event: FormEvent): void => {
    event.preventDefault();
    editing.current = false;
    void commands.goBrowser(draft).then((result) => {
      setRefused(result === 'refused');
    });
  };
  const step = (which: 'back' | 'forward' | 'reload') => () => {
    void commands.stepBrowser(which);
  };
  // The address goes through the same gate as any other link to the system browser.
  const openOutside = (): void => {
    void commands.openLink(state?.outsideAddress ?? '');
  };

  const bookmarked = state?.bookmarks.some((each) => each.url === address) ?? false;
  const toggleBookmark = (): void => {
    void commands.toggleBookmark(address);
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
        <PasskeyNotice
          id="browser-passkey"
          openLabel={t('WebBrowser.OpenOutside')}
          onOpenOutside={openOutside}
        />
      ) : null}
      {refused ? (
        <p id="browser-refused" role="alert" className={tabStyles.note}>
          {t('WebBrowser.Refused')}
        </p>
      ) : null}
      <BrowserBox
        id="browser"
        problem={problem}
        show={show}
        hide={commands.hideBrowser}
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
                        void commands.goBrowser(bookmark.url);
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
