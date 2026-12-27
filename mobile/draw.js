// Draws a screenshot and its marks. Arrow and step proportions follow src/render/mod.rs.
//
// Every mark is { tool, color, from, to, text } in the pixels of the original image, so the
// list of marks is the whole document and undo only has to drop the last one.

export const rectOf = ({ from, to }) => ({
  x: Math.min(from.x, to.x),
  y: Math.min(from.y, to.y),
  w: Math.abs(to.x - from.x),
  h: Math.abs(to.y - from.y),
});

// The visible part of the image: the latest crop, or all of it.
export function visibleArea(image, marks) {
  const crop = marks.findLast((mark) => mark.tool === 'crop');
  return crop ? rectOf(crop) : { x: 0, y: 0, w: image.width, h: image.height };
}

export function render(canvas, image, marks) {
  const area = visibleArea(image, marks);
  canvas.width = area.w;
  canvas.height = area.h;

  const ctx = canvas.getContext('2d');
  ctx.translate(-area.x, -area.y);
  ctx.drawImage(image, 0, 0);

  const stroke = Math.max(3, Math.min(image.width, image.height) / 120);
  let step = 0;
  for (const mark of marks) {
    ctx.fillStyle = ctx.strokeStyle = mark.color;
    if (mark.tool === 'arrow') drawArrow(ctx, mark, stroke);
    if (mark.tool === 'text') drawText(ctx, mark, stroke);
    if (mark.tool === 'redact') drawRedaction(ctx, mark);
    if (mark.tool === 'step') drawStep(ctx, mark, stroke, ++step);
  }
}

// Dims everything outside the area being cropped.
export function drawCropPreview(canvas, image, marks, crop) {
  const area = visibleArea(image, marks);
  const { x, y, w, h } = rectOf(crop);
  const ctx = canvas.getContext('2d');
  ctx.fillStyle = 'rgb(0 0 0 / 60%)';
  ctx.beginPath();
  ctx.rect(area.x, area.y, area.w, area.h);
  ctx.rect(x, y, w, h);
  ctx.fill('evenodd');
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

function drawText(ctx, { to, text }, stroke) {
  ctx.font = `600 ${stroke * 5.2}px system-ui, sans-serif`;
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
  const radius = stroke * 3.8;
  ctx.beginPath();
  ctx.arc(to.x, to.y, radius, 0, Math.PI * 2);
  ctx.fill();
  ctx.fillStyle = ['#ffffff', '#ffcc00'].includes(color) ? '#1c1c1e' : '#ffffff';
  ctx.font = `700 ${radius * 1.15}px system-ui, sans-serif`;
  ctx.textAlign = 'center';
  ctx.textBaseline = 'middle';
  ctx.fillText(number, to.x, to.y);
}
