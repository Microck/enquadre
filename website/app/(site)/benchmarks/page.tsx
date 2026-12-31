import type { Metadata } from 'next';
import { BenchmarkTables, SpeedRace } from '@/components/site/BenchmarksClient';
import { RelatedLinks } from '@/components/site/SitePrimitives';
import { REPO_URL, BENCHMARK_SOURCE } from '@/lib/site/data';

export const metadata: Metadata = {
  title: { absolute: 'Benchmarks: enquadre and other screenshot tools' },
  description:
    'Shortcut-to-capture latency, idle memory, editor memory, and download size for enquadre and other screenshot tools under matching conditions.',
};

export default function BenchmarksPage() {
  return (
    <article className="article">
      <header className="docs-header">
        <h1>Benchmarks</h1>
        <p className="tagline">
          Capture latency, idle memory, and install size measured on a fixed setup per platform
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
          <li>Run one tool at a time on the same configuration for each platform.</li>
          <li>Wait three minutes, then sample private memory every five seconds for one minute.</li>
          <li>Record the first shortcut press separately and take the median of the next 20 presses.</li>
        </ol>
        <p>
          Windows capture timing includes the time to confirm a frozen screenshot. The current
          observer reads a changing marker twice under the tool’s window and checks that it stays
          fixed for at least 300 ms. The timer stops at the second read. Older releases used a
          single run and could stop early when the desktop stopped sending frames.
        </p>
        <p>
          Routine checks measure enquadre against stored results for the same setup. The release
          gate requires a win in every measured category. Ties and incomplete runs block release.
        </p>
        <p className="docs-note">
          The benchmark code lives in{' '}
          <a href={`${REPO_URL}/tree/main/bench`} target="_blank" rel="noopener noreferrer">
            bench/
          </a>{' '}
          (see the{' '}
          <a href={`${REPO_URL}/releases/download/v${BENCHMARK_SOURCE.version}/benchmark-results.json`} target="_blank" rel="noopener noreferrer">
            qualified release results
          </a>{' '}
          for tested source and benchmark environments).
        </p>
      </section>

      <RelatedLinks
        links={[
          { href: '/install/', label: 'Download enquadre for your platform' },
          { href: '/features/', label: 'Explore capture, annotation, OCR, Auto PII, and hooks' },
          { href: '/docs/benchmarks/', label: 'Read the benchmark reference doc', useAnchor: true },
        ]}
      />
    </article>
  );
}
