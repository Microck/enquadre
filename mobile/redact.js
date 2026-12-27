// Covers private data with a black box, a white box or blurred glass.
//
// A normal blur can sometimes be undone, so the glass is not one. All it keeps from under the
// box are the rounded average colors of a few large areas. The rest is a smooth gradient between
// them and a fixed pattern of soft shadows, which look like a blur but say nothing about the data.

const SOLID = { black: '#0e0e10', white: '#ffffff' };
const SAMPLES = 16; // Pixels read along each side of an averaged area.
const LEVEL = 32; // Averages are rounded to multiples of this, out of 255.

export function drawRedaction(ctx, image, { x, y, w, h }, style) {
  if (!w || !h) return;
  if (SOLID[style]) {
    ctx.fillStyle = SOLID[style];
    ctx.fillRect(x, y, w, h);
    return;
  }

  // Stretching these tiny canvases is what makes the smooth gradients.
  ctx.imageSmoothingQuality = 'high';
  ctx.drawImage(averageColors(image, { x, y, w, h }), x, y, w, h);
  ctx.drawImage(softShadows(w, h), x, y, w, h);

  const shine = ctx.createLinearGradient(x, y, x + w, y + h);
  shine.addColorStop(0, 'rgb(255 255 255 / 40%)');
  shine.addColorStop(0.5, 'rgb(255 255 255 / 5%)');
  shine.addColorStop(1, 'rgb(255 255 255 / 25%)');
  ctx.fillStyle = shine;
  ctx.fillRect(x, y, w, h);
}

// One pixel for each averaged area. Areas are much longer than the text a box usually covers.
function averageColors(image, { x, y, w, h }) {
  const area = Math.min(w * 3, h * 3, image.width / 2, image.height / 2);
  const colors = new OffscreenCanvas(Math.ceil(w / area), Math.ceil(h / area));
  const samples = new OffscreenCanvas(colors.width * SAMPLES, colors.height * SAMPLES);
  const from = samples.getContext('2d', { willReadFrequently: true });
  const to = colors.getContext('2d');
  from.drawImage(image, x, y, w, h, 0, 0, samples.width, samples.height);

  for (let row = 0; row < colors.height; row++) {
    for (let column = 0; column < colors.width; column++) {
      const { data } = from.getImageData(column * SAMPLES, row * SAMPLES, SAMPLES, SAMPLES);
      to.fillStyle = `rgb(${roundedAverage(data)})`;
      to.fillRect(column, row, 1, 1);
    }
  }
  return colors;
}

// Rounds the brightness and the tint separately, so that grays stay gray.
function roundedAverage(data) {
  const sums = [0, 0, 0];
  for (let i = 0; i < data.length; i++) if (i % 4 < 3) sums[i % 4] += data[i];
  const averages = sums.map((sum) => sum / (data.length / 4));
  const brightness = (averages[0] + averages[1] + averages[2]) / 3;
  const round = (value) => Math.round(value / LEVEL) * LEVEL;
  return averages.map((average) => round(brightness) + round(average - brightness));
}

// Depends only on the size of the box.
function softShadows(w, h) {
  const cell = Math.min(w, h) / 3;
  const shadows = new OffscreenCanvas(Math.round(w / cell), Math.round(h / cell));
  const ctx = shadows.getContext('2d');
  for (let i = 0; i < shadows.width * shadows.height; i++) {
    const random = Math.abs(Math.sin(i * 127.1 + 1) * 43758.5) % 1;
    ctx.fillStyle = `rgb(0 0 0 / ${random * 0.35})`;
    ctx.fillRect(i % shadows.width, Math.floor(i / shadows.width), 1, 1);
  }
  return shadows;
}
