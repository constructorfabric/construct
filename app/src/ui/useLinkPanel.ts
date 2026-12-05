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
  /** Opens an address of an answer in the panel: a web address or a `construct://` page. */
  readonly openAddress: (address: string) => void;
  readonly step: (which: 'back' | 'forward' | 'reload') => void;
  readonly close: () => void;
}

/**
 * The state of the link panel. A web page is the main process's, which says how it stands; a page
 * of the app (`construct://plan`) is the window's own, so its history is kept here. One is shown
 * at a time: opening the one closes the other.
 */
export function useLinkPanel(): LinkPanelView {
  const [web, setWeb] = useState<LinkPanelState>(closedLinkPanel);
  const [visited, setVisited] = useState<Visited>(none);
  useEffect(() => {
    const api = window.constructAgent;
    const stop = api.onLinkPanelState(setWeb);
    // A window that was reloaded finds the panel as the main process kept it.
    void api.getLinkPanel().then(setWeb);
    return stop;
  }, []);

  const openAddress = useCallback((address: string): void => {
    if (constructPage(address) === null) {
      setVisited(none);
      void window.constructAgent.openInPanel(address);
      return;
    }
    // The page of the app takes the panel from a web page, which goes with its history.
    void window.constructAgent.closeLinkPanel();
    setVisited((was) => ({
      addresses: [...was.addresses.slice(0, was.index + 1), address],
      index: was.index + 1,
    }));
  }, []);

  const step = useCallback(
    (which: 'back' | 'forward' | 'reload'): void => {
      if (visited.index < 0) {
        void window.constructAgent.stepLinkPanel(which);
        return;
      }
      const index = visited.index + (which === 'back' ? -1 : which === 'forward' ? 1 : 0);
      if (index >= 0 && index < visited.addresses.length) {
        setVisited({ ...visited, index });
      }
    },
    [visited],
  );

  const close = useCallback((): void => {
    setVisited(none);
    void window.constructAgent.closeLinkPanel();
  }, []);

  return useMemo(() => {
    const address = visited.addresses[visited.index];
    if (address === undefined) {
      return { ...web, page: null, openAddress, step, close };
    }
    return {
      ...closedLinkPanel,
      open: true,
      address,
      canGoBack: visited.index > 0,
      canGoForward: visited.index < visited.addresses.length - 1,
      page: constructPage(address),
      openAddress,
      step,
      close,
    };
  }, [web, visited, openAddress, step, close]);
}
