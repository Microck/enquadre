import { pickColor } from './color.js';
import { decodeImage } from './decode.js';
import { drawCropFrame, drawCursor, drawSelection, findHandle, findMark, rectOf, render } from './draw.js';
import { readText, writeText } from './text-entry.js';
import { translate, translatePage } from './translate.js';

const {
  backgroundOption, canvas, colors, cropActions, cropDone, cropReset, customColor, file, header, message, options, paste, save,
  share, textEntry, textInput, tools, trash, undo,
} = Object.fromEntries([...document.querySelectorAll('[id]')].map((element) => [element.id, element]));

const isIos = 'standalone' in navigator; // Only Apple's browsers have this property.

let image;
// Every version of the document, { crop, marks }, oldest first. Versions never change once added.
let versions = [];
// What the finger is doing: { start, update, grabbed, version }. `update` turns the finger's
// position into a new version, which is only a preview until the finger lifts.
let gesture;
let typing; // The text being written: { mark, index }, with its position in `marks`.
let selected; // Position in `marks` of the arrow or text that a new color or background changes.

const current = () => versions.at(-1);
const isCropping = () => options.tool.value === 'crop';
const wholeImage = () => ({ x: 0, y: 0, w: image.width, h: image.height });

// Cropping shows the whole image, with a margin so the handles at its edges are easy to reach.
function shownArea() {
  if (!isCropping()) return current().crop;
  const margin = Math.round(Math.max(image.width, image.height) * 0.04);
  return { x: -margin, y: -margin, w: image.width + margin * 2, h: image.height + margin * 2 };
}

// One screen pixel, measured in image pixels.
const pixelSize = () => canvas.width / canvas.getBoundingClientRect().width;

function redraw() {
  if (!image) return;
  const { crop, marks } = gesture?.version ?? current();
  const draft = typing && typedMark();
  render(canvas, image, draft ? marks.toSpliced(typing.index, 1, draft) : marks, shownArea());

  const placing = draft ?? (gesture && !gesture.grabbed && marks.at(-1));
  if (isCropping()) drawCropFrame(canvas, image, crop, pixelSize());
  else if (placing?.tool === 'text') drawCursor(canvas, image, placing, pixelSize());
  else if (marks[selected]) drawSelection(canvas, image, marks[selected], pixelSize());
  trash.hidden = !gesture?.grabbed;
  undo.disabled = versions.length < 2;
}

function commit(version) {
  if (version !== current()) versions.push(version);
  redraw();
}

function showError(text, error) {
  message.textContent = `${translate(text)} (${error.name})`;
  message.hidden = false;
}

async function open(blob) {
  let bytes;
  try {
    bytes = await blob.arrayBuffer(); // A copy, because Android can take back access to the file.
  } catch (error) {
    return showError('Your phone did not let Enquadre read that file. Share it to Enquadre from your gallery.', error);
  }
  try {
    image = await decodeImage(new Blob([bytes]));
  } catch (error) {
    return showError('That file could not be opened. Choose a PNG, JPEG or WebP image.', error);
  }
  versions = [{ crop: wholeImage(), marks: [] }];
  selected = undefined;
  message.hidden = true;
  canvas.hidden = save.disabled = share.disabled = false;
  redraw();
}

const clamp = (value, min, max) => Math.min(Math.max(value, min), max);

// Where the finger is, in pixels of the original image and never outside the part in use.
function pointAt(event) {
  const shown = canvas.getBoundingClientRect();
  const area = shownArea();
  const limits = isCropping() ? wholeImage() : area;
  const x = area.x + ((event.clientX - shown.x) / shown.width) * area.w;
  const y = area.y + ((event.clientY - shown.y) / shown.height) * area.h;
  return {
    x: Math.round(clamp(x, limits.x, limits.x + limits.w)),
    y: Math.round(clamp(y, limits.y, limits.y + limits.h)),
  };
}

function startCrop(start) {
  const { crop } = current();
  const withCrop = (rect) => ({ ...current(), crop: rect });
  const from = { x: crop.x, y: crop.y };
  const to = { x: crop.x + crop.w, y: crop.y + crop.h };

  const handle = findHandle(crop, start, 28 * pixelSize());
  if (handle) {
    // A corner moves both of its sides. The handle in the middle of a side moves only that one.
    const pull = (point, side) => ({
      x: handle.x === side ? point.x : [from, to][side].x,
      y: handle.y === side ? point.y : [from, to][side].y,
    });
    return { update: (point) => withCrop(rectOf({ from: pull(point, 0), to: pull(point, 1) })) };
  }

  const isInside = start.x > from.x && start.x < to.x && start.y > from.y && start.y < to.y;
  const isWhole = crop.w === image.width && crop.h === image.height;
  if (isInside && !isWhole) {
    return {
      update: (point) => withCrop({
        ...crop,
        x: clamp(crop.x + point.x - start.x, 0, image.width - crop.w),
        y: clamp(crop.y + point.y - start.y, 0, image.height - crop.h),
      }),
    };
  }
  return { update: (point) => withCrop(rectOf({ from: start, to: point })) };
}

