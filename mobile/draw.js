// Draws a screenshot and its marks. Arrow and step proportions follow src/render/mod.rs.
//
// Every mark is { tool, color, from, to, style, text, background } in the pixels of the
// original image. `style` is for arrows, and `background` puts text on a box of its color.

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
    if (mark.tool === 'arrow') (mark.style === 'hand' ? drawHandArrow : drawArrow)(ctx, mark, stroke);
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

// Outlines the mark that a new color or background would change.
export function drawSelection(canvas, image, mark, pixel) {
  const ctx = canvas.getContext('2d');
  const stroke = strokeOf(image);
  const box = mark.tool === 'text' ? textBox(ctx, mark, stroke) : arrowBox(mark, stroke);
  ctx.strokeStyle = '#0a84ff';
  ctx.lineWidth = 1.5 * pixel;
  ctx.setLineDash([5 * pixel, 4 * pixel]);
  ctx.strokeRect(...box);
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
  const { to } = mark;
  const outline = new Path2D();
  if (mark.tool === 'arrow') {
    for (const { x, y } of shaftOf(mark, stroke)) outline.lineTo(x, y);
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

// The points that an arrow's shaft goes through.
const shaftOf = (mark, stroke) => (mark.style === 'hand' ? handCurve(mark, stroke) : [mark.from, mark.to]);

// The box around an arrow, with some padding.
function arrowBox(mark, stroke) {
  const xs = shaftOf(mark, stroke).map(({ x }) => x);
  const ys = shaftOf(mark, stroke).map(({ y }) => y);
  const [left, top] = [Math.min(...xs) - stroke * 4, Math.min(...ys) - stroke * 4];
  return [left, top, Math.max(...xs) + stroke * 4 - left, Math.max(...ys) + stroke * 4 - top];
}

// The shaft of a hand-drawn arrow: a gentle arc with a slight wobble, as 25 points.
function handCurve({ from, to }, stroke) {
  const dx = to.x - from.x;
  const dy = to.y - from.y;
  const length = Math.hypot(dx, dy) || 1;
  return Array.from({ length: 25 }, (_, i) => {
    const t = i / 24;
    const bend = length * 0.5 * t * (1 - t) + stroke * 0.25 * Math.sin(t * Math.PI * 3);
    return { x: from.x + dx * t + (dy / length) * bend, y: from.y + dy * t - (dx / length) * bend };
  });
}

function drawHandArrow(ctx, mark, stroke) {
  const curve = handCurve(mark, stroke);
  ctx.lineCap = 'round';
  ctx.lineJoin = 'round';

  // The line gets thicker towards the tip, like a marker pressed harder.
  for (let i = 1; i < curve.length; i++) {
    ctx.lineWidth = stroke * (0.6 + (0.3 * i) / curve.length);
    ctx.beginPath();
    ctx.moveTo(curve[i - 1].x, curve[i - 1].y);
    ctx.lineTo(curve[i].x, curve[i].y);
    ctx.stroke();
  }

  // An open head whose two strokes are uneven and slightly curved.
  const tip = curve.at(-1);
  const beforeTip = curve.at(-4);
  const direction = Math.atan2(tip.y - beforeTip.y, tip.x - beforeTip.x);
  const size = Math.min(stroke * 6, Math.hypot(mark.to.x - mark.from.x, mark.to.y - mark.from.y) * 0.4);
  const behindTip = (angle, distance) => [
    tip.x - Math.cos(direction + angle) * distance,
    tip.y - Math.sin(direction + angle) * distance,
  ];
  ctx.beginPath();
  ctx.moveTo(...behindTip(0.65, size));
  ctx.quadraticCurveTo(...behindTip(0.35, size * 0.5), tip.x, tip.y);
  ctx.quadraticCurveTo(...behindTip(-0.3, size * 0.45), ...behindTip(-0.55, size * 0.9));
  ctx.stroke();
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
