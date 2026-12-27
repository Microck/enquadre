// The menu of arrow styles. Holding the arrow button opens it, sliding the finger over a style
// chooses it, and lifting the finger closes it. The choice is remembered for the next launch.

const HOLD_MS = 350;

const button = document.querySelector('#arrowButton');
const menu = document.querySelector('#arrowStyles');
const { arrowStyle } = document.querySelector('#options');
let timer;

function choose(style) {
  arrowStyle.value = style;
  localStorage.arrowStyle = arrowStyle.value;
  button.querySelector('img').src = menu.querySelector(':checked + img').src;
}

function close() {
  clearTimeout(timer);
  menu.hidden = true;
}

button.onpointerdown = (event) => {
  button.setPointerCapture(event.pointerId);
  timer = setTimeout(() => {
    menu.hidden = false;
    button.click(); // Holding selects the arrow tool too.
  }, HOLD_MS);
};

button.onpointermove = (event) => {
  if (menu.hidden) return;
  const option = document.elementFromPoint(event.clientX, event.clientY)?.closest('#arrowStyles label');
  if (option) choose(option.control.value);
};

button.onpointerup = button.onpointercancel = close;
button.oncontextmenu = (event) => event.preventDefault();

choose(localStorage.arrowStyle ?? arrowStyle.value);
