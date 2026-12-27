// Receives screenshots from the phone's share menu and keeps the app working offline.

const APP_FILES = [
  './', 'style.css', 'manifest.webmanifest', 'icons/app-192.png',
  ...['app', 'color', 'decode', 'draw', 'hold-menu', 'redact', 'text', 'text-entry', 'translate'].map((name) => `${name}.js`),
  ...[
    'arrow', 'arrow-hand', 'black', 'blur', 'crop', 'delete', 'download', 'image', 'redact', 'redo', 'step', 'text-sans',
    'text-serif', 'white',
  ].map((name) => `icons/${name}.svg`),
];

self.oninstall = (event) => {
  event.waitUntil(caches.open('app').then((cache) => cache.addAll(APP_FILES)));
};

self.onfetch = (event) => {
  const { request } = event;
  if (request.method === 'POST') event.respondWith(receiveShare(request));
  else event.respondWith(loadAppFile(request));
};

// The share menu posts the image to the address set in manifest.webmanifest. This worker answers
// that request itself, so the image never reaches the network.
async function receiveShare(request) {
  const image = (await request.formData()).get('image');
  if (image) await (await caches.open('shared')).put('shared-image', new Response(image));
  return Response.redirect('./', 303);
}

// The network first, so updates arrive on the next launch; the saved copy when offline. Asking the
// server every time keeps the browser from mixing old and new files.
async function loadAppFile(request) {
  try {
    const response = await fetch(request, { cache: 'no-cache' });
    if (response.ok) await (await caches.open('app')).put(request, response.clone());
    return response;
  } catch {
    return caches.match(request);
  }
}