function startMark(start) {
  const { marks } = current();
  const withMarks = (list) => ({ ...current(), marks: list });

  const grabbed = findMark(canvas, image, marks, start, 14 * pixelSize());
  if (grabbed) {
    const move = (corner, point) => ({ x: corner.x + point.x - start.x, y: corner.y + point.y - start.y });
    return {
      grabbed,
      update: (point) => withMarks(marks.map((mark) => (
        mark === grabbed ? { ...mark, from: move(mark.from, point), to: move(mark.to, point) } : mark
      ))),
    };
  }

  const mark = {
    tool: options.tool.value, color: options.color.value, from: start, text: [],
    style: options[`${options.tool.value}Style`]?.value,
  };
  selected = undefined;
  return { update: (point) => withMarks([...marks, { ...mark, to: point }]) };
}

// Ignores accidental taps with the tools that need a drag.
function isBigEnough({ crop, marks }) {
  if (isCropping()) return crop.w > 10 && crop.h > 10;
  const mark = marks.at(-1);
  const { w, h } = rectOf(mark);
  if (mark.tool === 'arrow') return Math.hypot(w, h) > 10;
  return mark.tool !== 'redact' || (w > 10 && h > 10);
}

const isRestylable = ({ tool }) => tool === 'arrow' || tool === 'text';

function isOverTrash({ clientX, clientY }) {
  const { left, right, top, bottom } = trash.getBoundingClientRect();
  return clientX > left && clientX < right && clientY > top && clientY < bottom;
}

// Checks the swatch of `color`, or gives the color to the last one, which holds any color.
function setColor(color) {
  options.color.value = color;
  if (options.color.value === color) return;
  customColor.value = color;
  customColor.checked = true;
  customColor.style.setProperty('--picked', color);
}

const typedMark = () => ({
  ...typing.mark, text: readText(), color: options.color.value, background: options.background.checked,
});

function startTyping(mark, index) {
  typing = { mark, index };
  options.tool.value = 'text';
  setColor(mark.color);
  textInput.classList.toggle('serif', mark.style === 'serif');
  showControls();
  writeText(mark.text);
  redraw();
}

// Adds the text to the document, or takes it out if nothing is left of it.
function finishTyping() {
  const { index } = typing;
  const mark = typedMark();
  const { marks } = current();
  typing = undefined;
  selected = mark.text.length ? index : undefined;
  showControls();
  if (selected !== undefined) commit({ ...current(), marks: marks.toSpliced(index, 1, mark) });
  else if (index < marks.length) commit({ ...current(), marks: marks.toSpliced(index, 1) });
}

// Changes the selected mark, if there is one.
function restyle(change) {
  if (selected === undefined) return redraw();
  commit({ ...current(), marks: current().marks.map((mark, i) => (i === selected ? { ...mark, ...change } : mark)) });
}

function showControls() {
  colors.hidden = isCropping();
  cropActions.hidden = !isCropping();
  backgroundOption.hidden = options.tool.value !== 'text';
  header.hidden = tools.hidden = Boolean(typing);
  textEntry.hidden = !typing;
  redraw();
}

canvas.onpointerdown = (event) => {
  if (!event.isPrimary) return;
  message.hidden = true;
  if (typing) return finishTyping();
  canvas.setPointerCapture(event.pointerId);
  const start = pointAt(event);
  gesture = { start, ...(isCropping() ? startCrop(start) : startMark(start)) };
  gesture.version = gesture.update(start);
  redraw();
};

canvas.onpointermove = (event) => {
  if (!gesture || !event.isPrimary) return;
  gesture.version = gesture.update(pointAt(event));
  trash.classList.toggle('active', isOverTrash(event));
  redraw();
};

