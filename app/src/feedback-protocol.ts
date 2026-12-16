/** What the feedback window sends: the text, and a like (`true`), a dislike (`false`) or neither. */
export interface FeedbackInput {
  readonly text: string;
  readonly liked: boolean | null;
}

export type FeedbackResult = { readonly ok: true } | { readonly ok: false; readonly error: string };

export interface FeedbackApi {
  /** Posts the feedback to the feedback service, from the main process. */
  readonly sendFeedback: (input: FeedbackInput) => Promise<FeedbackResult>;
  /** Closes the feedback window. */
  readonly closeFeedback: () => Promise<void>;
}

export const FEEDBACK_SEND_CHANNEL = 'feedback:send';
export const FEEDBACK_CLOSE_CHANNEL = 'feedback:close';

/** The part of the window's address after `#` that makes the page the feedback window. */
export const FEEDBACK_HASH = 'feedback';
