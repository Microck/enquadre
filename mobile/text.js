// Lays out and draws text marks. Their text is a list of runs, { text, bold, italic, underline },
// so that single words can have their own format.

const FONTS = { sans: 'system-ui, sans-serif', serif: 'serif' };

// Black or white, whichever reads better on `color` (#rrggbb).
export function inkOn(color) {
  const [r, g, b] = [1, 3, 5].map((at) => parseInt(color.slice(at, at + 2), 16));
  return r * 0.299 + g * 0.587 + b * 0.114 > 140 ? '#1c1c1e' : '#ffffff';
}

// Splits the text into lines no wider than `mark.width`. `mark.to` is where the first one starts.
export function layoutText(ctx, mark, stroke) {
  const size = stroke * 5.2;
  const lineHeight = size * 1.35;
  const { x: left, y: top } = mark.to;
  const pieces = [];
  let x = left;
  let y = top;
  let right = left;
  let afterSpace = false;

  for (const run of mark.text) {
    const font = `${run.italic ? 'italic' : ''} ${run.bold ? 700 : 400} ${size}px ${FONTS[mark.style]}`;
    ctx.font = font;
    // Line breaks, spaces and words, one by one.
    for (const [piece] of run.text.matchAll(/\n|[^\S\n]+|\S+/g)) {
      const width = ctx.measureText(piece).width;
      const isSpace = !piece.trim();
      const wraps = afterSpace && !isSpace && x + width > left + mark.width;
      if (wraps) pieces.pop(); // The space where the line breaks.
      if (wraps || piece === '\n') {
        x = left;
        y += lineHeight;
      }
      afterSpace = isSpace;
      if (piece === '\n') continue;
      pieces.push({ text: piece, font, x, y, width, underline: run.underline });
      x += width;
      if (!isSpace) right = Math.max(right, x);
    }
  }

  const padding = stroke * 1.5;
  const box = [
    left - padding, top - lineHeight / 2 - padding / 2,
    right - left + padding * 2, y - top + lineHeight + padding,
  ];
  return { pieces, box, size, end: { x, y } };
}

export function drawText(ctx, mark, stroke) {
  const { pieces, box, size } = layoutText(ctx, mark, stroke);
  ctx.fillStyle = mark.color;
  if (mark.background && pieces.length) {
    ctx.beginPath();
    ctx.roundRect(...box, stroke * 1.5);
    ctx.fill();
    ctx.fillStyle = inkOn(mark.color);
  }
  ctx.textAlign = 'left';
  ctx.textBaseline = 'middle';
  for (const { text, font, x, y, width, underline } of pieces) {
    ctx.font = font;
    ctx.fillText(text, x, y);
    if (underline) ctx.fillRect(x, y + size * 0.45, width, size / 14);
  }
}
