# enquadre for phones

an installable web page that annotates screenshots on android and ios, with no app store and no build step.

- **android:** open the page in chrome and choose **install app**. then take a screenshot, tap **share** and pick **enquadre**.
- **ios:** open the page in safari and choose **add to home screen**. ios does not let web apps receive shared images, so tap **open**, or copy the screenshot and tap **paste**.

## opening it after every ios screenshot

the shortcuts app can copy each new screenshot and open enquadre, where **paste** is the only tap left. nobody has tried these steps on an iphone yet, and the names may differ slightly.

1. in shortcuts, create a shortcut and add the trigger **when a screenshot is saved** (ios 27). turn off its notification.
2. add **get latest screenshots**, with a count of 1.
3. add **copy to clipboard**.
4. add **open urls** with the address of the page.

before ios 27, leave the trigger out and run the shortcut from **settings > accessibility > touch > back tap**.

## how it works

screenshots never leave the phone. the content security policy in `index.html` only allows the site's own files, and `sw.js` answers the share request on the device.

| file | what it does |
| --- | --- |
| `app.js` | touch input, buttons, opening and exporting |
| `decode.js` | reading images, even when the phone cuts off their end |
| `draw.js` | draws the screenshot and its marks |
| `text.js`, `text-entry.js` | drawing text, and writing it with bold, italic and underline |
| `translate.js` | spanish, galician, basque and catalan, chosen from the phone language |
| `hold-menu.js` | choosing the style of a tool by holding its button |
| `redact.js` | black, white and blurred redactions |
| `color.js` | the color wheel |
| `sw.js` | receives shared screenshots and works offline |

to try it locally, run `python3 -m http.server` in this folder and open `http://localhost:8000`.
