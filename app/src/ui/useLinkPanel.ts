import { useCallback, useEffect, useMemo, useState } from 'react';
import { constructPage } from '../construct-pages';
import type { ConstructPage } from '../construct-pages';
import { closedLinkPanel } from '../link-panel';
import type { LinkPanelState } from '../link-panel';

/** The pages of the app the panel went through, and the one it is on. */
interface Visited {
  readonly addresses: readonly string[];
  readonly index: number;
}

const none: Visited = { addresses: [], index: -1 };

/** The panel as the chat shows it: a web page of the main process, or a page of the app. */
export interface LinkPanelView extends LinkPanelState {
  /** The page of the app the panel is on; `null` for a web page. */
  readonly page: ConstructPage | null;
  /**
   * The page of the app a web page was opened over, which stays under it, as it was, and comes
   * back with Back or Close; `null` when the panel is on a page of the app or holds none.
   */
  readonly parked: ConstructPage | null;
  /**
   * Opens an address of an answer in the panel: a web address or a `construct://` page. A web
   * address that is `over` the page the panel is on keeps that page under it; any other replaces it.
   */
  readonly openAddress: (address: string, over?: boolean) => void;
  readonly step: (which: 'back' | 'forward' | 'reload') => void;
  readonly close: () => void;
}

/**
 * The state of the link panel. A web page is the main process's, which says how it stands; a page
 * of the app (`construct://plan`) is the window's own, so its history is kept here. One is shown
 * at a time: opening the one closes the other, except that a web page opened `over` a page of the
 * app leaves that page, and its history, where they are.
 */
export function useLinkPanel(): LinkPanelView {
  const [web, setWeb] = useState<LinkPanelState>(closedLinkPanel);
  const [visited, setVisited] = useState<Visited>(none);
  // Whether the web page was opened over the page of the app that `visited` ends on.
  const [over, setOver] = useState(false);
  useEffect(() => {
    const api = window.constructAgent;
    const stop = api.onLinkPanelState(setWeb);
    // A window that was reloaded finds the panel as the main process kept it.
    void api.getLinkPanel().then(setWeb);
    return stop;
  }, []);

  const openAddress = useCallback((address: string, onTop = false): void => {
    if (constructPage(address) === null) {
      setOver(onTop);
      if (!onTop) {
        setVisited(none);
      }
      void window.constructAgent.openInPanel(address);
      return;
    }
    // The page of the app takes the panel from a web page, which goes with its history.
    setOver(false);
    void window.constructAgent.closeLinkPanel();
    setVisited((was) => ({
      addresses: [...was.addresses.slice(0, was.index + 1), address],
      index: was.index + 1,
    }));
  }, []);

  // The web page that stands over a page of the app, which is on show again once it goes.
  const parkedOver = over && web.open && visited.index >= 0;

  const step = useCallback(
    (which: 'back' | 'forward' | 'reload'): void => {
      if (parkedOver) {
        if (which === 'back' && !web.canGoBack) {
          // Back from the first page of the web is the page of the app it was opened over.
          setOver(false);
          void window.constructAgent.closeLinkPanel();
        } else {
          void window.constructAgent.stepLinkPanel(which);
        }
        return;
      }
      if (visited.index < 0) {
        void window.constructAgent.stepLinkPanel(which);
        return;
      }
      const index = visited.index + (which === 'back' ? -1 : which === 'forward' ? 1 : 0);
      if (index >= 0 && index < visited.addresses.length) {
        setVisited({ ...visited, index });
      }
    },
    [visited, parkedOver, web.canGoBack],
  );

  const close = useCallback((): void => {
    setOver(false);
    // Closing a web page that stands over a page of the app gives that page back; the panel stays.
    if (!parkedOver) {
      setVisited(none);
    }
    void window.constructAgent.closeLinkPanel();
  }, [parkedOver]);

  return useMemo(() => {
    const address = visited.addresses[visited.index];
    if (parkedOver) {
      return {
        ...web,
        canGoBack: true,
        page: null,
        parked: constructPage(address ?? ''),
        openAddress,
        step,
        close,
      };
    }
    if (address === undefined) {
      return { ...web, page: null, parked: null, openAddress, step, close };
    }
    return {
      ...closedLinkPanel,
      open: true,
      address,
      canGoBack: visited.index > 0,
      canGoForward: visited.index < visited.addresses.length - 1,
      page: constructPage(address),
      parked: null,
      openAddress,
      step,
      close,
    };
  }, [web, visited, parkedOver, openAddress, step, close]);
}
