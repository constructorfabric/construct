import { actions, reads } from './bridge';
import {
  queryOptions,
  useMutation,
  useQuery,
  useQueryClient,
  type QueryClient,
} from '@tanstack/react-query';
import { createContext, useContext, useEffect, useId, useMemo, useRef, useState } from 'react';
import { LOG_TIME_OPTION, timeCardOf } from '../../suggestions-protocol';
import type { SuggestionInstructResult, SuggestionReplyResult } from '../../suggestions-protocol';

export type AgentReach = number | 'waiting' | 'absent';
const unavailable = 'the app could not ask the agent';
const listKey = (owner: AgentReach) => ['suggestions', owner, 'list'] as const;

/** The agent process the suggestions belong to. Keys take `owner`; only `asking` starts a read. */
export interface AgentOwner {
  /** The last process known. An unknown status keeps it, and a confirmed stop ends it. */
  readonly owner: AgentReach;
  /** The process this one replaced without a stop in between. Its list shows until the next one. */
  readonly replaced: number | null;
  readonly asking: boolean;
}

export const SuggestionAgent = createContext<AgentOwner>({
  owner: 'waiting',
  replaced: null,
  asking: false,
});

/** Lives above the pages: one opened during an unknown status must find the same process. */
export function useAgentOwner(reach: AgentReach): AgentOwner {
  const [known, setKnown] = useState<Omit<AgentOwner, 'asking'>>({ owner: reach, replaced: null });
  if (reach !== 'waiting' && reach !== known.owner)
    setKnown({
      owner: reach,
      replaced: typeof reach === 'number' && typeof known.owner === 'number' ? known.owner : null,
    });
  const asking = typeof reach === 'number';
  return useMemo(() => ({ ...known, asking }), [known, asking]);
}

function listOptions({ owner, replaced }: AgentOwner) {
  return queryOptions({
    queryKey: listKey(owner),
    placeholderData: (previous, query) =>
      replaced !== null && query?.queryKey[1] === replaced ? previous : undefined,
    queryFn: async () => {
      const result = await reads()
        .getSuggestions()
        .catch(() => null);
      if (!result?.ok) throw new Error(result?.error ?? unavailable);
      return result.suggestions;
    },
    gcTime: 0,
  });
}

export function useSuggestionList(agent: AgentOwner) {
  const { owner, asking } = agent;
  const client = useQueryClient();
  useEffect(() => {
    if (!asking) void client.cancelQueries({ queryKey: listKey(owner) });
    client.removeQueries({
      queryKey: ['suggestions'],
      type: 'inactive',
      predicate: (q) => typeof q.queryKey[1] === 'number' && q.queryKey[1] !== owner,
    });
  }, [asking, owner, client]);
  return useQuery({
    ...listOptions(agent),
    enabled: asking,
    refetchInterval: 5000,
    refetchOnWindowFocus: true,
  });
}

async function reconcile(client: QueryClient, owner: AgentReach): Promise<void> {
  // A previously started list read may still contain a card the command removed.
  const filter = { queryKey: listKey(owner), exact: true, type: 'active' as const };
  await client.cancelQueries(filter);
  await client.refetchQueries(filter);
}

export type SuggestionAction =
  | { kind: 'dismiss' | 'close' | 'reply' | 'instruct'; id: string }
  | { kind: 'choose'; id: string; option: string };

export function useSuggestionCommand(owner: AgentReach) {
  const client = useQueryClient();
  // User text never becomes a mutation variable. Consume it as soon as the command starts.
  const words = useRef(new Map<string, string>());
  const { mutateAsync } = useMutation({
    mutationKey: ['suggestions', owner, 'action'],
    mutationFn: async (
      action: SuggestionAction,
    ): Promise<SuggestionReplyResult | SuggestionInstructResult> => {
      const { id } = action;
      const api = actions();
      const text = words.current.get(id);
      words.current.delete(id);
      if (!client.getQueryState(listKey(owner))) return { ok: false, error: unavailable };
      switch (action.kind) {
        case 'dismiss':
          return api.dismissSuggestion(id);
        case 'close':
          return api.closeSuggestion(id);
        case 'choose':
          return api.chooseSuggestion(id, action.option);
        case 'reply':
        case 'instruct':
          if (text === undefined) return { ok: false, error: unavailable };
          return action.kind === 'reply'
            ? api.replyToSuggestion(id, text)
            : api.instructSuggestion(id, text);
      }
    },
    onSettled: () => reconcile(client, owner),
  });
  return (action: SuggestionAction, text?: string) => {
    if (text !== undefined) words.current.set(action.id, text);
    return mutateAsync(action).catch(() => ({ ok: false as const, error: unavailable }));
  };
}

