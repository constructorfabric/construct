/**
 * What the feedback window sends: the text, a like (`true`), a dislike (`false`) or neither, the
 * screenshot (a PNG in base64) when the person keeps it, and the email to write back to when the
 * person says they may be contacted.
 */
export interface FeedbackInput {
  readonly text: string;
  readonly liked: boolean | null;
  readonly screenshot: string | null;
  readonly email: string | null;
}

/** What else goes with the feedback, read by main when the window opens. */
export interface FeedbackContext {
  readonly appVersion: string;
  /** The system and its version, as `macOS 15.2`. */
  readonly system: string;
  /** The page of the app's window the person was on. */
  readonly page: string;
}

/** A box or a stroke drawn on the screenshot, in percent of its width and height. */
export type FeedbackMark =
  | {
      readonly kind: 'highlight' | 'crop';
      readonly x: number;
      readonly y: number;
      readonly w: number;
      readonly h: number;
    }
  | { readonly kind: 'pen'; readonly points: readonly (readonly [number, number])[] };

/** What the person filled in, kept when the window closes without a send. */
export interface FeedbackDraft {
  readonly text: string;
  readonly liked: boolean | null;
  readonly contact: boolean;
  readonly email: string;
  /** False once the person deleted the screenshot. */
  readonly shot: boolean;
  readonly marks: readonly FeedbackMark[];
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
  /** Opens the feedback window over the app's window, as Send Feedback in the menu does. */
  readonly openFeedback: () => Promise<void>;
  /** Posts the feedback to the feedback service, from the main process. */
  readonly sendFeedback: (input: FeedbackInput) => Promise<FeedbackResult>;
  /** The picture of the app's window taken before the feedback window opened, if there is one. */
  readonly getFeedbackPicture: () => Promise<FeedbackPicture | null>;
  /** What else is sent with the feedback; null when no feedback window is open. */
  readonly getFeedbackContext: () => Promise<FeedbackContext | null>;
  /** The draft kept from the last time the window closed without a send, if any. */
  readonly getFeedbackDraft: () => Promise<FeedbackDraft | null>;
  /** Keeps `draft` for the next time the window opens; null forgets it. */
  readonly saveFeedbackDraft: (draft: FeedbackDraft | null) => Promise<void>;
  /** Grows the feedback window for the screenshot editor, or brings it back to the form's size. */
  readonly sizeFeedback: (layout: FeedbackLayout) => Promise<void>;
  /** Closes the feedback window. */
  readonly closeFeedback: () => Promise<void>;
  /** Tells main the page the app's window shows, for the feedback's context. */
  readonly setFeedbackPage: (page: string) => Promise<void>;
}

export type FeedbackLayout = 'form' | 'editor';

export const FEEDBACK_OPEN_CHANNEL = 'feedback:open';
export const FEEDBACK_SEND_CHANNEL = 'feedback:send';
export const FEEDBACK_PICTURE_CHANNEL = 'feedback:picture';
export const FEEDBACK_CLOSE_CHANNEL = 'feedback:close';
export const FEEDBACK_CONTEXT_CHANNEL = 'feedback:context';
export const FEEDBACK_DRAFT_CHANNEL = 'feedback:draft';
export const FEEDBACK_DRAFT_SAVE_CHANNEL = 'feedback:draft-save';
export const FEEDBACK_SIZE_CHANNEL = 'feedback:size';
export const FEEDBACK_PAGE_CHANNEL = 'feedback:page';

/** The part of the window's address after `#` that makes the page the feedback window. */
export const FEEDBACK_HASH = 'feedback';
