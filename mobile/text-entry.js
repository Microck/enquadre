// The field where text is written, with its bold, italic and underline buttons.
//
// It is an editable element, and the browser's own editing commands add and remove the formats.

const field = document.querySelector('#textInput');
const buttons = document.querySelectorAll('[data-format]');

// The written text as a list of runs (see text.js), without spaces around it.
export function readText() {
  const runs = [];
  const read = (node) => {
    // Browsers write a new line as a <br> or as a <div>, and an empty line as a <div> with a <br>.
    const isLine = node.nodeName === 'DIV' && node !== field && runs.length;
    const isBreak = node.nodeName === 'BR' && (node.parentElement === field || node.parentElement.childNodes.length > 1);
    if (isLine || isBreak) runs.push({ text: '\n' });
    if (node.nodeType !== Node.TEXT_NODE) return node.childNodes.forEach(read);
    const { fontWeight, fontStyle } = getComputedStyle(node.parentElement);
    runs.push({
      text: node.data,
      bold: fontWeight >= 600,
      italic: fontStyle === 'italic',
      underline: Boolean(node.parentElement.closest('u')),
    });
  };
  read(field);

  while (runs.length && !runs[0].text.trim()) runs.shift();
  while (runs.length && !runs.at(-1).text.trim()) runs.pop();
  if (runs.length) {
    runs[0].text = runs[0].text.trimStart();
    runs.at(-1).text = runs.at(-1).text.trimEnd();
  }
  return runs;
}

// Fills the field with `runs` and leaves the cursor at the end.
export function writeText(runs) {
  field.replaceChildren(...runs.map(({ text, bold, italic, underline }) => {
    let node = new Text(text);
    for (const [tag, isOn] of [['b', bold], ['i', italic], ['u', underline]]) {
      if (!isOn) continue;
      const parent = document.createElement(tag);
      parent.append(node);
      node = parent;
    }
    return node;
  }));
  field.focus();
  getSelection().selectAllChildren(field);
  getSelection().collapseToEnd();
}

for (const button of buttons) {
  button.onclick = () => document.execCommand(button.dataset.format);
}

// Lights up the formats of the selected text.
document.onselectionchange = () => {
  for (const button of buttons) button.ariaPressed = document.queryCommandState(button.dataset.format);
};

field.onbeforeinput = (event) => {
  if (event.inputType !== 'insertParagraph') return;
  event.preventDefault();
  document.execCommand('insertLineBreak');
};

// Pasted text loses the format and the images it had elsewhere.
field.onpaste = (event) => {
  event.preventDefault();
  document.execCommand('insertText', false, event.clipboardData.getData('text/plain'));
};
