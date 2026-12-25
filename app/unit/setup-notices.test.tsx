import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it, vi } from 'vitest';
import { MemorySetupNotice } from '../src/ui/MemorySetupNotice';
import { SetupLeft } from '../src/ui/SetupLeft';

function notice(memory: 'rebuilding' | 'incomplete' | undefined): string {
  return renderToStaticMarkup(<MemorySetupNotice memory={memory} onOpenSetup={vi.fn()} />);
}

function left(progress: { read: number; total: number } | undefined): string {
  return renderToStaticMarkup(<SetupLeft id="left" progress={progress} className={undefined} />);
}

describe('what Memory says of a setup', () => {
  it('says nothing while Memory is whole', () => {
    expect(notice(undefined)).toBe('');
  });

  it('tells a setup that goes from one that did not finish, and leads to it', () => {
    expect(notice('rebuilding')).toContain('is building Memory again');
    expect(notice('incomplete')).toContain('did not finish');
    for (const memory of ['rebuilding', 'incomplete'] as const) {
      expect(notice(memory)).toContain('memory-open-setup');
    }
  });
});

describe('what is left of a run', () => {
  it('counts the sessions that are read and the ones that are left', () => {
    expect(left({ read: 24, total: 62 })).toContain('24 of 62 sessions read, 38 left.');
    expect(left({ read: 62, total: 62 })).toContain('All 62 sessions are read.');
  });

  it('says that a run pauses with Construct, with no count too', () => {
    expect(left(undefined)).not.toContain('sessions');
    expect(left(undefined)).toContain('the setup pauses');
  });
});
