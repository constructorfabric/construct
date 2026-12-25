import '@gears-frontx/ui-kit/theme.css';
import '@gears-frontx/ui-kit/typeset.css';
import '@gears-frontx/ui-kit/utilities.css';
// Not `react-resizable/css/styles.css`: its handle is a `data:` image, which the policy refuses.
import 'react-grid-layout/css/styles.css';
import { CSPProvider } from '@base-ui/react/csp-provider';
import { QueryClientProvider } from '@tanstack/react-query';
import { createRendererClient } from './ui/queries/client';
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { FEEDBACK_HASH } from './feedback-protocol';
import { VaultGate } from './ui/VaultGate';
import { FeedbackWindow } from './ui/FeedbackWindow';

const root = document.getElementById('root');
if (root === null) {
  throw new Error('the window markup has no #root');
}

// The page's policy allows no `<style>` element, which Base UI would add to its popups and
// scroll areas.
createRoot(root).render(
  <StrictMode>
    <CSPProvider disableStyleElements>
      <QueryClientProvider client={createRendererClient()}>
        {window.location.hash === `#${FEEDBACK_HASH}` ? <FeedbackWindow /> : <VaultGate />}
      </QueryClientProvider>
    </CSPProvider>
  </StrictMode>,
);
