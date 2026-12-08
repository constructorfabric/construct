import { defineConfig } from '@playwright/test';
import { TEST_RUN_VARIABLE } from './src/agent-service';

// Every app a test starts inherits this. The app then refuses to register the agent as a login service
// unless the test gave it a private `HOME` and a stand-in service tool (see `register-agent.spec.ts`),
// so no test run replaces the agent a person has installed on the machine it runs on.
process.env[TEST_RUN_VARIABLE] = '1';

export default defineConfig({
  testDir: 'tests',
  timeout: 60_000,
  workers: 1,
  // On the CI a runner that is busy with other jobs makes the timing tests of the chat (a poll of five seconds,
  // a count of reads in a window) fail now and then, and a run takes 13 minutes. A failed test is run again,
  // twice at most: one that passes on the second try is reported as flaky, not hidden, and one that fails every
  // time still fails the job. A developer's Mac does not retry, so a failure there shows at once.
  retries: process.env.CI ? 2 : 0,
});
