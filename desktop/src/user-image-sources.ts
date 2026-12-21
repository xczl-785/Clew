// Picker and browser File hints only. Rust verifies actual bytes, dimensions
// and budgets, and still returns only normalized PNG/JPEG references.
const imageSources = [
  ["image/png", ["png"]],
  ["image/jpeg", ["jpg", "jpeg"]],
  ["image/webp", ["webp"]],
  ["image/bmp", ["bmp"]],
  ["image/gif", ["gif"]],
] as const;

export const userImageExtensions = imageSources.flatMap(([, extensions]) => [
  ...extensions,
]);

export function isUserImageSource(file: { type: string; name: string }) {
  const mime = file.type.toLowerCase();
  const extension = /\.([^.]+)$/.exec(file.name.toLowerCase())?.[1];
  return (
    imageSources.some(([type]) => mime === type) ||
    userImageExtensions.some((value) => value === extension)
  );
}
