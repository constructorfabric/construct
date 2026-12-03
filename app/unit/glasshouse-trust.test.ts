import { describe, expect, it } from 'vitest';
import {
  allowsTrustedCheck,
  allowsTrustedPermission,
  isTrusted,
  screenToShare,
  trustedOriginOf,
  trustedOrigins,
} from '../src/glasshouse-trust';

const trusted = ['https://exam.example'];

describe('trusted origins', () => {
  it('keeps https origins and http on this computer, and drops everything else', () => {
    expect(trustedOriginOf('https://exam.example/path?q=1')).toBe('https://exam.example');
    expect(trustedOriginOf('http://localhost:8080/x')).toBe('http://localhost:8080');
    expect(trustedOriginOf('http://127.0.0.1:3000')).toBe('http://127.0.0.1:3000');
    for (const bad of [
      'http://exam.example',
      'ftp://exam.example',
      'exam.example',
      '',
      'javascript:1',
      null,
      5,
    ]) {
      expect(trustedOriginOf(bad), String(bad)).toBeNull();
    }
  });

  it('reads the environment and the packaged list, drops typos and repeats', () => {
    expect(
      trustedOrigins(
        { CONSTRUCT_GLASSHOUSE_TRUSTED: 'https://a.example, nonsense ,https://b.example/x' },
        'https://a.example,http://c.example',
      ),
    ).toEqual(['https://a.example', 'https://b.example']);
    expect(trustedOrigins({})).toEqual([]);
  });

  it('does not match a look-alike or a sub-domain', () => {
    expect(isTrusted('https://exam.example/a', trusted)).toBe(true);
    expect(isTrusted('https://exam.example.evil.test/', trusted)).toBe(false);
    expect(isTrusted('https://sub.exam.example/', trusted)).toBe(false);
    expect(isTrusted('http://exam.example/', trusted)).toBe(false);
  });
});

describe('what a trusted page gets', () => {
  const from = (requestingUrl: string, mediaTypes?: string[]) => ({ requestingUrl, mediaTypes });

  it('gets the camera, the microphone and the screen share, and nothing else', () => {
    expect(
      allowsTrustedPermission('media', from('https://exam.example/', ['video', 'audio']), trusted),
    ).toBe(true);
    expect(
      allowsTrustedPermission('media', from('https://exam.example/', ['video']), trusted),
    ).toBe(true);
    expect(allowsTrustedPermission('display-capture', from('https://exam.example/'), trusted)).toBe(
      true,
    );
    expect(allowsTrustedPermission('clipboard-read', from('https://exam.example/'), trusted)).toBe(
      true,
    );
    expect(allowsTrustedPermission('clipboard-read', from('https://other.example/'), trusted)).toBe(
      false,
    );
    for (const other of ['geolocation', 'notifications', 'fullscreen', 'midi', 'hid']) {
      expect(allowsTrustedPermission(other, from('https://exam.example/'), trusted), other).toBe(
        false,
      );
    }
  });

  it('refuses media that is not the camera or the microphone, and a request that names no type', () => {
    expect(
      allowsTrustedPermission('media', from('https://exam.example/', ['video', 'screen']), trusted),
    ).toBe(false);
    expect(allowsTrustedPermission('media', from('https://exam.example/', []), trusted)).toBe(
      false,
    );
    expect(allowsTrustedPermission('media', from('https://exam.example/'), trusted)).toBe(false);
  });

  it('refuses a page that is not trusted, and every page when nothing is trusted', () => {
    expect(
      allowsTrustedPermission('media', from('https://other.example/', ['video']), trusted),
    ).toBe(false);
    expect(allowsTrustedPermission('media', from('https://exam.example/', ['video']), [])).toBe(
      false,
    );
    expect(allowsTrustedPermission('media', {}, trusted)).toBe(false);
  });

  it('answers a check the same way', () => {
    expect(allowsTrustedCheck('media', 'https://exam.example', 'audio', trusted)).toBe(true);
    expect(allowsTrustedCheck('media', 'https://exam.example', 'unknown', trusted)).toBe(true);
    expect(allowsTrustedCheck('media', 'https://other.example', 'video', trusted)).toBe(false);
    expect(allowsTrustedCheck('geolocation', 'https://exam.example', undefined, trusted)).toBe(
      false,
    );
  });

  it('shares the first screen with a trusted page only', () => {
    expect(screenToShare('https://exam.example', ['a', 'b'], trusted)).toBe('a');
    expect(screenToShare('https://exam.example', [], trusted)).toBeNull();
    expect(screenToShare('https://other.example', ['a'], trusted)).toBeNull();
    expect(screenToShare(undefined, ['a'], trusted)).toBeNull();
  });
});
