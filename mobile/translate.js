// Shows the app in the phone's language. English is the source text, written in index.html.

const LANGUAGES = ['es', 'gl', 'eu', 'ca'];

const PHRASES = {
  // English: [Spanish, Galician, Basque, Catalan]
  'Open': ['Abrir', 'Abrir', 'Ireki', 'Obre'],
  'Paste': ['Pegar', 'Pegar', 'Itsatsi', 'Enganxa'],
  'Undo': ['Deshacer', 'Desfacer', 'Desegin', 'Desfés'],
  'Save': ['Guardar', 'Gardar', 'Gorde', 'Desa'],
  'Share': ['Compartir', 'Compartir', 'Partekatu', 'Comparteix'],
  'Add': ['Añadir', 'Engadir', 'Gehitu', 'Afegeix'],
  'Tool': ['Herramienta', 'Ferramenta', 'Tresna', 'Eina'],
  'Arrow': ['Flecha', 'Frecha', 'Gezia', 'Fletxa'],
  'Straight': ['Recta', 'Recta', 'Zuzena', 'Recta'],
  'Hand-drawn': ['A mano', 'Á man', 'Eskuz', 'A mà'],
  'Text': ['Texto', 'Texto', 'Testua', 'Text'],
  'Sans serif': ['Sin serifa', 'Sen serifa', 'Serifarik gabe', 'Sense serifa'],
  'Serif': ['Con serifa', 'Con serifa', 'Serifarekin', 'Amb serifa'],
  'Bold': ['Negrita', 'Negriña', 'Lodia', 'Negreta'],
  'Italic': ['Cursiva', 'Cursiva', 'Etzana', 'Cursiva'],
  'Underline': ['Subrayado', 'Subliñado', 'Azpimarratua', 'Subratllat'],
  'Redact': ['Tapar', 'Tapar', 'Estali', 'Tapa'],
  'Blur': ['Desenfoque', 'Desenfoque', 'Lausotu', 'Desenfoca'],
  'Step': ['Paso', 'Paso', 'Urratsa', 'Pas'],
  'Crop': ['Recortar', 'Recortar', 'Moztu', 'Retalla'],
  'Reset': ['Restablecer', 'Restablecer', 'Berrezarri', 'Restableix'],
  'Done': ['Listo', 'Feito', 'Eginda', 'Fet'],
  'Color': ['Color', 'Cor', 'Kolorea', 'Color'],
  'More colors': ['Más colores', 'Máis cores', 'Kolore gehiago', 'Més colors'],
  'Brightness': ['Brillo', 'Brillo', 'Distira', 'Brillantor'],
  'Text background': ['Fondo del texto', 'Fondo do texto', 'Testuaren atzeko planoa', 'Fons del text'],
  'Red': ['Rojo', 'Vermello', 'Gorria', 'Vermell'],
  'Yellow': ['Amarillo', 'Amarelo', 'Horia', 'Groc'],
  'Green': ['Verde', 'Verde', 'Berdea', 'Verd'],
  'Blue': ['Azul', 'Azul', 'Urdina', 'Blau'],
  'White': ['Blanco', 'Branco', 'Zuria', 'Blanc'],
  'Black': ['Negro', 'Negro', 'Beltza', 'Negre'],
  'Open a screenshot, or share one to Enquadre from your gallery.': [
    'Abre una captura o compártela con Enquadre desde la galería.',
    'Abre unha captura ou compártea con Enquadre desde a galería.',
    'Ireki pantaila-argazki bat, edo partekatu Enquadre-rekin galeriatik.',
    'Obre una captura o comparteix-la amb Enquadre des de la galeria.',
  ],
  'Open a screenshot, or paste one you copied.': [
    'Abre una captura o pega una que hayas copiado.',
    'Abre unha captura ou pega unha que copiases.',
    'Ireki pantaila-argazki bat, edo itsatsi kopiatu duzun bat.',
    "Obre una captura o enganxa'n una que hagis copiat.",
  ],
  'There is no image to paste. Copy a screenshot and allow Enquadre to paste it.': [
    'No hay ninguna imagen que pegar. Copia una captura y permite que Enquadre la pegue.',
    'Non hai ningunha imaxe que pegar. Copia unha captura e permite que Enquadre a pegue.',
    'Ez dago itsasteko irudirik. Kopiatu pantaila-argazki bat eta utzi Enquadreri itsasten.',
    "No hi ha cap imatge per enganxar. Copia una captura i permet que Enquadre l'enganxi.",
  ],
  'Your phone did not let Enquadre read that file. Share it to Enquadre from your gallery.': [
    'El móvil no ha dejado que Enquadre lea ese archivo. Compártelo con Enquadre desde la galería.',
    'O móbil non deixou que Enquadre lese ese ficheiro. Compárteo con Enquadre desde a galería.',
    'Telefonoak ez dio Enquadreri fitxategi hori irakurtzen utzi. Partekatu Enquadre-rekin galeriatik.',
    'El mòbil no ha deixat que Enquadre llegeixi aquest fitxer. Comparteix-lo amb Enquadre des de la galeria.',
  ],
  'That file could not be opened. Choose a PNG, JPEG or WebP image.': [
    'No se ha podido abrir ese archivo. Elige una imagen PNG, JPEG o WebP.',
    'Non se puido abrir ese ficheiro. Escolle unha imaxe PNG, JPEG ou WebP.',
    'Ezin izan da fitxategi hori ireki. Aukeratu PNG, JPEG edo WebP irudi bat.',
    "No s'ha pogut obrir aquest fitxer. Tria una imatge PNG, JPEG o WebP.",
  ],
};

// The first of the phone's languages that the app speaks.
const language = navigator.languages
  .map((tag) => tag.split('-')[0])
  .find((code) => code === 'en' || LANGUAGES.includes(code)) ?? 'en';

export const translate = (phrase) => PHRASES[phrase]?.[LANGUAGES.indexOf(language)] ?? phrase;

export function translatePage() {
  document.documentElement.lang = language;
  for (const element of document.querySelectorAll('[aria-label]')) {
    element.ariaLabel = translate(element.ariaLabel);
  }
  for (const element of document.querySelectorAll('[data-translate]')) {
    element.textContent = translate(element.textContent);
  }
}
