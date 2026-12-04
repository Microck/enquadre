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

      <section id="race">
        <h2>Speed race</h2>
        <SpeedRace />
      </section>

      <section id="tables">
        <h2>Full measurements</h2>
        <BenchmarkTables />
      </section>

      <section id="methodology">
        <h2>Methodology</h2>
        <ol>
          <li>Start one tool at default settings and dismiss any welcome window.</li>
          <li>Let the tool sit idle for 3 minutes, then sample private RAM every 5 seconds for 1 minute.</li>
          <li>Trigger the capture shortcut 21 times and stop the clock when the frame freezes.</li>
        </ol>
        <p className="docs-note">Editor timing, Wayland results, and tested-build details are in the <a href="/docs/benchmarks/">benchmark documentation</a>.</p>
        <p className="docs-note">
          Harnesses and raw runs live in{' '}
          <a href={`${REPO_URL}/tree/main/bench`} target="_blank" rel="noopener noreferrer">
            bench/
          </a>
          :{' '}
          <a href={`${REPO_URL}/blob/main/bench/windows-v011/run-record.md`} target="_blank" rel="noopener noreferrer">
            Windows
          </a>
          ,{' '}
          <a href={`${REPO_URL}/blob/main/bench/run-mac-2/run-record.md`} target="_blank" rel="noopener noreferrer">
            macOS
          </a>
          ,{' '}
          <a href={`${REPO_URL}/tree/main/bench/run-linux-2`} target="_blank" rel="noopener noreferrer">
            Linux
          </a>
          , and{' '}
          <a href={`${REPO_URL}/blob/main/bench/size-record.md`} target="_blank" rel="noopener noreferrer">
            size audit
          </a>
          .
        </p>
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
