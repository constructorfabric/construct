/**
 * What the feedback window sends: the text, a like (`true`), a dislike (`false`) or neither, and
 * the screenshot (a PNG in base64) when the person keeps it.
 */
export interface FeedbackInput {
  readonly text: string;
  readonly liked: boolean | null;
  readonly screenshot: string | null;
}

/** A web page the app draws over its window, as a PNG in base64, and where it is in the window. */
export interface PictureView {
  readonly x: number;
  readonly y: number;
  readonly width: number;
  readonly height: number;
  readonly png: string;
}

/**
 * The picture of the app's window taken when the feedback window opens: the window's own page, its
 * width in the units the views' boxes use, and the pages drawn over it. The feedback window puts
 * them together on a canvas.
 */
export interface FeedbackPicture {
  readonly width: number;
  readonly png: string;
  readonly views: readonly PictureView[];
}

export type FeedbackResult = { readonly ok: true } | { readonly ok: false; readonly error: string };

export interface FeedbackApi {
  /** Posts the feedback to the feedback service, from the main process. */
  readonly sendFeedback: (input: FeedbackInput) => Promise<FeedbackResult>;
  /** The picture of the app's window taken before the feedback window opened, if there is one. */
  readonly getFeedbackPicture: () => Promise<FeedbackPicture | null>;
  /** Closes the feedback window. */
  readonly closeFeedback: () => Promise<void>;
}

export const FEEDBACK_SEND_CHANNEL = 'feedback:send';
export const FEEDBACK_PICTURE_CHANNEL = 'feedback:picture';
export const FEEDBACK_CLOSE_CHANNEL = 'feedback:close';

/** The part of the window's address after `#` that makes the page the feedback window. */
export const FEEDBACK_HASH = 'feedback';
