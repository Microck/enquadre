// Reads an image file.
//
// Some Android phones hand over screenshots without their last few hundred bytes when they are
// chosen from the gallery. createImageBitmap rejects those files, but an <img> shows all the rows
// that did arrive.

export async function decodeImage(blob) {
  return createImageBitmap(blob).catch(() => decodeCutOff(blob));
}

async function decodeCutOff(blob) {
  const img = new Image();
  img.src = URL.createObjectURL(blob);
  try {
    await img.decode();
  } finally {
    URL.revokeObjectURL(img.src);
  }

  const canvas = new OffscreenCanvas(img.naturalWidth, img.naturalHeight);
  const ctx = canvas.getContext('2d');
  ctx.drawImage(img, 0, 0);

  // The missing rows are transparent. The right edge tells how many are complete.
  const { data } = ctx.getImageData(canvas.width - 1, 0, 1, canvas.height);
  let rows = canvas.height;
  while (rows > 1 && data[rows * 4 - 1] === 0) rows--;
  return createImageBitmap(canvas, 0, 0, canvas.width, rows);
}
