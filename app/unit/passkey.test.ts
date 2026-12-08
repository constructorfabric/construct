import vm from 'node:vm';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { StandInDebugger, made } from './electron-stand-in';

vi.mock('electron', async () => (await import('./electron-stand-in')).electron);

const {
  PASSKEY_ASKED,
  PASSKEY_BINDING,
  PASSKEY_SETTLED,
  accountLabel,
  chooseAccount,
  passkeyScript,
  watchPasskeyRequests,
} = await import('../src/passkey');

const accounts = [
  { credentialId: 'a', name: 'alice@example.com', displayName: 'Alice' },
  { credentialId: 'b', name: 'bob@example.com' },
  { credentialId: 'c', displayName: 'Carol' },
  { credentialId: 'd' },
];

describe('accountLabel', () => {
  it('shows the name and the address of an account, whichever of them it has', () => {
    expect(accountLabel({ name: 'alice@example.com', displayName: 'Alice' })).toBe(
      'Alice (alice@example.com)',
    );
    expect(accountLabel({ name: 'bob@example.com' })).toBe('bob@example.com');
    expect(accountLabel({ displayName: 'Carol' })).toBe('Carol');
    expect(accountLabel({ name: 'dave', displayName: 'dave' })).toBe('dave');
    expect(accountLabel({})).toBe('Account without a name');
  });
});

describe('chooseAccount', () => {
  beforeEach(() => {
    made.reset();
  });

  const window = { isDestroyed: () => false } as never;

  it('answers with the account of the button the person pressed', async () => {
    made.button = 2;
    await expect(chooseAccount(window, { relyingPartyId: 'example.com', accounts })).resolves.toBe(
      'c',
    );
    expect(made.asked[0]).toMatchObject({
      window,
      options: { defaultId: 0, cancelId: accounts.length, noLink: true },
    });
  });

  it('answers with nothing for Cancel, and asks nobody when the window is gone', async () => {
    made.button = accounts.length;
    await expect(
      chooseAccount(window, { relyingPartyId: 'example.com', accounts }),
    ).resolves.toBeUndefined();
    made.asked.length = 0;
    const gone = { isDestroyed: () => true } as never;
    await expect(
      chooseAccount(gone, { relyingPartyId: 'example.com', accounts }),
    ).resolves.toBeUndefined();
    await expect(
      chooseAccount(null, { relyingPartyId: 'example.com', accounts }),
    ).resolves.toBeUndefined();
    expect(made.asked).toEqual([]);
  });
});

describe('watchPasskeyRequests', () => {
  const watched = () => {
    const contents = { debugger: new StandInDebugger() };
    const waiting: boolean[] = [];
    watchPasskeyRequests(contents as never, (on) => waiting.push(on));
    return { debug: contents.debugger, waiting };
  };

  it('puts the binding and the script in place before the first document runs', () => {
    const { debug } = watched();
    expect(debug.attached).toBe(true);
    expect(debug.commands).toEqual([
      { method: 'Page.enable', params: undefined },
      { method: 'Runtime.enable', params: undefined },
      { method: 'Runtime.addBinding', params: { name: PASSKEY_BINDING } },
      {
        method: 'Page.addScriptToEvaluateOnNewDocument',
        params: { source: passkeyScript, runImmediately: true },
      },
    ]);
  });

  it('tells when a request starts waiting and when it ends', () => {
    const { debug, waiting } = watched();
    debug.callBinding(PASSKEY_BINDING, PASSKEY_ASKED);
    debug.callBinding(PASSKEY_BINDING, PASSKEY_SETTLED);
    expect(waiting).toEqual([true, false]);
  });

  it('ignores another binding, another payload and other messages', () => {
    const { debug, waiting } = watched();
    debug.callBinding('somethingElse', PASSKEY_ASKED);
    debug.callBinding(PASSKEY_BINDING, 'whatever');
    debug.fire('message', {}, 'Page.frameNavigated', { name: PASSKEY_BINDING, payload: 'asked' });
    debug.fire('message', {}, 'Runtime.bindingCalled', null);
    expect(waiting).toEqual([]);
  });

  it('says nothing where another debugger is on the page', () => {
    const contents = { debugger: new StandInDebugger() };
    contents.debugger.busy = true;
    const waiting: boolean[] = [];
    watchPasskeyRequests(contents as never, (on) => waiting.push(on));
    expect(contents.debugger.commands).toEqual([]);
    contents.debugger.callBinding(PASSKEY_BINDING, PASSKEY_ASKED);
    expect(waiting).toEqual([]);
  });
});

