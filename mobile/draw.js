// Draws a screenshot and its marks. Arrow and step proportions follow src/render/mod.rs.
//
// Every mark is { tool, color, from, to, text, background } in the pixels of the original
// image. `background` puts text on a box of its color.

// Crop handles, as fractions of the crop's width and height: four corners and four sides.
const HANDLES = [
  { x: 0, y: 0 }, { x: 1, y: 0 }, { x: 0, y: 1 }, { x: 1, y: 1 },
  { x: 0.5, y: 0 }, { x: 0.5, y: 1 }, { x: 0, y: 0.5 }, { x: 1, y: 0.5 },
];

const strokeOf = (image) => Math.max(3, Math.min(image.width, image.height) / 120);
const stepRadius = (stroke) => stroke * 3.8;
const textFont = (stroke) => `600 ${stroke * 5.2}px system-ui, sans-serif`;

export const rectOf = ({ from, to }) => ({
  x: Math.min(from.x, to.x),
  y: Math.min(from.y, to.y),
  w: Math.abs(to.x - from.x),
  h: Math.abs(to.y - from.y),
});

// Black or white, whichever reads better on `color` (#rrggbb).
function inkOn(color) {
  const [r, g, b] = [1, 3, 5].map((at) => parseInt(color.slice(at, at + 2), 16));
  return r * 0.299 + g * 0.587 + b * 0.114 > 140 ? '#1c1c1e' : '#ffffff';
}

// The box around a text, with some padding.
function textBox(ctx, { to, text }, stroke) {
  ctx.font = textFont(stroke);
  const padding = stroke * 1.5;
  const height = stroke * 7;
  return [to.x - padding, to.y - height / 2, ctx.measureText(text).width + padding * 2, height];
}

// Paints `area` of the image, with its marks, over the whole canvas.
export function render(canvas, image, marks, area) {
  canvas.width = area.w;
  canvas.height = area.h;

  const ctx = canvas.getContext('2d');
  ctx.translate(-area.x, -area.y);
  ctx.drawImage(image, 0, 0);

  const stroke = strokeOf(image);
  let step = 0;
  for (const mark of marks) {
    ctx.fillStyle = ctx.strokeStyle = mark.color;
    if (mark.tool === 'arrow') drawArrow(ctx, mark, stroke);
    if (mark.tool === 'text') drawText(ctx, mark, stroke);
    if (mark.tool === 'redact') drawRedaction(ctx, mark);
    if (mark.tool === 'step') drawStep(ctx, mark, stroke, ++step);
  }
}

// Dims what the crop leaves out and draws its handles. `pixel` is one screen pixel in image pixels.
export function drawCropFrame(canvas, image, crop, pixel) {
  const ctx = canvas.getContext('2d');
  ctx.fillStyle = 'rgb(0 0 0 / 60%)';
  ctx.beginPath();
  ctx.rect(0, 0, image.width, image.height);
  ctx.rect(crop.x, crop.y, crop.w, crop.h);
  ctx.fill('evenodd');

  ctx.strokeStyle = ctx.fillStyle = '#ffffff';
  ctx.lineWidth = 2 * pixel;
  ctx.strokeRect(crop.x, crop.y, crop.w, crop.h);
  for (const handle of HANDLES) {
    ctx.beginPath();
    ctx.arc(crop.x + handle.x * crop.w, crop.y + handle.y * crop.h, 8 * pixel, 0, Math.PI * 2);
    ctx.fill();
  }
}

// Shows where the text being written goes.
export function drawCursor(canvas, image, mark, pixel) {
  const ctx = canvas.getContext('2d');
  const [x, , width] = textBox(ctx, mark, strokeOf(image));
  const height = Math.max(strokeOf(image) * 7, 24 * pixel);
  const right = mark.text ? x + width : mark.to.x;
  ctx.fillStyle = '#ffffff';
  ctx.fillRect(right - 2.5 * pixel, mark.to.y - height / 2 - pixel, 5 * pixel, height + 2 * pixel);
  ctx.fillStyle = '#0a84ff';
  ctx.fillRect(right - 1.5 * pixel, mark.to.y - height / 2, 3 * pixel, height);
}

