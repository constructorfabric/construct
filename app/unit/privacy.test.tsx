import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import { PrivacySection } from '../src/ui/PrivacySection';
import { ActiveVault } from '../src/ui/VaultSettings';

function section(enabled: boolean, minutes: number, archive = false): string {
  return renderToStaticMarkup(
    <ActiveVault.Provider
      value={{
        state: 'unlocked',
        space: 'work',
        migration: false,
        archive,
        routes: {},
        privacy: { enabled, minutes, asked: true },
      }}
    >
      <PrivacySection />
    </ActiveVault.Provider>,
  );
}

describe('Privacy settings', () => {
  it('stays absent on platforms without protected spaces', () => {
    expect(renderToStaticMarkup(<PrivacySection />)).toBe('');
  });

  it('disables the inactivity limit and Lock now when protection is off', () => {
    const html = section(false, 10);
    expect(html).toMatch(/<select(?=[^>]*id="privacy-idle")[^>]*disabled/);
    expect(html).toMatch(/<button(?=[^>]*id="privacy-now")[^>]*disabled/);
    expect(html).toMatch(/<option[^>]*selected[^>]*>10 minutes/);
  });

  it('keeps review available only for an existing archive, even without automatic locking', () => {
    expect(section(false, 10, true)).toContain('id="privacy-review"');
    expect(section(true, 10)).not.toContain('id="privacy-review"');
  });

  it('shows only the supported inactivity limits, with the agent’s selection', () => {
    const html = section(true, 30);
    expect(html).toContain('Require Touch ID');
    expect(html).toContain('Auto-lock after');
    expect(html).toContain('⌘⇧L');
    expect(html.match(/<option /g)).toHaveLength(5);
    expect(html).toMatch(/<option[^>]*selected[^>]*>30 minutes/);
    expect(html).toContain('1 minute<');
    expect(html).toContain('1 hour<');
  });
});
