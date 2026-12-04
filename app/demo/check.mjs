/* global console, process, setTimeout */
// Starts the app the way the end-to-end tests do (Electron on this folder, which needs a build:
// `npm run package` once, with CONSTRUCT_GLASSHOUSE_TRUSTED=http://localhost:8765), points the
// Glasshouse page at the stand-in site and checks what the page was and was not given.
// Run it from `app/`: `node demo/check.mjs`. It uses a fake camera, so it asks the system for nothing.
import { mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { _electron as electron } from '@playwright/test';
import { startSite } from './stand-in-site.mjs';

const appDir = path.resolve(import.meta.dirname, '..');
const site = await startSite(8765);
const userData = mkdtempSync(path.join(tmpdir(), 'cb-demo-'));
writeFileSync(path.join(userData, 'move-declined'), '');
let failures = 0;
const check = (name, ok, detail = '') => {
  console.log(`${ok ? 'PASS' : 'FAIL'}  ${name}${detail ? `  (${detail})` : ''}`);
  if (!ok) failures += 1;
};
const waitFor = async (what, test, ms = 15000) => {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    if (test()) return true;
    await new Promise((resolve) => setTimeout(resolve, 150));
  }
  console.log(`      timed out waiting for ${what}`);
  return false;
};
const valueOf = (origin, name) =>
  site.reports.findLast((r) => r.origin === origin && r.name === name)?.value;

const app = await electron.launch({
  args: [
    appDir,
    '--no-sandbox',
    '--use-fake-device-for-media-stream',
    `--user-data-dir=${userData}`,
  ],
  env: { ...process.env, CONSTRUCT_GLASSHOUSE_URL: 'http://localhost:8765/' },
});
try {
  const page = await app.firstWindow();
  await page.getByRole('button', { name: 'Glasshouse', exact: true }).click();
  check(
    'the start address opens in the Glasshouse page',
    await waitFor('first hit', () => site.hits.includes('/')),
  );

  // Runs the checks inside the page, with a user gesture (a screen share needs one).
  const runChecks = () =>
    app.evaluate(async ({ BrowserWindow }) => {
      const window = BrowserWindow.getAllWindows()[0];
      const view = window.contentView.children.find((child) => child.webContents);
      await view.webContents.executeJavaScript('window.runChecks()', true);
    });

  await runChecks();
  const trusted = 'http://localhost:8765';
  check(
    'trusted origin: camera and microphone',
    /^ok, tracks (video\+audio|audio\+video)$/.test(valueOf(trusted, 'camera+microphone') ?? ''),
    valueOf(trusted, 'camera+microphone'),
  );
  // The screen needs the real system permission and a real display: it may be refused here.
  console.log(`INFO  trusted origin: screen share answered "${valueOf(trusted, 'screen')}"`);
  check(
    'trusted origin: geolocation stays refused',
    /refused|denied/i.test(valueOf(trusted, 'geolocation') ?? ''),
    valueOf(trusted, 'geolocation'),
  );
  check(
    'trusted origin: notifications stay refused',
    valueOf(trusted, 'notifications') !== 'granted',
    valueOf(trusted, 'notifications'),
  );

  // The same site under another origin (127.0.0.1 is not the trusted `localhost`) gets nothing.
  await page.getByLabel('Address').fill('http://127.0.0.1:8765/');
  await page.getByLabel('Address').press('Enter');
  await waitFor('second origin', () => site.hits.length > 1);
  await new Promise((resolve) => setTimeout(resolve, 1000));
  await runChecks();
  const other = 'http://127.0.0.1:8765';
  check(
    'other origin: camera refused',
    /refused/.test(valueOf(other, 'camera+microphone') ?? ''),
    valueOf(other, 'camera+microphone'),
  );
  check(
    'other origin: screen refused',
    /refused/.test(valueOf(other, 'screen') ?? ''),
    valueOf(other, 'screen'),
  );

  // A deep link (what macOS sends as `open-url`): a trusted address opens, any other does not.
  const before = site.hits.length;
  await app.evaluate(({ app: electronApp }) => {
    electronApp.emit(
      'open-url',
      { preventDefault() {} },
      'construct://glasshouse?url=' + encodeURIComponent('http://localhost:8765/from-link'),
    );
  });
  check(
    'deep link to a trusted address opens it',
    await waitFor('link hit', () => site.hits.includes('/from-link')),
  );
  const afterTrusted = site.hits.length;
  await app.evaluate(({ app: electronApp }) => {
    electronApp.emit(
      'open-url',
      { preventDefault() {} },
      'construct://glasshouse?url=' + encodeURIComponent('http://127.0.0.1:8765/refused-link'),
    );
  });
  await new Promise((resolve) => setTimeout(resolve, 1500));
  check(
    'deep link to another address is refused',
    !site.hits.includes('/refused-link') && site.hits.length === afterTrusted,
  );
  void before;
} finally {
  await app.close().catch(() => undefined);
  site.close();
}
console.log(failures === 0 ? '\nALL CHECKS PASSED' : `\n${failures} CHECK(S) FAILED`);
process.exit(failures === 0 ? 0 : 1);
