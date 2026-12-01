import Link from 'next/link';
import type { Metadata } from 'next';
import { BenchmarkTables, SpeedRace } from '@/components/site/BenchmarksClient';
import { RelatedLinks } from '@/components/site/SitePrimitives';
import { REPO_URL } from '@/lib/site/data';

export const metadata: Metadata = {
  title: { absolute: 'Benchmarks: enquadre vs. 12 screenshot tools' },
  description:
    'Shortcut-to-capture latency, idle memory, editor memory, and download size for enquadre and 12 other screenshot tools measured on the same machine.',
};

export default function BenchmarksPage() {
  return (
    <article className="article">
      <header className="docs-header">
        <h1>Benchmarks</h1>
        <p className="tagline">
          Capture latency, idle memory, and install footprint measured on the same hardware
        </p>
      </header>

      <p>
        Each tool ran alone at default settings on one machine per platform, and the clock stopped
        only when its capture screen displayed the frozen screenshot. Times are the median of
        presses 2 to 21, first press comes after 3 minutes idle, and lower is better.
      </p>

      <section id="race">
        <h2>Speed race</h2>
        <p>
          Start every tool at the same instant and watch each bar fill at its measured
          shortcut-to-capture speed.
        </p>
        <SpeedRace />
      </section>

      <section id="tables">
        <h2>Full measurements</h2>
        <p>
          Click any column header to sort. Highlighted values mark the lowest measurement in each
          column, including columns where another tool beats enquadre.
        </p>
        <BenchmarkTables />
      </section>

      <section id="methodology">
        <h2>Methodology</h2>
        <p>
          Every benchmark harness and raw JSON run log is published in{' '}
          <a href={`${REPO_URL}/tree/main/bench`} target="_blank" rel="noopener noreferrer">
            bench/
          </a>{' '}
          so anyone can inspect or repeat the test. Each tool runs from a clean start:
        </p>
        <ol>
          <li>Start the tool and dismiss any first-run welcome window.</li>
          <li>Let the tool sit idle for 3 minutes.</li>
          <li>Sample private memory every 5 seconds for 1 minute and record the median.</li>
          <li>
            Trigger the capture shortcut 21 times with pauses between runs, pressing Escape after
            each capture.
          </li>
        </ol>
        <p>
          The harness covers the display with a static gray region beside a square that changes
          brightness on every frame. A tool counts as ready when that square freezes for good,
          proving the screenshot itself is on screen rather than an empty window shell. Frame reads
          use DXGI desktop duplication on Windows, ScreenCaptureKit on macOS, and the X server on
          Linux.
        </p>
        <p className="docs-note">
          On the Windows test PC, the harness observes its own change in 7 ms, and a blank black
          window shown the instant a hotkey arrives appears in 12 ms, setting the practical floor.
          Raw runs:{' '}
          <a
            href={`${REPO_URL}/blob/main/bench/windows-results-pattern.json`}
            target="_blank"
            rel="noopener noreferrer"
          >
            Windows
          </a>
          ,{' '}
          <a
            href={`${REPO_URL}/tree/main/bench/run-mac-2`}
            target="_blank"
            rel="noopener noreferrer"
          >
            macOS
          </a>
          ,{' '}
          <a
            href={`${REPO_URL}/tree/main/bench/run-linux-2/vm-018-audit`}
            target="_blank"
            rel="noopener noreferrer"
          >
            Linux
          </a>
          , and{' '}
          <a
            href={`${REPO_URL}/blob/main/bench/size-record.md`}
            target="_blank"
            rel="noopener noreferrer"
          >
            size audit
          </a>
          .
        </p>
      </section>

      <section id="tool-notes">
        <h2>Tool notes</h2>
        <ul>
          <li>
            <strong>Flameshot 15</strong> on multi-monitor Windows setups asks which monitor to
            capture before showing its capture screen. Its Capture Active Monitor option was turned
            on so it matches the other tools.
          </li>
          <li>
            <strong>Lightshot</strong> ran on Delete, the key bound on the test PC; the binding
            does not affect latency.
          </li>
          <li>
            <strong>ShareX</strong> opens a welcome window on first launch, which the script closes
            before the 3-minute idle period.
          </li>
          <li>
            <strong>ksnip, Snipaste, PicPick, and Snagit</strong> lose private memory gradually
            while Windows trims them at idle, so their idle readings depend more on timing.
          </li>
          <li>
            <strong>XerahS</strong> requires Start minimized to tray enabled so closing its window
            does not exit the app.
          </li>
          <li>
            <strong>Snagit 13</strong> is the licensed version on the Windows test PC; TechSmith no
            longer distributes the version 13 installer, so its download column is omitted.
          </li>
          <li>
            <strong>Snow Shot</strong> memory includes the text-recognition helper it spawns at
            launch.
          </li>
          <li>
            <strong>Snipaste and PixPin</strong> prompt to confirm cancelling on Escape; the script
            confirms automatically.
          </li>
        </ul>
      </section>

      <section id="scope">
        <h2>What is not measured</h2>
        <p>
          Each platform was tested on one machine. Slower hardware slows every tool down, while the
          relative ordering carries across machines. Linux was measured on X11 inside an Ubuntu
          24.04 virtual machine; on Wayland, every screenshot tool passes through the desktop
          screenshot portal.
        </p>
      </section>

      <RelatedLinks
        links={[
          { href: '/install/', label: 'Download enquadre for your platform' },
          { href: '/features/', label: 'See how the tray and separate editor work' },
          { href: '/docs/benchmarks/', label: 'Read the benchmark reference doc', useAnchor: true },
        ]}
      />
    </article>
  );
}
