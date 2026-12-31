import './features.css';
import type { Metadata } from 'next';
import {
  CaptureVisualGrid,
  EditorVisualGrid,
  WorkflowVisualGrid,
} from '@/components/site/FeaturesShowcase';
import { RelatedLinks } from '@/components/site/SitePrimitives';

export const metadata: Metadata = {
  title: 'Features',
  description:
    'Window and region capture, GPUI annotation editor, manual and automatic PII redaction, mesh frames, offline OCR, and after-capture hooks.',
};

export default function FeaturesPage() {
  return (
    <article className="article">
      <header className="docs-header">
        <h1>Features</h1>
        <p className="tagline">Capture, annotate, auto-redact PII, extract text, and wire your own hooks.</p>
      </header>

      <section id="capture">
        <h2>Capture</h2>
        <CaptureVisualGrid />
      </section>

      <section id="editor">
        <h2>Annotation editor</h2>
        <p className="docs-note">
          Runs in a separate GPUI process and exits on close so idle RAM stays low.
        </p>
        <EditorVisualGrid />
      </section>

      <section id="workflow">
        <h2>OCR, Auto PII, and hooks</h2>
        <WorkflowVisualGrid />
      </section>

      <section id="shortcuts">
        <h2>Shortcuts and config</h2>
        <div className="shortcut-pair-grid">
          <div className="shortcut-col">
            <h3>Capture</h3>
            <div className="shortcut-list">
              <div><span className="shortcut-keys"><code>Ctrl+C</code> <code>Enter</code></span><span>Copy selection</span></div>
              <div><span className="shortcut-keys"><code>Arrows</code></span><span>Move 1 px (10 px with Ctrl)</span></div>
              <div><span className="shortcut-keys"><code>Shift+Arrows</code></span><span>Resize selection</span></div>
              <div><span className="shortcut-keys"><code>R</code> <code>W</code> <code>M</code></span><span>Last region, snap, magnifier</span></div>
              <div><span className="shortcut-keys"><code>G</code> <code>C</code></span><span>Crosshair guides, copy pixel hex</span></div>
            </div>
          </div>
          <div className="shortcut-col">
            <h3>Editor</h3>
            <div className="shortcut-list">
              <div><span className="shortcut-keys"><code>1-9</code> <code>S</code> <code>N</code> <code>I</code></span><span>Switch tools and color picker</span></div>
              <div><span className="shortcut-keys"><code>Ctrl+Shift+C</code></span><span>Copy text (OCR)</span></div>
              <div><span className="shortcut-keys"><code>Ctrl+Shift+R</code></span><span>Auto-redact PII</span></div>
              <div><span className="shortcut-keys"><code>]</code> <code>F</code> <code>0</code></span><span>Rotate 90°, flip, reset</span></div>
              <div><span className="shortcut-keys"><code>Ctrl+V</code> <code>Ctrl+D</code></span><span>Paste layer or duplicate</span></div>
            </div>
          </div>
        </div>

        <div className="colophon-table" aria-label="Plain-text settings.txt locations">
          <div className="colophon-row">
            <span className="colophon-label">Windows settings.txt</span>
            <span className="colophon-value"><code>%LOCALAPPDATA%\Enquadre</code></span>
          </div>
          <div className="colophon-row">
            <span className="colophon-label">macOS settings.txt</span>
            <span className="colophon-value"><code>~/Library/Application Support/Enquadre</code></span>
          </div>
          <div className="colophon-row">
            <span className="colophon-label">Linux settings.txt</span>
            <span className="colophon-value"><code>~/.config/Enquadre</code></span>
          </div>
        </div>

        <p className="docs-note">
          Use <code>Cmd</code> on macOS where <code>Ctrl</code> is shown. Full tables live in the{' '}
          <a href="/docs/capture/">Capture</a> and <a href="/docs/editor/">Editor</a> docs.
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
