import Link from 'next/link';
import { ArrowDownToLine } from 'lucide-react';
import { CaptureDemo } from '@/components/site/CaptureDemo';
import { SpeedRace } from '@/components/site/BenchmarksClient';
import { RelatedLinks } from '@/components/site/SitePrimitives';
import { VERSION } from '@/lib/site/data';

export default function OverviewPage() {
  return (
    <article className="article article-home">
      <div className="docs-install-stats">
        <Link href="/benchmarks/" className="stat-summary-link">
          <span>64.8 ms</span>
          <span className="stat-muted">capture</span>
          <span className="stat-muted" aria-hidden="true">
            ·
          </span>
          <span>1.2 MiB</span>
          <span className="stat-muted">idle (Windows)</span>
        </Link>

        <div className="stat-cta-group">
          <Link href="/install/" className="stat-download-link">
            <ArrowDownToLine size={13} aria-hidden="true" />
            <span>Download v{VERSION}</span>
          </Link>
        </div>
      </div>

      <header className="docs-header">
        <h1>The fastest screenshot tool, without the bloat</h1>
        <p className="tagline">
          Opens in 64.8 ms and idles at 1.2 MiB on Windows, with native offline builds for macOS
          and Linux.
        </p>
      </header>

      <CaptureDemo />

      <section id="how-it-works">
        <h2>How it works</h2>
        <ol>
          <li>
            <strong>Freeze the screen</strong> with <code>Ctrl+PrtSc</code> (Windows),{' '}
            <code>Cmd+Shift+1</code> (macOS), or <code>Ctrl+Shift+F9</code> (Linux X11).
          </li>
          <li>
            <strong>Snap or drag</strong> a window, inner pane, or custom region, then nudge by 1
            px with arrow keys.
          </li>
          <li>
            <strong>Copy, save, or annotate</strong> with arrows, redaction, numbered steps,
            spotlight, and mesh frames.
          </li>
          <li>
            <strong>Copy text offline</strong> using <code>Ctrl+Shift+C</code> (system OCR or
            optional PaddleOCR).
          </li>
        </ol>
        <p className="docs-note">
          Enable <strong>Quick copy</strong> or <strong>Quick save</strong> in Settings to finish on
          mouse release with no floating bar.
        </p>
      </section>

      <section id="benchmarks">
        <h2>Benchmarks</h2>
        <div className="stat-strip" aria-label="Measured highlights for enquadre 0.1.9">
          <div className="stat-card">
            <span className="stat-card-os">Windows (13 tools)</span>
            <strong className="stat-card-val">64.8 ms</strong>
            <span className="stat-card-sub">1.2 MiB idle · 1.9 MB installer</span>
          </div>
          <div className="stat-card">
            <span className="stat-card-os">macOS (3 tools)</span>
            <strong className="stat-card-val">45.3 ms</strong>
            <span className="stat-card-sub">12.2 MiB idle · 2.0 MB disk image</span>
          </div>
          <div className="stat-card">
            <span className="stat-card-os">Linux X11 (5 tools)</span>
            <strong className="stat-card-val">67.6 ms</strong>
            <span className="stat-card-sub">6.9 MiB idle · 4.0 MB tarball</span>
          </div>
        </div>

        <SpeedRace compact />

        <p className="docs-note">
          <Link href="/benchmarks/">See all benchmark tables and methodology</Link>
        </p>
      </section>

      <section id="architecture">
        <h2>Why it stays light</h2>
        <ul>
          <li>
            <strong>Plain native tray:</strong> Runs without a UI framework loaded so Windows idle
            memory stays at 1.2 MiB.
          </li>
          <li>
            <strong>Separate GPUI editor:</strong> Launches only when you edit and exits on close,
            returning memory immediately.
          </li>
          <li>
            <strong>Offline and focused:</strong> No account, no telemetry, and no cloud suite; add
            an after-capture hook if you want uploads.
          </li>
          <li>
            <strong>Free and open source:</strong> Licensed under AGPLv3 with updates focused on bug
            fixes, latency, and small daily polish.
          </li>
        </ul>
      </section>

      <RelatedLinks
        links={[
          { href: '/install/', label: 'Download and install for Windows, macOS, or Linux' },
          { href: '/features/', label: 'Explore capture, annotation, OCR, and hooks' },
          { href: '/benchmarks/', label: 'Inspect all benchmark tables and methodology' },
          { href: '/docs/', label: 'Read the full reference documentation', useAnchor: true },
        ]}
      />
    </article>
  );
}
