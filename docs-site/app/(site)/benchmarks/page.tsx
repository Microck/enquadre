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
          Capture latency, idle memory, and install size measured on one machine per platform
        </p>
      </header>

      <p className="docs-note">
        Every tool ran alone at default settings. Capture is the median of presses 2 to 21, first
        press follows 3 minutes idle, and lower is better.
      </p>

      <section id="race">
        <h2>Speed race</h2>
        <SpeedRace />
      </section>

      <section id="tables">
        <h2>Full measurements</h2>
        <p className="docs-note">
          Click any column header to sort. Highlighted numbers mark the lowest value in each column.
        </p>
        <BenchmarkTables />
      </section>

      <section id="methodology">
        <h2>Methodology</h2>
        <ol>
          <li>Start one tool at default settings and dismiss any welcome window.</li>
          <li>Let the tool sit idle for 3 minutes, then sample private RAM every 5 seconds for 1 minute.</li>
          <li>Trigger the capture shortcut 21 times and stop the clock when the frame freezes.</li>
        </ol>
        <p className="docs-note">
          Harnesses and raw runs live in{' '}
          <a href={`${REPO_URL}/tree/main/bench`} target="_blank" rel="noopener noreferrer">
            bench/
          </a>
          :{' '}
          <a href={`${REPO_URL}/blob/main/bench/latency/run-record.md`} target="_blank" rel="noopener noreferrer">
            Windows
          </a>
          ,{' '}
          <a href={`${REPO_URL}/blob/main/bench/mac-latency/run-record.md`} target="_blank" rel="noopener noreferrer">
            macOS
          </a>
          ,{' '}
          <a href={`${REPO_URL}/blob/main/bench/linux-latency/run-record.md`} target="_blank" rel="noopener noreferrer">
            Linux
          </a>
          , and{' '}
          <a href={`${REPO_URL}/blob/main/bench/size-record.md`} target="_blank" rel="noopener noreferrer">
            size audit
          </a>
          .
        </p>
      </section>

      <section id="tool-notes">
        <h2>Tool notes</h2>
        <details className="bench-details">
          <summary>Per-tool caveats and test settings (8 tools)</summary>
          <ul>
            <li><strong>Flameshot 15:</strong> Capture Active Monitor enabled so multi-monitor setups do not prompt first.</li>
            <li><strong>Lightshot:</strong> Bound to Delete on the test PC; the key choice does not change latency.</li>
            <li><strong>ShareX:</strong> Welcome window closed before the 3-minute idle wait.</li>
            <li><strong>ksnip, Snipaste, PicPick, Snagit:</strong> Windows trims private memory gradually at idle.</li>
            <li><strong>XerahS:</strong> Start minimized to tray enabled so closing its window keeps it resident.</li>
            <li><strong>Snagit 13:</strong> Licensed copy on the test PC; download omitted because v13 is no longer distributed.</li>
            <li><strong>Snow Shot:</strong> Idle RAM includes the OCR helper spawned at launch.</li>
            <li><strong>Snipaste &amp; PixPin:</strong> Escape cancel prompts are confirmed automatically by the harness.</li>
          </ul>
        </details>
      </section>

      <section id="scope">
        <h2>Scope limits</h2>
        <ul className="compact-notes">
          <li>Each OS ran on one machine; slower hardware scales totals up while relative order holds.</li>
          <li>Linux ran on X11 inside Ubuntu 24.04; on Wayland, every tool passes through the desktop portal.</li>
        </ul>
      </section>

      <RelatedLinks
        links={[
          { href: '/install/', label: 'Download enquadre for your platform' },
          { href: '/features/', label: 'Explore capture, annotation, OCR, and hooks' },
          { href: '/docs/benchmarks/', label: 'Read the benchmark reference doc', useAnchor: true },
        ]}
      />
    </article>
  );
}
