type Size = { width: number; height: number };
const zoomLevels = [1, 1.25, 1.5, 2, 3, 4];
export const galleryStep = (position: number, by: -1 | 1, length: number) =>
  Math.max(0, Math.min(length - 1, position + by));
export const galleryZoom = (scale: number, by: -1 | 1) =>
  zoomLevels[galleryStep(zoomLevels.indexOf(scale), by, zoomLevels.length)];

export function galleryDimensions(
  frame: Size,
  image: Size,
  zoom: number,
): Size {
  const fit = Math.min(
    1,
    frame.width / image.width,
    frame.height / image.height,
  );
  return { width: image.width * fit * zoom, height: image.height * fit * zoom };
}

// Electron may wrap a typed host rejection with the cba: IPC method prefix.
export const thumbnailReadBusy = (error: unknown) =>
  /\b(?:image_preview_queue_full|data_queue_full)\b/.test(
    error instanceof Error ? error.message : String(error),
  );