// Outlines the text that a new color or background would change.
export function drawSelection(canvas, image, mark, pixel) {
  const ctx = canvas.getContext('2d');
  ctx.strokeStyle = '#0a84ff';
  ctx.lineWidth = 1.5 * pixel;
  ctx.setLineDash([5 * pixel, 4 * pixel]);
  ctx.strokeRect(...textBox(ctx, mark, strokeOf(image)));
}

// The crop handle closest to the finger, if it is within reach.
export function findHandle(crop, point, reach) {
  const distance = ({ x, y }) => Math.hypot(crop.x + x * crop.w - point.x, crop.y + y * crop.h - point.y);
  const closest = HANDLES.reduce((a, b) => (distance(b) < distance(a) ? b : a));
  return distance(closest) <= reach ? closest : undefined;
}

// The topmost mark under the finger. `reach` makes thin and small marks easier to grab.
export function findMark(canvas, image, marks, point, reach) {
  const ctx = canvas.getContext('2d');
  ctx.resetTransform();
  ctx.lineWidth = reach * 2;
  return marks.findLast((mark) => {
    const outline = outlineOf(ctx, mark, strokeOf(image));
    return ctx.isPointInPath(outline, point.x, point.y)
      || (mark.tool !== 'redact' && ctx.isPointInStroke(outline, point.x, point.y));
  });
}

function outlineOf(ctx, mark, stroke) {
  const { from, to } = mark;
  const outline = new Path2D();
  if (mark.tool === 'arrow') {
    outline.moveTo(from.x, from.y);
    outline.lineTo(to.x, to.y);
  } else if (mark.tool === 'step') {
    outline.arc(to.x, to.y, stepRadius(stroke), 0, Math.PI * 2);
  } else if (mark.tool === 'text') {
    outline.rect(...textBox(ctx, mark, stroke));
  } else {
    const { x, y, w, h } = rectOf(mark);
    outline.rect(x, y, w, h);
  }
  return outline;
}

function drawArrow(ctx, { from, to }, stroke) {
  const length = Math.hypot(to.x - from.x, to.y - from.y);
  const head = Math.min(stroke * 4, length * 0.6);

  // Draw it pointing right from the origin, then let the canvas place and rotate it.
  ctx.save();
  ctx.translate(from.x, from.y);
  ctx.rotate(Math.atan2(to.y - from.y, to.x - from.x));
  ctx.lineWidth = stroke;
  ctx.lineCap = 'round';
  ctx.beginPath();
  ctx.moveTo(0, 0);
  ctx.lineTo(length - head * 0.8, 0);
  ctx.stroke();
  ctx.beginPath();
  ctx.moveTo(length, 0);
  ctx.lineTo(length - head, head * 0.6);
  ctx.lineTo(length - head, -head * 0.6);
  ctx.fill();
  ctx.restore();
}

function drawText(ctx, mark, stroke) {
  const { to, text, color, background } = mark;
  const box = textBox(ctx, mark, stroke);
  if (background && text) {
    ctx.beginPath();
    ctx.roundRect(...box, stroke * 1.5);
    ctx.fill();
    ctx.fillStyle = inkOn(color);
  }
  ctx.textAlign = 'left';
  ctx.textBaseline = 'middle';
  ctx.fillText(text, to.x, to.y);
}

// Solid on purpose: blurred or pixelated text can sometimes be recovered.
function drawRedaction(ctx, mark) {
  const { x, y, w, h } = rectOf(mark);
  ctx.fillStyle = '#0e0e10';
  ctx.fillRect(x, y, w, h);
}

function drawStep(ctx, { to, color }, stroke, number) {
  const radius = stepRadius(stroke);
  ctx.beginPath();
  ctx.arc(to.x, to.y, radius, 0, Math.PI * 2);
  ctx.fill();
  ctx.fillStyle = inkOn(color);
  ctx.font = `700 ${radius * 1.15}px system-ui, sans-serif`;
  ctx.textAlign = 'center';
  ctx.textBaseline = 'middle';
  ctx.fillText(number, to.x, to.y);
}
