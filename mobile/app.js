import { drawCropPreview, rectOf, render, visibleArea } from './draw.js';
import { translate, translatePage } from './translate.js';

const { canvas, file, message, options, save, share, textDialog, textInput, undo } =
  Object.fromEntries([...document.querySelectorAll('[id]')].map((element) => [element.id, element]));

let image;
let marks = [];
let draft; // The mark under the finger, until it lifts.

function redraw() {
  const cropping = draft?.tool === 'crop';
  render(canvas, image, draft && !cropping ? [...marks, draft] : marks);
  if (cropping) drawCropPreview(canvas, image, marks, draft);
  undo.disabled = !marks.length;
}

async function open(blob) {
  try {
    image = await createImageBitmap(blob);
  } catch {
    message.textContent = translate('That file could not be opened. Choose a PNG, JPEG or WebP image.');
    message.hidden = false;
    return;
  }
  marks = [];
  message.hidden = true;
  canvas.hidden = save.disabled = share.disabled = false;
  redraw();
}

// Where the finger is, in pixels of the original image and never outside the visible part.
function pointAt(event) {
  const area = visibleArea(image, marks);
  const along = (offset, shown, size) => Math.round(Math.min(Math.max(offset / shown, 0), 1) * size);
  return {
    x: area.x + along(event.offsetX, canvas.clientWidth, area.w),
    y: area.y + along(event.offsetY, canvas.clientHeight, area.h),
  };
}

// Ignores accidental taps with the tools that need a drag.
function isBigEnough({ tool, from, to }) {
  if (tool === 'step' || tool === 'text') return true;
  const { w, h } = rectOf({ from, to });
  return tool === 'arrow' ? Math.hypot(w, h) > 10 : w > 10 && h > 10;
}

function askForText() {
  textInput.value = textDialog.returnValue = '';
  textDialog.showModal();
  return new Promise((resolve) => {
    textDialog.onclose = () => resolve(textDialog.returnValue && textInput.value.trim());
  });
}

canvas.onpointerdown = (event) => {
  if (!event.isPrimary) return;
  canvas.setPointerCapture(event.pointerId);
  const point = pointAt(event);
  draft = { tool: options.tool.value, color: options.color.value, from: point, to: point, text: '' };
  redraw();
};

canvas.onpointermove = (event) => {
  if (!draft || !event.isPrimary) return;
  draft.to = pointAt(event);
  redraw();
};

canvas.onpointerup = async (event) => {
  if (!draft || !event.isPrimary) return;
  const mark = draft;
  draft = undefined;
  if (mark.tool === 'text') mark.text = await askForText();
  if (isBigEnough(mark) && (mark.tool !== 'text' || mark.text)) marks.push(mark);
  redraw();
};

// The browser takes the touch over when a second finger starts a zoom.
canvas.onpointercancel = () => {
  draft = undefined;
  redraw();
};

undo.onclick = () => {
  marks.pop();
  redraw();
};

async function exportFile() {
  const blob = await new Promise((resolve) => canvas.toBlob(resolve));
  return new File([blob], `enquadre-${Date.now()}.png`, { type: 'image/png' });
}

save.onclick = async () => {
  const png = await exportFile();
  const link = document.createElement('a');
  link.href = URL.createObjectURL(png);
  link.download = png.name;
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 60_000);
};

share.onclick = async () => {
  const files = [await exportFile()];
  if (!navigator.canShare?.({ files })) return save.click();
  await navigator.share({ files }).catch((error) => {
    if (error.name !== 'AbortError') throw error; // Closing the share sheet is not a failure.
  });
};

file.onchange = () => {
  if (file.files[0]) open(file.files[0]);
  file.value = ''; // Lets the same file be chosen again.
};

// sw.js leaves a shared screenshot here. Take it and delete it, so no copy stays behind.
async function openShared() {
  const cache = await caches.open('shared');
  const shared = await cache.match('shared-image');
  if (!shared) return;
  await cache.delete('shared-image');
  open(await shared.blob());
}

translatePage();
navigator.serviceWorker.register('sw.js');
openShared();