canvas.onpointerup = (event) => {
  if (!gesture || !event.isPrimary) return;
  const { start, update, grabbed } = gesture;
  const deleted = grabbed && isOverTrash(event);
  const end = pointAt(event);
  const version = update(end);
  const isTap = Math.hypot(end.x - start.x, end.y - start.y) < 6 * pixelSize();
  gesture = undefined;

  if (grabbed) {
    const index = current().marks.indexOf(grabbed);
    if (isTap && grabbed.tool === 'text' && index === selected) return startTyping(grabbed, index);
    selected = isRestylable(grabbed) && !deleted ? index : undefined;
    if (grabbed.tool === 'text') options.background.checked = grabbed.background;
  }
  if (deleted) return commit({ ...current(), marks: current().marks.filter((mark) => mark !== grabbed) });
  if (grabbed) return commit(isTap ? current() : version);
  if (!isBigEnough(version)) return redraw();
  if (options.tool.value === 'text') {
    const { x, w } = current().crop;
    // Text wraps at the right edge, and starts far enough from it to fit some words.
    const to = { x: Math.min(end.x, x + w * 0.7), y: end.y };
    return startTyping({ ...version.marks.at(-1), to, width: x + w - to.x }, version.marks.length - 1);
  }
  if (options.tool.value === 'arrow') selected = version.marks.length - 1;
  commit(version);
};

// The browser takes the touch over when a second finger starts a zoom.
canvas.onpointercancel = () => {
  gesture = undefined;
  redraw();
};

// Stops a quick stroke from becoming a scroll, which would swallow the next tap on a button.
canvas.ontouchmove = (event) => {
  if (event.touches.length === 1) event.preventDefault();
};

undo.onclick = () => {
  versions.pop();
  selected = undefined;
  redraw();
};

// Choosing a tool, even the same one again, lets go of the selected mark.
tools.onclick = () => {
  selected = undefined;
  showControls();
};

colors.onclick = async (event) => {
  if (event.target === customColor) {
    event.preventDefault(); // Keeps the current color unless one is picked.
    const color = await pickColor();
    if (color) {
      setColor(color);
      restyle({ color });
    }
  } else if (event.target.name === 'color') {
    restyle({ color: event.target.value });
  } else if (event.target.name === 'background') {
    restyle({ background: event.target.checked });
  }
  if (typing) textInput.focus();
};

textInput.oninput = redraw;

options.onsubmit = (event) => {
  event.preventDefault();
  finishTyping();
};

// Keeps the keyboard open and the words selected while other controls are touched.
canvas.onmousedown = colors.onmousedown = textEntry.onmousedown = (event) => {
  if (!textInput.contains(event.target)) event.preventDefault();
};

// The keyboard changes the size of the image on screen, and with it the size of the cursor.
window.onresize = redraw;

// iOS opens the keyboard on top of the page. This fits the page in the part left in view, which
// is measured without the zoom so that zooming in changes nothing.
visualViewport.onresize = () => {
  const inView = Math.round(visualViewport.height * visualViewport.scale);
  const isCovered = inView < document.documentElement.clientHeight - 1;
  document.body.style.height = isCovered ? `${inView}px` : '';
  if (isCovered) window.scrollTo(0, 0);
  redraw();
};

cropReset.onclick = () => commit({ ...current(), crop: wholeImage() });

cropDone.onclick = () => {
  options.tool.value = 'arrow';
  showControls();
};

async function exportFile() {
  // Not the canvas on screen, which can be showing the crop handles.
  const output = document.createElement('canvas');
  render(output, image, current().marks, current().crop);
  const blob = await new Promise((resolve) => output.toBlob(resolve));
  return new File([blob], `enquadre-${Date.now()}.png`, { type: 'image/png' });
}

function download(png) {
  const link = document.createElement('a');
  link.href = URL.createObjectURL(png);
  link.download = png.name;
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 60_000);
}

share.onclick = async () => {
  const png = await exportFile();
  const files = [png];
  if (!navigator.canShare?.({ files })) return download(png);
  await navigator.share({ files }).catch((error) => {
    if (error.name !== 'AbortError') download(png); // Closing the share sheet is not a failure.
  });
};

// On iOS only the share sheet can save to the photo library.
save.onclick = isIos ? share.onclick : async () => download(await exportFile());

file.onchange = () => {
  if (file.files[0]) open(file.files[0]);
};

// Lets the same file be chosen again. Clearing it any later can cut off a file still being read.
file.onclick = () => {
  file.value = '';
};

paste.onclick = async () => {
  try {
    const [item] = await navigator.clipboard.read();
    open(await item.getType(item.types.find((type) => type.startsWith('image/'))));
  } catch (error) {
    showError('There is no image to paste. Copy a screenshot and allow Enquadre to paste it.', error);
  }
};

// sw.js leaves a shared screenshot here. Take it and delete it, so no copy stays behind.
async function openShared() {
  const cache = await caches.open('shared');
  const shared = await cache.match('shared-image');
  if (!shared) return;
  await cache.delete('shared-image');
  open(await shared.blob());
}

if (isIos) message.textContent = 'Open a screenshot, or paste one you copied.';
translatePage();
navigator.serviceWorker.register('sw.js');
openShared();
