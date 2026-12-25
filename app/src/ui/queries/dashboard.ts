import { actions, reads } from './bridge';
import { queryOptions, type QueryClient } from '@tanstack/react-query';
import type { DashboardDocument, DashboardInput, ProjectChange } from '../../dashboard-protocol';
import { currentClient } from './client';
import { commandsFor } from './commands';

export const dashboardDocument = queryOptions({
  queryKey: ['dashboard', 'document'],
  queryFn: async () => {
    const reply = await reads().getDashboardDocument();
    if (!reply.ok) throw new Error(reply.error);
    return reply;
  },
  gcTime: 0,
});

// Structural sharing preserves object identity for an unchanged document. Keep project
// names and the rest of the document out of every widget's key.
const revisions = new WeakMap<DashboardDocument, number>();
let nextRevision = 0;
export function revision(document: DashboardDocument | null) {
  if (!document) return 0;
  const id = revisions.get(document) ?? ++nextRevision;
  revisions.set(document, id);
  return id;
}

export function numbersOptions(input: DashboardInput, document: DashboardDocument | null) {
  return queryOptions({
    queryKey: ['dashboard', 'numbers', revision(document), input],
    queryFn: () => reads().getDashboardNumbers(input),
    gcTime: 0,
  });
}

const writes = new WeakMap<QueryClient, Promise<string | null>>();
export function editProjects(client: QueryClient, changes: readonly ProjectChange[]) {
  const write = async (): Promise<string | null> => {
    const commands = commandsFor(client, actions());
    const filter = { queryKey: dashboardDocument.queryKey };
    for (const change of changes) {
      if (!currentClient(client)) return 'unreachable';
      await client.cancelQueries(filter);
      const result = await commands.changeDashboardProject(change);
      if (!currentClient(client)) return 'unreachable';
      if (!result.ok) {
        void client.invalidateQueries(filter);
        return result.error;
      }
      void client.cancelQueries(filter);
      client.setQueryData(dashboardDocument.queryKey, result);
    }
    return null;
  };
  const prior = writes.get(client) ?? Promise.resolve(null);
  const task = prior.then(write, write);
  writes.set(client, task);
  return task;
}
