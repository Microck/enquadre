// The color wheel. The angle picks the hue, the distance to the center the saturation, and the
// slider the brightness.

const { brightness, colorDialog, wheel, wheelDot } = Object.fromEntries(
  [...document.querySelectorAll('#colorDialog, #colorDialog [id]')].map((element) => [element.id, element]),
);

let hue = 0; // Degrees.
let saturation = 1;

function pickedColor() {
  // The standard HSV to RGB formula, for red (5), green (3) and blue (1).
  const channel = (n) => {
    const k = (n + hue / 60) % 6;
    const value = brightness.value * (1 - saturation * Math.max(0, Math.min(k, 4 - k, 1)));
    return Math.round(value * 255).toString(16).padStart(2, '0');
  };
  return `#${channel(5)}${channel(3)}${channel(1)}`;
}

function showPicked() {
  const angle = (hue * Math.PI) / 180;
  wheelDot.style.left = `${50 + 50 * saturation * Math.cos(angle)}%`;
  wheelDot.style.top = `${50 + 50 * saturation * Math.sin(angle)}%`;
  wheelDot.style.background = pickedColor();
}

wheel.onpointerdown = wheel.onpointermove = (event) => {
  if (!event.buttons) return;
  wheel.setPointerCapture(event.pointerId);
  const { x, y, width } = wheel.getBoundingClientRect();
  const right = event.clientX - x - width / 2;
  const down = event.clientY - y - width / 2;
  hue = ((Math.atan2(down, right) * 180) / Math.PI + 360) % 360;
  saturation = Math.min(Math.hypot(right, down) / (width / 2), 1);
  showPicked();
};

brightness.oninput = showPicked;

// Resolves to the chosen color, or to undefined when the wheel is closed without choosing.
export function pickColor() {
  colorDialog.returnValue = '';
  colorDialog.showModal();
  showPicked();
  return new Promise((resolve) => {
    colorDialog.onclose = () => resolve(colorDialog.returnValue ? pickedColor() : undefined);
  });
}
