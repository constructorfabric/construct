import { createRendererClient } from '../src/ui/queries/client';
import { QueryClientProvider, type QueryClient } from '@tanstack/react-query';
import { act, StrictMode, type ReactNode } from 'react';
import { createRoot } from 'react-dom/client';
import { afterEach, vi } from 'vitest';
import type { ConstructAgentApi } from '../src/agent-status';

const cleanups = new Set<() => void>();

export function mountHook<T>(
  bridge: Partial<ConstructAgentApi>,
  useValue: () => T,
  client: QueryClient = createRendererClient(),
) {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true);
  vi.stubGlobal('constructAgent', bridge);
  const root = createRoot(document.createElement('div'));
  let value: T;
  function Probe() {
    value = useValue();
    return null;
  }
  let mounted = true;
  const unmount = () => {
    if (mounted) act(() => root.unmount());
    mounted = false;
    cleanups.delete(unmount);
  };
  cleanups.add(unmount);
  const element = (
    <QueryClientProvider client={client}>
      <Probe />
    </QueryClientProvider>
  );
  act(() => root.render(<StrictMode>{element}</StrictMode>));
  return { current: () => value, unmount };
}

/** Mounts components in the document, for what a page shows rather than what a hook returns. */
export function mountTree(bridge: object, tree: ReactNode) {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true);
  vi.stubGlobal('constructAgent', bridge);
  const client = createRendererClient();
  const element = document.createElement('div');
  document.body.append(element);
  const root = createRoot(element);
  const render = (next: ReactNode) =>
    act(() =>
      root.render(
        <StrictMode>
          <QueryClientProvider client={client}>{next}</QueryClientProvider>
        </StrictMode>,
      ),
    );
  const unmount = () => {
    if (cleanups.delete(unmount)) act(() => root.unmount());
    element.remove();
  };
  cleanups.add(unmount);
  render(tree);
  return { element, render, unmount };
}

afterEach(() => {
  cleanups.forEach((unmount) => unmount());
  vi.restoreAllMocks();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});
