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
          Enquadre opens in 64.8 ms and idles at 1.2 MiB on Windows, with native offline builds for
          macOS and Linux that stay focused on screenshots instead of turning into a 500 MB suite.
        </p>
      </header>

      <CaptureDemo />

      <section id="how-it-works">
        <h2>How you use it</h2>
        <ol>
          <li>
            <strong>Press your shortcut</strong> (<code>Ctrl+PrtSc</code> on Windows,{' '}
            <code>Cmd+Shift+1</code> on macOS, or <code>Ctrl+Shift+F9</code> on Linux X11) to
            freeze the screen.
          </li>
          <li>
            <strong>Drag a region or click a window</strong> with automatic snapping to windows and
            panes, plus a pixel magnifier beside your pointer.
          </li>
          <li>
            <strong>Nudge by a pixel</strong> using arrow keys (<code>Shift</code> plus arrows to
            resize, <code>R</code> to bring back the last region).
          </li>
          <li>
            <strong>Copy, save, or edit</strong> from the bar beneath the selection to add arrows,
            text, redaction, numbered steps, spotlight, or a background frame.
          </li>
          <li>
            <strong>Extract text offline</strong> with <code>Ctrl+Shift+C</code> (
            <code>Cmd+Shift+C</code> on macOS) using system OCR or optional offline PaddleOCR.
          </li>
        </ol>
        <div className="docs-callout">
          <p>
            Turn on <strong>Quick copy</strong> or <strong>Quick save</strong> in Settings to skip
            the action bar and act the moment you release the mouse button, or add a 1 to 10 second
            delay to capture open menus.
          </p>
        </div>
      </section>

      <section id="speed">
        <h2>Fastest to the capture screen, lightest in the tray</h2>
        <p>
          Measured across Windows, macOS, and Linux at default settings (enquadre 0.1.9), enquadre
          beats the tools you already know on capture latency and idle memory without pulling a
          heavy runtime into RAM. On Windows (13 tools), it ranks #1 on capture latency (64.8 ms),
          first press (93.4 ms), idle RAM (1.2 MiB), and installer download (1.9 MB). On macOS, it
          opens in 45.3 ms at 12.2 MiB idle. On Linux X11, it opens in 67.6 ms at 6.9 MiB idle.
        </p>

        <SpeedRace compact />

        <p>
          <Link href="/benchmarks/">Read the full benchmark tables and methodology</Link>
        </p>
      </section>

      <section id="why-it-stays-light">
        <h2>Why it idles at 1.2 MiB</h2>
        <p>
          Most screenshot tools start simple and slowly absorb screen recorders, cloud drives,
          accounts, and background services that sit in RAM all day. Enquadre keeps the tray in
          plain native code with no UI framework loaded, which is how it idles at 1.2 MiB on
          Windows. The editor runs in a separate GPUI process and exits the moment you close it,
          leaving nothing behind in memory.
        </p>
        <p>
          Everything stays on your machine with no account and no telemetry. Direct installs check
          GitHub Releases once a day and only tell you when a new version is out, while
          package-manager installs skip update checks completely. If you want uploads, plug in your
          own after-capture command.
        </p>
      </section>

      <section id="scope">
        <h2>A screenshot tool should stay simple</h2>
        <p>
          Enquadre is not chasing a bloated feature roadmap. Updates exist to fix bugs, shave
          milliseconds or megabytes, and smooth out small quality-of-life details that make daily
          captures better. You should understand the whole app in thirty seconds and trust that the
          next release will not bury it under gimmicks.
        </p>
      </section>

      <section id="licensing">
        <h2>Licensing</h2>
        <p>
          Enquadre is free, offline, and open source under AGPLv3, with native builds for Windows,
          macOS, and Linux.
        </p>
      </section>

      <RelatedLinks
        links={[
          { href: '/install/', label: 'Download and install for Windows, macOS, or Linux' },
          { href: '/features/', label: 'Explore capture, annotation, OCR, and hooks' },
          { href: '/benchmarks/', label: 'Inspect all benchmark tables and raw methodology' },
          { href: '/docs/', label: 'Read the full reference documentation', useAnchor: true },
        ]}
      />
    </article>
  );
}
