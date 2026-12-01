import Link from 'next/link';
import type { Metadata } from 'next';
import { FeaturesShowcase } from '@/components/site/FeaturesShowcase';
import { CopyCommand, RelatedLinks } from '@/components/site/SitePrimitives';

export const metadata: Metadata = {
  title: 'Features',
  description:
    'Region and window capture, quick copy and save, GPUI annotation editor, offline OCR, and after-capture shell hooks.',
};

export default function FeaturesPage() {
  return (
    <article className="article">
      <header className="docs-header">
        <h1>Features</h1>
        <p className="tagline">Everything enquadre does, and nothing it does not need</p>
      </header>

      <section id="preview">
        <h2>Interactive preview</h2>
        <p>Select a workflow below to inspect how each part of enquadre behaves.</p>
        <FeaturesShowcase />
      </section>

      <section id="capture">
        <h2>Capture screen</h2>
        <p>
          Press your shortcut, click the tray or Dock icon, or pick <strong>Capture</strong> from
          the tray menu to freeze the screen and start selecting.
        </p>
        <ul>
          <li>
            <strong>Region and window snapping:</strong> Drag across any custom rectangle, or click
            with <strong>Snap to windows</strong> enabled to highlight and capture the innermost
            window or pane under your pointer.
          </li>
          <li>
            <strong>Pixel magnifier:</strong> A live loupe next to the pointer displays nearby
            pixels and exact coordinates so edges land where you expect.
          </li>
          <li>
            <strong>Keyboard control:</strong> Move a selection by 1 px with arrow keys (10 px with{' '}
            <code>Ctrl</code>), resize with <code>Shift</code> plus arrows, hold <code>Space</code>{' '}
            while dragging to reposition, or press <code>R</code> to bring back the last region.
          </li>
          <li>
            <strong>Flexible chrome:</strong> Toggle window snapping (<code>W</code>) or the
            magnifier (<code>M</code>) on the fly, include the cursor when needed, or switch the
            selection bar to icon-only buttons.
          </li>
        </ul>
      </section>

      <section id="quick-actions">
        <h2>Quick actions and delay</h2>
        <p>
          When you want a screenshot copied or written to disk with zero extra clicks, turn on{' '}
          <strong>Quick copy</strong> or <strong>Quick save</strong> in Settings. Both bypass the
          floating bar and run the moment you release the mouse button, either on your main
          shortcut or on a dedicated second shortcut.
        </p>
        <p>
          Quick save writes timestamped PNGs straight to your chosen folder without a dialog and
          never overwrites an existing file. Set a 1 to 10 second countdown delay in Settings (or
          trigger a one-off 3, 5, or 10 second delay from the tray menu) when you need time to open
          a dropdown menu or hover over a control.
        </p>
      </section>

      <section id="editor">
        <h2>Annotation editor</h2>
        <p>
          Click <strong>Edit</strong> under a selection, pick <strong>Open image...</strong> or{' '}
          <strong>Edit clipboard image</strong> from the tray menu, or run{' '}
          <code>Enquadre &lt;image&gt;</code>. The editor opens in a separate GPUI process and
          exits when you close it so idle memory stays low.
        </p>
        <ul>
          <li>
            <strong>Editable drawings:</strong> Arrows, pen strokes, highlights, rectangles, and
            text remain selectable objects until you copy or save, so you can move, resize,
            restyle, reorder, duplicate, or delete them.
          </li>
          <li>
            <strong>Redaction:</strong> Cover sensitive areas with pixelation, blur, or solid
            black. Use solid black whenever content must be hidden completely.
          </li>
          <li>
            <strong>Steps, spotlight, and crop:</strong> Place auto-incrementing numbered markers,
            dim everything outside a focus box, rotate or flip, and crop freeform or to{' '}
            <code>1:1</code>, <code>4:3</code>, <code>16:9</code>, or <code>9:16</code>.
          </li>
          <li>
            <strong>Frames and image layers:</strong> Wrap captures in one of ten background
            presets or a custom color with padding, rounded corners, and a shadow. Paste an image
            from the clipboard or drop a file onto the editor to place it as an editable layer.
          </li>
          <li>
            <strong>Export formats:</strong> Save as PNG, JPEG with configurable quality, or
            lossless WebP. The editor remembers your last tool, color, stroke size, and format.
          </li>
        </ul>
      </section>

      <section id="ocr">
        <h2>Text recognition (OCR)</h2>
        <p>
          Press <code>Ctrl+Shift+C</code> (<code>Cmd+Shift+C</code> on macOS) or click the scan
          icon in the editor to copy the words inside a capture straight to your clipboard.
        </p>
        <p>
          On first use, choose your system OCR engine (Windows.Media.Ocr on Windows, Vision on
          macOS, or Tesseract on Linux when installed) or download offline PaddleOCR (about 32 MB)
          on demand for stronger multi-language recognition. Everything runs locally on your
          machine.
        </p>
      </section>

      <section id="after-capture">
        <h2>After-capture hook</h2>
        <p>
          Enquadre never includes a built-in cloud service or mandatory upload host. Instead, you
          can run any local script or upload command automatically after every copy or save by
          adding an <code>after</code> line in Settings or <code>settings.txt</code>:
        </p>
        <CopyCommand
          command="after curl -s -F file=@{file} https://example.com/upload"
          label="Copy after-capture hook example"
        />
        <p>
          Enquadre replaces <code>{'{file}'}</code> with the quoted path to the saved image (or a
          dedicated temporary PNG after a copy). If the command prints an <code>http</code> or{' '}
          <code>https</code> link, enquadre copies that link to your clipboard automatically.
        </p>
      </section>

      <section id="settings">
        <h2>Plain-text settings</h2>
        <p>
          Every option in the Settings window saves immediately to a readable{' '}
          <code>settings.txt</code> file using plain <code>name value</code> lines, making it easy
          to back up or sync in dotfiles:
        </p>
        <div className="table-scroll">
          <table className="docs-reference-table">
            <thead>
              <tr>
                <th scope="col">System</th>
                <th scope="col">Settings directory</th>
              </tr>
            </thead>
            <tbody>
              <tr>
                <td>Windows</td>
                <td>
                  <code>%LOCALAPPDATA%\Enquadre</code>
                </td>
              </tr>
              <tr>
                <td>macOS</td>
                <td>
                  <code>~/Library/Application Support/Enquadre</code>
                </td>
              </tr>
              <tr>
                <td>Linux</td>
                <td>
                  <code>~/.config/Enquadre</code>
                </td>
              </tr>
            </tbody>
          </table>
        </div>
      </section>

      <section id="shortcuts">
        <h2>Keyboard shortcuts</h2>
        <p>
          Key bindings for the capture screen and annotation editor. On macOS, use <code>Cmd</code>{' '}
          where <code>Ctrl</code> is shown.
        </p>
        <div className="table-scroll">
          <table className="docs-reference-table">
            <thead>
              <tr>
                <th scope="col">Shortcut</th>
                <th scope="col">Action</th>
              </tr>
            </thead>
            <tbody>
              <tr>
                <td>
                  <code>Ctrl+C</code> / <code>Enter</code>
                </td>
                <td>Copy the selection on the capture screen</td>
              </tr>
              <tr>
                <td>
                  <code>Arrows</code> / <code>Shift+Arrows</code>
                </td>
                <td>Move or resize the selection by 1 px (10 px with Ctrl)</td>
              </tr>
              <tr>
                <td>
                  <code>R</code> / <code>W</code> / <code>M</code>
                </td>
                <td>Restore last region, toggle window snapping, toggle magnifier</td>
              </tr>
              <tr>
                <td>
                  <code>1</code> to <code>9</code>, <code>S</code>, <code>N</code>
                </td>
                <td>
                  Select, Pen, Highlight, Arrow, Rectangle, Text, Redact, Crop, Frame, Spotlight,
                  Numbered step
                </td>
              </tr>
              <tr>
                <td>
                  <code>Ctrl+Shift+C</code>
                </td>
                <td>Copy recognized text from the image (OCR)</td>
              </tr>
              <tr>
                <td>
                  <code>Ctrl+V</code> / <code>Ctrl+D</code>
                </td>
                <td>Paste an image as a layer, or duplicate the selected drawing</td>
              </tr>
              <tr>
                <td>
                  <code>Ctrl+Z</code> / <code>Ctrl+Y</code>
                </td>
                <td>Undo and redo</td>
              </tr>
              <tr>
                <td>
                  <code>?</code> / <code>Esc</code>
                </td>
                <td>Open shortcut list, or close menus and exit</td>
              </tr>
            </tbody>
          </table>
        </div>
        <p className="docs-note">
          See the <a href="/docs/capture/">Capture</a> and <a href="/docs/editor/">Editor</a>{' '}
          reference pages for the complete shortcut tables.
        </p>
      </section>

      <RelatedLinks
        links={[
          { href: '/install/', label: 'Install enquadre on Windows, macOS, or Linux' },
          { href: '/benchmarks/', label: 'Compare speed, RAM, and install size' },
          { href: '/docs/', label: 'Open full reference documentation', useAnchor: true },
        ]}
      />
    </article>
  );
}
