import { defineConfig } from '@playwright/test';
import { TEST_RUN_VARIABLE } from './src/agent-service';
import { useOwnDisplay } from './tests/displays';

// Every app a test starts inherits this. The app then refuses to register the agent as a login service
// unless the test gave it a private `HOME` and a stand-in service tool (see `register-agent.spec.ts`),
// so no test run replaces the agent a person has installed on the machine it runs on.
process.env[TEST_RUN_VARIABLE] = '1';
useOwnDisplay();

export default defineConfig({
  testDir: 'tests',
  timeout: 60_000,
  // The CI says how many tests run at once (`--workers`), each worker on a display of its own. On a
  // developer's desktop they share the clipboard and the focus, so one runs at a time.
  workers: 1,
  globalSetup: './tests/displays.ts',
  // Each test with the time it took, so that a slow one can be found in the log of the CI.
  reporter: 'list',
  // On the CI a runner that is busy with other jobs makes the timing tests of the chat (a poll of five seconds,
  // a count of reads in a window) fail now and then, and a run takes minutes. A failed test is run again,
  // twice at most: one that passes on the second try is reported as flaky, not hidden, and one that fails every
  // time still fails the job. A developer's Mac does not retry, so a failure there shows at once.
  retries: process.env.CI ? 2 : 0,
});
