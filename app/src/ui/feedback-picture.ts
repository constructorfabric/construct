import type { FeedbackPicture } from '../feedback-protocol';

/** The widest picture kept, in pixels; a full-size capture of a large display is megabytes. */
const MAX_PICTURE_WIDTH = 1600;

const bitmapOf = (png: string): Promise<ImageBitmap> =>
  createImageBitmap(
    new Blob([Uint8Array.from(atob(png), (c) => c.charCodeAt(0))], { type: 'image/png' }),
  );

/**
 * Puts the picture of the window and the pages drawn over it together on `canvas`. A canvas and not
 * an image: the page's content security policy allows no `data:` images.
 */
export async function drawPicture(
  picture: FeedbackPicture,
  canvas: HTMLCanvasElement,
): Promise<void> {
  const page = await bitmapOf(picture.png);
  const scale = page.width / picture.width;
  const shrink = Math.min(1, MAX_PICTURE_WIDTH / page.width);
  canvas.width = Math.round(page.width * shrink);
  canvas.height = Math.round(page.height * shrink);
  const context = canvas.getContext('2d');
  if (context === null) {
    throw new Error('no 2D context');
  }
  context.drawImage(page, 0, 0, canvas.width, canvas.height);
  page.close();
  for (const view of picture.views) {
    const bitmap = await bitmapOf(view.png);
    context.drawImage(
      bitmap,
      view.x * scale * shrink,
      view.y * scale * shrink,
      view.width * scale * shrink,
      view.height * scale * shrink,
    );
    bitmap.close();
  }
}

/** Shows one PNG (in base64) on `canvas`, in place of what it showed. */
export const drawPng = (png: string, canvas: HTMLCanvasElement): Promise<void> =>
  drawPicture({ width: 1, png, views: [] }, canvas);

export const canvasPng = (canvas: HTMLCanvasElement): string =>
  canvas.toDataURL('image/png').split(',')[1] ?? '';