/** The script run in a page that has a `CredentialsContainer`, as Chromium has, and the binding. */
function pageWith(answer: (options: unknown) => Promise<unknown>, binding = true) {
  const reports: string[] = [];
  const calls: { self: unknown; args: unknown[] }[] = [];
  class CredentialsContainer {
    get(...args: unknown[]): Promise<unknown> {
      calls.push({ self: this, args });
      return answer(args[0]);
    }
    create(...args: unknown[]): Promise<unknown> {
      calls.push({ self: this, args });
      return answer(args[0]);
    }
  }
  const page: Record<string, unknown> = { CredentialsContainer };
  if (binding) {
    page[PASSKEY_BINDING] = (payload: string) => reports.push(payload);
  }
  const before = CredentialsContainer.prototype.get;
  vm.runInNewContext(passkeyScript, page);
  return {
    page,
    reports,
    calls,
    before,
    after: CredentialsContainer.prototype.get,
    credentials: new CredentialsContainer(),
  };
}

/** A promise that is settled when the test says so. */
function held() {
  let resolve: (value: unknown) => void = () => undefined;
  let reject: (reason: unknown) => void = () => undefined;
  const promise = new Promise<unknown>((on, off) => {
    resolve = on;
    reject = off;
  });
  return { promise, resolve, reject };
}

const publicKey = { publicKey: { challenge: new Uint8Array(1) } };
const tick = () => new Promise((done) => setTimeout(done, 0));

describe('the script of the page', () => {
  it('takes the binding off the page, and keeps reporting through it', async () => {
    const { page, reports, credentials } = pageWith(() => Promise.resolve('ok'));
    expect(page[PASSKEY_BINDING]).toBeUndefined();
    await credentials.get(publicKey);
    expect(reports).toEqual([PASSKEY_ASKED, PASSKEY_SETTLED]);
  });

  it('reports a request for a public key while it waits, and passes everything on', async () => {
    const request = held();
    const { reports, calls, credentials } = pageWith(() => request.promise);
    const result = credentials.get(publicKey, 'second');
    expect(reports).toEqual([PASSKEY_ASKED]);
    expect(calls).toEqual([{ self: credentials, args: [publicKey, 'second'] }]);
    request.resolve('the credential');
    await expect(result).resolves.toBe('the credential');
    expect(reports).toEqual([PASSKEY_ASKED, PASSKEY_SETTLED]);
  });

  it('reports a request that creates a credential, and one that fails', async () => {
    const request = held();
    const { reports, credentials } = pageWith(() => request.promise);
    const result = credentials.create(publicKey);
    expect(reports).toEqual([PASSKEY_ASKED]);
    request.reject(new Error('NotAllowedError'));
    await expect(result).rejects.toThrow('NotAllowedError');
    expect(reports).toEqual([PASSKEY_ASKED, PASSKEY_SETTLED]);
  });

  it('reports the end only when the last of the requests that overlap has ended', async () => {
    const first = held();
    const second = held();
    const answers = [first.promise, second.promise];
    const { reports, credentials } = pageWith(() => answers.shift() ?? Promise.resolve());
    void credentials.get(publicKey).catch(() => undefined);
    void credentials.get(publicKey).catch(() => undefined);
    // The newer request replaces the older one, which the browser rejects.
    first.reject(new Error('aborted'));
    await tick();
    expect(reports).toEqual([PASSKEY_ASKED]);
    second.resolve('done');
    await tick();
    expect(reports).toEqual([PASSKEY_ASKED, PASSKEY_SETTLED]);
  });

  it('does not report the browser autofill, a password, or a call with no options', async () => {
    const { reports, credentials } = pageWith(() => Promise.resolve(null));
    await credentials.get({ ...publicKey, mediation: 'conditional' });
    await credentials.get({ password: true });
    await credentials.get();
    expect(reports).toEqual([]);
  });

  it('gives the page what the browser gave, whatever the options are made of', async () => {
    const { reports, credentials } = pageWith(() => Promise.resolve('ok'));
    const hostile = {
      get publicKey(): never {
        throw new Error('a getter that throws');
      },
    };
    await expect(credentials.get(hostile)).resolves.toBe('ok');
    expect(reports).toEqual([]);
  });

  it('keeps the method a method of the same name, and leaves a page with no binding alone', () => {
    const watched = pageWith(() => Promise.resolve('ok'));
    expect(watched.after).not.toBe(watched.before);
    expect(watched.after.name).toBe('get');
    // The page cannot tell the method apart by what a loop over the instance shows.
    expect(Object.keys(watched.credentials)).toEqual([]);

    const bare = pageWith(() => Promise.resolve('ok'), false);
    expect(bare.after).toBe(bare.before);
  });
});
