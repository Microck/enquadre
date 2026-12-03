import Link from 'next/link';
import { CaptureDemo } from '@/components/site/CaptureDemo';
import { SpeedRace } from '@/components/site/BenchmarksClient';
import { OverviewPlatformHeader, RelatedLinks } from '@/components/site/SitePrimitives';

export default function OverviewPage() {
  return (
    <article className="article article-home">
      <OverviewPlatformHeader />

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
