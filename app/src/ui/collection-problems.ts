import type { AgentStatus, Connector, ScreenCollection } from '../agent-status';

/** How many tools of the collection have a problem: a failed tool, a failed screen collection or one lacking a permission. */
export function collectionProblems(
  connectors: readonly Connector[],
  screen: ScreenCollection | undefined,
): number {
  return (
    connectors.filter((connector) => connector.state === 'failed').length +
    (screen?.state === 'failed' || screen?.state === 'needs_permission' ? 1 : 0)
  );
}

/**
 * Whether the agent and everything it runs works. A part an older agent does not report is not
 * counted against it: nothing says it is broken.
 */
export function allWorking(status: AgentStatus): boolean {
  return (
    status.state === 'running' &&
    status.database?.state !== 'failed' &&
    status.database?.state !== 'starting' &&
    status.construct?.state !== 'failed' &&
    status.construct?.state !== 'starting' &&
    collectionProblems(status.connectors ?? [], status.screen) === 0
  );
}
