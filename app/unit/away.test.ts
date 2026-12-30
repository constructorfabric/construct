import { describe, expect, it } from 'vitest';
import { Return, ScreenOn } from '../src/away';
import type { VaultStatus } from '../src/vault-protocol';

const open: VaultStatus = {
  state: 'unlocked',
  privacy: { enabled: false, asked: true, minutes: 10 },
};
const closed: VaultStatus = { ...open, state: 'locked' };

/** Looks once a second, as the app does, with the person at the computer the whole time. */
function looks(back: Return, status: VaultStatus, times: number, idleSeconds = 0): boolean[] {
  return Array.from({ length: times }, () => back.look(status, idleSeconds));
}

describe('Return', () => {
  it('opens memory again, once, when the person has unlocked the screen', () => {
    const back = new Return();
    back.left('screen');
    expect(looks(back, closed, 5)).toEqual([false, false, false, false, false]);
    back.returned('screen');
    expect(looks(back, closed, 6)).toEqual([false, false, true, false, false, false]);
  });

  it('waits until the person is at the computer', () => {
    const back = new Return();
    back.left('sleep');
    back.returned('sleep');
    expect(looks(back, closed, 10, 60)).not.toContain(true);
    expect(looks(back, closed, 3)).toEqual([false, false, true]);
  });

  it('waits until every reason to be away is over', () => {
    const back = new Return();
    back.left('sleep');
    back.left('screen');
    back.returned('sleep');
    expect(looks(back, closed, 5)).not.toContain(true);
    back.returned('screen');
    expect(looks(back, closed, 3)).toContain(true);
  });

  it('opens memory that closed when the screen went off without a lock', () => {
    const back = new Return();
    back.look(open, 119);
    back.look(closed, 120);
    expect(looks(back, closed, 3)).toEqual([false, false, true]);
  });

  it('leaves memory closed when it closed under the hands of the person', () => {
    const back = new Return();
    back.look(open, 0);
    expect(looks(back, closed, 10)).not.toContain(true);
  });

  it('never opens memory that asks who the person is, or that failed to open', () => {
    const answers: VaultStatus[] = [
      { ...closed, privacy: { enabled: true, asked: true, minutes: 10 } },
      { state: 'locked', existing: true, privacy: { enabled: true, asked: false, minutes: 10 } },
      { state: 'locked' },
      { ...closed, error: 'Could not open encrypted memory.' },
      { state: 'error' },
      { ...closed, state: 'locking' },
    ];
    for (const status of answers) {
      const back = new Return();
      back.left('screen');
      back.returned('screen');
      expect(looks(back, status, 10)).not.toContain(true);
    }
  });

  it('forgets that the person was away once memory is open', () => {
    const back = new Return();
    back.left('screen');
    back.returned('screen');
    back.look(open, 0);
    expect(looks(back, closed, 10)).not.toContain(true);
  });
});

describe('ScreenOn', () => {
  function screen(answers: (boolean | null)[]): { on: ScreenOn; log: string[] } {
    const log: string[] = [];
    const on = new ScreenOn({
      running: () => Promise.resolve(answers.shift() ?? null),
      hold: () => {
        log.push('hold');
        return 7;
      },
      release: (id) => log.push(`release ${String(id)}`),
    });
    return { on, log };
  }

  it('keeps the screen on while a setup runs, and no longer', async () => {
    const { on, log } = screen([false, true, true, false, false]);
    for (let i = 0; i < 5; i += 1) await on.look(open);
    expect(log).toEqual(['hold', 'release 7']);
  });

  it('lets the screen go when memory closes', async () => {
    const { on, log } = screen([true]);
    await on.look(open);
    await on.look(closed);
    expect(log).toEqual(['hold', 'release 7']);
  });

  it('does not keep the screen on for a person who wants memory locked', async () => {
    const { on, log } = screen([true, true]);
    await on.look({ ...open, privacy: { enabled: true, asked: true, minutes: 10 } });
    await on.look({ state: 'unlocked' });
    expect(log).toEqual([]);
  });

  it('goes on through one late answer, not through an agent that stays silent', async () => {
    const { on, log } = screen([true, null, true, null, null, null]);
    for (let i = 0; i < 5; i += 1) await on.look(open);
    expect(log).toEqual(['hold']);
    await on.look(open);
    expect(log).toEqual(['hold', 'release 7']);
  });

  it('does not hold the screen for an answer that came after the end', async () => {
    let answer: (running: boolean) => void = () => undefined;
    const log: string[] = [];
    const on = new ScreenOn({
      running: () => new Promise((resolve) => (answer = resolve)),
      hold: () => log.push('hold'),
      release: () => log.push('release'),
    });
    const look = on.look(open);
    on.stop();
    answer(true);
    await look;
    expect(log).toEqual([]);
  });
});
