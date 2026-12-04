import type { Metadata } from 'next';
import { BenchmarkTables, SpeedRace } from '@/components/site/BenchmarksClient';
import { RelatedLinks } from '@/components/site/SitePrimitives';
import { LINUX_EDITOR_BENCH, MAC_EDITOR_BENCH, REPO_URL, WAYLAND_BENCH } from '@/lib/site/data';

export const metadata: Metadata = {
  title: { absolute: 'Benchmarks: enquadre vs. 12 screenshot tools' },
  description:
    'Shortcut-to-capture latency, idle memory, editor memory, and download size for enquadre and 12 other screenshot tools measured on the same machine.',
};

function EditorTable({ rows }: { rows: typeof LINUX_EDITOR_BENCH }) {
  return (
    <div className="table-scroll">
      <table className="docs-reference-table">
        <thead>
          <tr>
            <th scope="col">Tool</th>
            <th scope="col">Start of timing</th>
            <th scope="col" className="num">First open</th>
            <th scope="col" className="num">Warm open</th>
            <th scope="col" className="num">Editing RAM</th>
            <th scope="col" className="num">RAM after close</th>
          </tr>
        </thead>
        <tbody>
          {rows.map((row) => (
            <tr key={row.tool}>
              <th scope="row">{row.tool}</th>
              <td>{row.start}</td>
              <td className="num">{row.first ?? 'N/A'}</td>
              <td className="num">{row.warm ?? 'N/A'}</td>
              <td className="num">{row.editing}</td>
              <td className="num">{row.after}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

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
        <p className="docs-note">The 4 December Unix performance candidate leads all nine measured columns on macOS and Linux X11. Candidate figures and package sizes are separate from the signed release artifacts. <a href={`${REPO_URL}/blob/main/docs/performance/scoreboard.md`}>Build hashes, methods and raw evidence</a></p>
        <BenchmarkTables />
      </section>

      <section id="mac-editor">
        <h2>macOS editor</h2>
        <p>Each tool completed 11 trials on the same Mac. The warm time is the median of
          the ten opens after the first. Memory is the median sampled three seconds after opening or closing.</p>
        <EditorTable rows={MAC_EDITOR_BENCH} />
        <p className="docs-note">Measured from the listed action until WindowServer detected the editor
          window on a MacBook Pro M5 with macOS 26.3. The fixture is hidden before editing memory is sampled. <a href={`${REPO_URL}/tree/main/bench/unix-performance/mac`}>macOS editor trials</a></p>
      </section>

      <section id="linux-editor">
        <h2>Linux editor on X11</h2>
        <p>All five tools completed 11 trials on the same Cinnamon VM. The warm time is the median of
          the ten opens after the first. Memory is the median sampled three seconds after opening or closing.</p>
        <EditorTable rows={LINUX_EDITOR_BENCH} />
        <p className="docs-note">Spectacle exits when the overlay closes, so its after-close RAM is excluded from the resident-memory comparison. <a href={`${REPO_URL}/tree/main/bench/unix-v011`}>Run record and trials</a></p>
      </section>

      <section id="wayland">
        <h2>Wayland capture on Sway</h2>
        <p>The probe first saw the frozen frame from the enquadre performance candidate at {WAYLAND_BENCH.first} after three minutes
          idle. The warm median was {WAYLAND_BENCH.warm}. All {WAYLAND_BENCH.completed} trials froze the
          test pattern and closed with Escape.</p>
        <p className="docs-note">Headless Sway 1.9 at 1920 × 1080 and 60 Hz in the Linux VM. Timing starts
          at the capture command and includes the probe overhead. The native editor also passed resize, Copy and close checks. This is not a competitor ranking. <a href={`${REPO_URL}/tree/main/bench/unix-performance/linux/wayland-configure-final-1`}>Wayland trials</a></p>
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
