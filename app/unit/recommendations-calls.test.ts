import { afterEach, describe, expect, it } from 'vitest';
import { createRecommendationsHandlers } from '../src/recommendations-calls';
import { startFakeAgent } from './fake-agent';

const day = { label: '2026-11-16', start: '2026-11-16T00:00:00Z', end: '2026-11-17T00:00:00Z' };

type Agent = Awaited<ReturnType<typeof startFakeAgent>>;
let agent: Agent | null = null;

afterEach(async () => {
  await agent?.close();
  agent = null;
});

async function handlersFor(reply: string): Promise<{
  readonly handlers: ReturnType<typeof createRecommendationsHandlers>;
  readonly agent: Agent;
}> {
  const started = await startFakeAgent(() => reply);
  agent = started;
  return {
    handlers: createRecommendationsHandlers({
      env: { XDG_RUNTIME_DIR: started.runtimeDir },
      platform: 'linux',
    }),
    agent: started,
  };
}

describe('the recommendations handler', () => {
  it('asks the agent for the days and gives the cards', async () => {
    const { handlers, agent: fake } = await handlersFor(
      JSON.stringify({ ok: true, state: 'done', recommendations: [] }),
    );
    expect(await handlers.get({ days: [day] })).toEqual({
      ok: true,
      state: 'done',
      recommendations: [],
    });
    expect(fake.lines).toEqual([`recommendations ${JSON.stringify({ days: [day] })}`]);
  });

  it('refuses a request from the window that is not in the form the app accepts, and asks nothing', async () => {
    const { handlers, agent: fake } = await handlersFor('{}');
    const result = await handlers.get({ days: [day], also: true });
    expect(result.ok).toBe(false);
    expect(fake.lines).toEqual([]);
  });

  it('gives the error of an agent that does not know the command', async () => {
    const { handlers } = await handlersFor('{"error":"unknown command"}');
    expect(await handlers.get({ days: [day] })).toEqual({ ok: false, error: 'unknown command' });
  });

  it('gives a failure, not a throw, for a reply that is not in the form agreed', async () => {
    const { handlers } = await handlersFor('{"status":"running"}');
    const result = await handlers.get({ days: [day] });
    expect(result.ok).toBe(false);
  });
});