export function useTimeCard(agent: AgentOwner) {
  const { owner } = agent;
  const client = useQueryClient();
  // Only the workspace owns the interval. This observer selects a single card.
  const { data } = useQuery({ ...listOptions(agent), enabled: false, select: timeCardOf });
  useEffect(() => {
    const again = () => {
      void client.refetchQueries(
        { queryKey: listKey(owner), type: 'active' },
        { cancelRefetch: false },
      );
    };
    window.addEventListener('focus', again);
    return () => window.removeEventListener('focus', again);
  }, [client, owner]);
  const mutationKey = ['suggestions', owner, 'timeCard'];
  const press = useMutation({
    mutationKey,
    mutationFn: async () => {
      if (!client.getQueryState(listKey(owner))) return { ok: false as const, error: unavailable };
      const made = await actions().makeTimeCard();
      if (!made.ok || made.running) return made;
      await reconcile(client, owner);
      if (!client.getQueryState(listKey(owner))) return { ok: false as const, error: unavailable };
      return actions().chooseSuggestion(made.id, LOG_TIME_OPTION);
    },
    onSettled: () => reconcile(client, owner),
  });
  // Two presses can arrive before React disables the button, including across page changes.
  const submit = () => {
    if (!client.isMutating({ mutationKey })) press.mutate();
  };
  return {
    card: data ?? null,
    press: { isError: press.isError, isPending: press.isPending, data: press.data, mutate: submit },
  };
}

export function usePreview(id: string, option: string, instruction?: string) {
  const { owner, asking } = useContext(SuggestionAgent);
  const view = useId();
  // Only the opaque revision goes into a key.
  const [input, setInput] = useState({
    revision: 0,
    words: instruction ? undefined : instruction,
    id,
    option,
  });
  useEffect(() => {
    if (input.words === instruction && input.id === id && input.option === option) return;
    const timer = setTimeout(
      () => {
        setInput({ revision: input.revision + 1, words: instruction, id, option });
      },
      instruction ? 300 : 0,
    );
    return () => clearTimeout(timer);
  }, [instruction, input, id, option]);
  const { data } = useQuery({
    queryKey: ['suggestions', owner, 'preview', id, option, view, input.revision],
    queryFn: async () => {
      const result = await reads().previewSuggestion(id, option, input.words);
      if (!result.ok) throw new Error(unavailable);
      return result;
    },
    enabled: asking && input.id === id && input.option === option && input.words === instruction,
    gcTime: 0,
  });
  // The preview on show stays while the next one is read, and when that read fails.
  const last = useRef<{ id: string; option: string; data: typeof data }>(undefined);
  if (data) last.current = { id, option, data };
  return last.current?.id === id && last.current.option === option ? last.current.data : undefined;
}

export function useContinuation(id: string, status: string) {
  const { owner, asking } = useContext(SuggestionAgent);
  const key = ['suggestions', owner, 'continue', id, status];
  const { data: available } = useQuery({
    queryKey: key,
    queryFn: async () => {
      const result = await reads().canContinueSuggestion(id);
      return result.ok && result.available ? result.mode : null;
    },
    enabled: asking,
    gcTime: 0,
  });
  const { mutate, isPending, isError, data } = useMutation({
    mutationKey: key,
    mutationFn: () => actions().continueSuggestion(id),
  });
  return {
    available,
    open: () => mutate(),
    opening: isPending,
    failure: isError ? unavailable : data && !data.ok ? data.error : null,
  };
}
