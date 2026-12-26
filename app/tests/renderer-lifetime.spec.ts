import { expect, test, runningReply, closeChat } from './fixtures';
import { settingsReply } from './dashboard-shared';
import { newHost, fillOnboarding, withHostAndAgent } from './memory-host';

// Run explicitly on a quiet desktop. A fixed byte threshold across Chromium builds is unreliable.
test('renderer heap and listener counts after repeated navigation', async ({ session }, info) => {
  test.skip(process.env.CONSTRUCT_PROFILE_RENDERER !== '1', 'Long-running renderer profile');
  test.setTimeout(300_000);
  const host = newHost(session);
  fillOnboarding(host);
  const answer = (line: string) => {
    if (line === 'settings-get') return settingsReply(true);
    if (line === 'dashboard-get') return JSON.stringify({ document: null });
    if (line === 'suggestions-all') return JSON.stringify({ suggestions: [] });
    if (line === 'chat-list') return JSON.stringify({ conversations: [] });
    return runningReply({});
  };
  await withHostAndAgent(session, host, answer, async (page) => {
    host.announce();
    await closeChat(page);
    const devtools = await page.context().newCDPSession(page);
    const samples: { cycle: number; documents: number; jsEventListeners: number; nodes: number }[] =
      [];
    const cycles = Number(process.env.CONSTRUCT_PROFILE_CYCLES ?? 50);
    if (!Number.isSafeInteger(cycles) || cycles <= 0 || cycles % 10 !== 0)
      throw new Error('Use a positive multiple of 10 for CONSTRUCT_PROFILE_CYCLES');
    const snapshot = async () => {
      const chunks: string[] = [];
      const receive = ({ chunk }: { chunk: string }) => chunks.push(chunk);
      devtools.on('HeapProfiler.addHeapSnapshotChunk', receive);
      try {
        await devtools.send('HeapProfiler.takeHeapSnapshot');
      } finally {
        devtools.off('HeapProfiler.addHeapSnapshotChunk', receive);
      }
      const {
        nodes,
        strings,
        snapshot: { meta },
      } = JSON.parse(chunks.join('')) as {
        nodes: number[];
        strings: string[];
        snapshot: { meta: { node_fields: string[]; node_types: [string[]] } };
      };
      const counts = new Map<string, number>();
      for (let i = 0; i < nodes.length; i += meta.node_fields.length) {
        const kind = meta.node_types[0][nodes[i]!]!;
        const key =
          kind === 'object' || kind === 'native' ? kind + ' ' + strings[nodes[i + 1]!]! : kind;
        counts.set(key, (counts.get(key) ?? 0) + 1);
      }
      return counts;
    };
    let baseline = new Map<string, number>();
    const sample = async (cycle: number) => {
      await devtools.send('HeapProfiler.collectGarbage');
      const { usedSize, embedderHeapUsedSize } = await devtools.send('Runtime.getHeapUsage');
      const dom = await devtools.send('Memory.getDOMCounters');
      const values = { cycle, usedSize, embedderHeapUsedSize, ...dom };
      samples.push(values);
      console.log('Renderer sample', JSON.stringify(values));
      return values;
    };
    const navigate = async (name: string) => {
      await page.getByRole('button', { name, exact: true }).click();
    };
    try {
      for (let cycle = -4; cycle <= cycles; cycle++) {
        await navigate('Memory');
        await expect(page.locator('#memory-cards')).toBeVisible();
        await navigate('My tracker');
        await expect(page.locator('#dashboard-none')).toBeVisible();
        await navigate('Settings');
        await expect(page.getByRole('tab').first()).toBeVisible();
        await navigate('Suggestions');
        await navigate('Status');
        if (cycle >= 0 && cycle % 10 === 0) {
          await page.waitForTimeout(300);
          await sample(cycle);
          if (cycle === 10) baseline = await snapshot();
        }
      }
      // Include the longest inactive-query lifetime and a margin for Chromium timers.
      await page.waitForTimeout(65_000);
      const final = await sample(cycles + 1);
      const last = await snapshot();
      const changes = [...last]
        .map(([key, n]) => ({ key, delta: n - (baseline.get(key) ?? 0) }))
        .sort((a, b) => b.delta - a.delta)
        .slice(0, 25);
      console.log('Heap changes', JSON.stringify(changes));
      for (const counter of ['documents', 'nodes', 'jsEventListeners'] as const) {
        expect(final[counter], counter).toBeLessThanOrEqual(
          Math.max(samples[0]![counter], samples[1]![counter]),
        );
      }
      await info.attach('heap-and-dom', {
        body: JSON.stringify(samples),
        contentType: 'application/json',
      });
    } finally {
      await devtools.detach();
    }
  });
});
