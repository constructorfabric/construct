import { actions, reads } from './bridge';
import {
  queryOptions,
  useMutation,
  useQuery,
  useQueryClient,
  type QueryClient,
} from '@tanstack/react-query';
import { createContext, useContext, useEffect, useId, useRef, useState } from 'react';
import { LOG_TIME_OPTION, timeCardOf } from '../../suggestions-protocol';
import type { SuggestionInstructResult, SuggestionReplyResult } from '../../suggestions-protocol';

export type AgentReach = number | 'waiting' | 'absent';
export const SuggestionAgent = createContext<AgentReach>('waiting');
const unavailable = 'the app could not ask the agent';
const listKey = (agent: AgentReach) => ['suggestions', agent, 'list'] as const;

/** Keep the previous PID while status is unknown. A confirmed stop breaks that association. */
export function useListOwner(agent: AgentReach): AgentReach {
  const [known, setKnown] = useState(agent);
  if (agent === 'waiting') return known;
  if (known !== agent) setKnown(agent);
  return agent;
}

function listOptions(agent: AgentReach) {
  return queryOptions({
    queryKey: listKey(agent),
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

export function useSuggestionList(agent: AgentReach, owner: AgentReach) {
  const client = useQueryClient();
  useEffect(() => {
    if (agent === 'waiting') void client.cancelQueries({ queryKey: listKey(owner) });
    if (agent !== 'waiting')
      client.removeQueries({
        queryKey: ['suggestions'],
        type: 'inactive',
        predicate: (q) => typeof q.queryKey[1] === 'number' && q.queryKey[1] !== agent,
      });
  }, [agent, owner, client]);
  return useQuery({
    ...listOptions(owner),
    enabled: typeof agent === 'number',
    refetchInterval: 5000,
    refetchOnWindowFocus: true,
  });
}

async function reconcile(client: QueryClient, agent: AgentReach): Promise<void> {
  // A previously started list read may still contain a card the command removed.
  const filter = { queryKey: listKey(agent), exact: true, type: 'active' as const };
  await client.cancelQueries(filter);
  await client.refetchQueries(filter);
}

export type SuggestionAction =
  | { kind: 'dismiss' | 'close' | 'reply' | 'instruct'; id: string }
  | { kind: 'choose'; id: string; option: string };

export function useSuggestionCommand(agent: AgentReach) {
  const client = useQueryClient();
  // User text never becomes a mutation variable. Consume it as soon as the command starts.
  const words = useRef(new Map<string, string>());
  const { mutateAsync } = useMutation({
    mutationKey: ['suggestions', agent, 'action'],
    mutationFn: async (
      action: SuggestionAction,
    ): Promise<SuggestionReplyResult | SuggestionInstructResult> => {
      const { id } = action;
      const api = actions();
      const text = words.current.get(id);
      words.current.delete(id);
      if (!client.getQueryState(listKey(agent))) return { ok: false, error: unavailable };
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
    onSettled: () => reconcile(client, agent),
  });
  return (action: SuggestionAction, text?: string) => {
    if (text !== undefined) words.current.set(action.id, text);
    return mutateAsync(action).catch(() => ({ ok: false as const, error: unavailable }));
  };
}

export function useTimeCard(agent: AgentReach) {
  const owner = useListOwner(agent);
  const client = useQueryClient();
  // Only the workspace owns the interval. This observer selects a single card.
  const { data } = useQuery({ ...listOptions(owner), enabled: false, select: timeCardOf });
  useEffect(() => {
    const again = () => {
      void client.refetchQueries(
        { queryKey: listKey(agent), type: 'active' },
        { cancelRefetch: false },
      );
    };
    window.addEventListener('focus', again);
    return () => window.removeEventListener('focus', again);
  }, [client, agent]);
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
  const agent = useContext(SuggestionAgent);
  const owner = useId();
  // Only the opaque revision goes into a key. Keep the last preview while the user types.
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
  return useQuery({
    queryKey: ['suggestions', agent, 'preview', id, option, owner, input.revision],
    queryFn: async () => {
      const result = await reads().previewSuggestion(id, option, input.words);
      if (!result.ok) throw new Error(unavailable);
      return result;
    },
    enabled:
      typeof agent === 'number' &&
      input.id === id &&
      input.option === option &&
      input.words === instruction,
    placeholderData: (previous, query) =>
      query?.queryKey[1] === agent && query.queryKey[3] === id && query.queryKey[4] === option
        ? previous
        : undefined,
    gcTime: 0,
  }).data;
}

export function useContinuation(id: string, status: string) {
  const agent = useContext(SuggestionAgent);
  const key = ['suggestions', agent, 'continue', id, status];
  const { data: available } = useQuery({
    queryKey: key,
    queryFn: async () => {
      const result = await reads().canContinueSuggestion(id);
      return result.ok && result.available ? result.mode : null;
    },
    enabled: typeof agent === 'number',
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
