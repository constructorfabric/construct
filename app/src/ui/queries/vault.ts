import { actions, events, reads } from './bridge';
import { useMutation, useQueryClient, type QueryClient } from '@tanstack/react-query';
import { createContext, useEffect, useState } from 'react';
import { requiresAuthentication, type VaultAction, type VaultStatus } from '../../vault-protocol';
import { createRendererClient, retireClient } from './client';

type Command = VaultAction & { action: 'lock' | 'unlock' | 'privacy' };
type Ask = (input: Command) => Promise<VaultStatus | null>;

/** Commands belong to the gate even when invoked from inside the private provider. */
export const VaultCommand = createContext<Ask>(async () => null);

interface Workspace {
  readonly id: number;
  readonly client: QueryClient;
}

interface Session {
  readonly status?: VaultStatus | null;
  readonly workspace: Workspace | null;
}

export function useVaultSession(): Session & { readonly ask: Ask } {
  const gate = useQueryClient();
  const [session, setSession] = useState<Session>({ workspace: null });
  const { mutateAsync: ask } = useMutation({
    mutationFn: (input: Command) =>
      actions()
        .memoryVault(input)
        .catch(() => null),
  });
  useEffect(() => {
    let revision = 0;
    let generation = 0;
    let workspace: Workspace | null = null;
    let canAutoOpen = true;

    const receive = (status: VaultStatus | null): void => {
      const current = ++revision;
      if (status === null || status.state === 'unlocked') {
        workspace ??= { id: ++generation, client: createRendererClient() };
        canAutoOpen = false;
      } else {
        // Retire synchronously, even if React batches a lock and unlock into one render.
        if (workspace) retireClient(workspace.client);
        workspace = null;
        if (status.state === 'locking') canAutoOpen = false;
        if (
          canAutoOpen &&
          status.state === 'locked' &&
          !requiresAuthentication(status) &&
          !status.error
        ) {
          canAutoOpen = false;
          setSession({ status: { state: 'starting' }, workspace });
          void ask({ action: 'unlock' }).then((result) => {
            if (revision === current) receive(result ?? { state: 'error' });
          });
          return;
        }
      }
      setSession({ status, workspace });
    };
    const remove = events().onVaultChanged(receive);
    // The initial snapshot is only a bootstrap read. A push always takes precedence.
    void gate
      .fetchQuery({
        queryKey: ['vault', 'status'],
        queryFn: () => reads().memoryVault({ action: 'status' }),
        gcTime: 0,
      })
      .then(
        (status) => {
          if (revision === 0) receive(status);
        },
        () => {
          if (revision === 0) receive({ state: 'error' });
        },
      );
    return () => {
      ++revision;
      remove();
      if (workspace) retireClient(workspace.client);
    };
  }, [gate, ask]);
  return { ...session, ask };
}
