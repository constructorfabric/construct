import { setTimeout as sleep } from 'node:timers/promises';
import type { NativeImage, WebContents } from 'electron';

const RETRIES = 5;
const RETRY_WAIT_MS = 200;
/** A capture takes a small part of a second, also on a busy computer. */
const ANSWER_MS = 1000;

/**
 * A page's picture, asked again a few times while it comes back empty, with an error, or not at all:
 * a capture is lost when Chromium starts its graphics process again, which it can do as the app
 * starts. When no try gives a picture this resolves with an empty one or rejects with the error.
 */
export async function captureOf(contents: Pick<WebContents, 'capturePage'>): Promise<NativeImage> {
  let empty: NativeImage | null = null;
  let failure: unknown;
  for (let again = 0; again <= RETRIES; again += 1) {
    if (again > 0) {
      await sleep(RETRY_WAIT_MS);
    }
    try {
      const image = await Promise.race([contents.capturePage(), sleep(ANSWER_MS, null)]);
      if (image === null) {
        failure = new Error('the capture gave no answer');
      } else if (image.isEmpty()) {
        empty = image;
      } else {
        return image;
      }
    } catch (error) {
      failure = error;
    }
  }
  if (empty !== null) {
    return empty;
  }
  throw failure;
}
