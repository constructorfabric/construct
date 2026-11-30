import { useEffect, useState } from 'react';
import { closedLinkPanel } from '../link-panel';
import type { LinkPanelState } from '../link-panel';

/** The state of the link panel, as the main process tells it. */
export function useLinkPanel(): LinkPanelState {
  const [state, setState] = useState<LinkPanelState>(closedLinkPanel);
  useEffect(() => {
    const api = window.constructAgent;
    const stop = api.onLinkPanelState(setState);
    // A window that was reloaded finds the panel as the main process kept it.
    void api.getLinkPanel().then(setState);
    return stop;
  }, []);
  return state;
}
