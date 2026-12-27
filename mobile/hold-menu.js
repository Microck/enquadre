// Menus of tool styles. Holding a tool button opens its menu, sliding the finger over a style
// chooses it, and lifting the finger closes it. The choice is remembered for the next launch.

const HOLD_MS = 350;

function addMenu(button) {
  const menu = document.getElementById(button.dataset.menu);
  let timer;

  function choose(input) {
    input.checked = true;
    localStorage[menu.id] = input.value;
    button.querySelector('img').src = input.nextElementSibling.src;
  }

  button.onpointerdown = (event) => {
    button.setPointerCapture(event.pointerId);
    timer = setTimeout(() => {
      menu.hidden = false;
      button.click(); // Holding selects the tool too.
    }, HOLD_MS);
  };

  button.onpointermove = (event) => {
    if (menu.hidden) return;
    const option = document.elementFromPoint(event.clientX, event.clientY)?.closest('.menu label');
    if (option) choose(option.control);
  };

  button.onpointerup = button.onpointercancel = () => {
    clearTimeout(timer);
    menu.hidden = true;
  };

  button.oncontextmenu = (event) => event.preventDefault();

  choose(menu.querySelector(`[value="${localStorage[menu.id]}"]`) ?? menu.querySelector(':checked'));
}

document.querySelectorAll('[data-menu]').forEach(addMenu);
