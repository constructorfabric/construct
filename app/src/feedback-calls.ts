import { isRecord } from './agent-json';
import { webAddress } from './external';
import { isEmail } from './feedback-draft';
import type { FeedbackContext, FeedbackInput, FeedbackResult } from './feedback-protocol';
import { t } from './translation';

const defaultAddress = 'http://localhost:8080';

/** The variable of the app's environment that replaces the address of the feedback service. */
const FEEDBACK_ADDRESS_VARIABLE = 'CONSTRUCT_FEEDBACK_URL';

// Put in by `vite.main.config.mts` from `CONSTRUCT_FEEDBACK_URL` in the environment of the build.
// It is not defined in the unit tests.
declare const __FEEDBACK_PACKAGED_ADDRESS__: string | undefined;

const feedbackPath = '/feedback/v1/feedback';
const postDeadlineMs = 10_000;

/**
 * The service's address: the environment's when it is a web address, else the one fixed when the
 * app was built, else `http://localhost:8080`. A value that is no web address is ignored, with a
 * line in the log.
 */
export function feedbackAddress(
  env: Readonly<Record<string, string | undefined>>,
  packaged: string | undefined = typeof __FEEDBACK_PACKAGED_ADDRESS__ === 'undefined'
    ? undefined
    : __FEEDBACK_PACKAGED_ADDRESS__,
): string {
  const fromEnv = env[FEEDBACK_ADDRESS_VARIABLE]?.trim() ?? '';
  const fromBuild = packaged?.trim() ?? '';
  for (const [source, value] of [
    [FEEDBACK_ADDRESS_VARIABLE, fromEnv],
    ['the build', fromBuild],
  ]) {
    const address = webAddress(value);
    if (address !== null) {
      return address.replace(/\/+$/, '');
    }
    if (value !== '') {
      console.warn(`feedback address from ${source} is not a web address; it is ignored`);
    }
  }
  return defaultAddress;
}

function isInput(value: unknown): value is FeedbackInput {
  return (
    isRecord(value) &&
    typeof value.text === 'string' &&
    (value.liked === null || typeof value.liked === 'boolean') &&
    (value.screenshot === null || typeof value.screenshot === 'string') &&
    (value.email === null || (typeof value.email === 'string' && isEmail(value.email)))
  );
}

/**
 * The handler of `sendFeedback`: posts the text, the like or dislike, the person's full name (when
 * the system tells it), the screenshot (when there is one), the email (when the person may be
 * contacted), the app's version, the system and the page (when the window has them) and `computer`
 * to the service, and says whether the service took it.
 */
export function createFeedbackHandler(options: {
  readonly address: string;
  readonly readName: () => string;
  readonly context: () => FeedbackContext | null;
}): (input: unknown) => Promise<FeedbackResult> {
  return async (input) => {
    // A like or a dislike is feedback on its own; without one, the text is all there is.
    if (!isInput(input) || (input.text.trim() === '' && input.liked === null)) {
      return { ok: false, error: t('Feedback.Empty') };
    }
    const name = options.readName();
    const context = options.context();
    const body = {
      text: input.text.trim() === '' ? '' : input.text,
      ...(input.liked === null ? {} : { liked: input.liked }),
      ...(name === '' ? {} : { name }),
      ...(input.screenshot === null ? {} : { screenshot: input.screenshot }),
      ...(input.email === null ? {} : { email: input.email.trim() }),
      ...(context === null ? {} : { app_version: context.appVersion, system: context.system }),
      ...(context === null || context.page === '' ? {} : { page: context.page }),
      source: 'computer',
    };
    try {
      const reply = await fetch(`${options.address}${feedbackPath}`, {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify(body),
        signal: AbortSignal.timeout(postDeadlineMs),
      });
      return reply.ok
        ? { ok: true }
        : { ok: false, error: t('Feedback.Refused', { status: reply.status }) };
    } catch (error) {
      // What went wrong goes to the log, which holds neither the name nor the text.
      console.error('feedback was not sent:', error instanceof Error ? error.message : error);
      return { ok: false, error: t('Feedback.Unreachable') };
    }
  };
}
