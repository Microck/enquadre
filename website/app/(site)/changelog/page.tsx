import { readFileSync } from 'node:fs';
import releaseHistory from '@/lib/site/release-history.json';
import type { Metadata } from 'next';
import { RelatedLinks } from '@/components/site/SitePrimitives';
import { RELEASES_URL, REPO_URL } from '@/lib/site/data';

export const metadata: Metadata = {
  title: 'Changelog',
  description:
    'Release history for enquadre: bug fixes, latency and size reductions, and small quality-of-life improvements.',
};

type Release = { publishedAt: string; timings: string[]; previous?: string };
const published: Record<string, Release> = releaseHistory;
const dateFormat = new Intl.DateTimeFormat('en-US', { dateStyle: 'long', timeZone: 'Europe/Madrid' });

export default function ChangelogPage() {
  const markdown = readFileSync('../CHANGELOG.md', 'utf8');
  const releases = markdown.split(/^### /m).slice(1).flatMap((section) => {
    const [heading, ...lines] = section.trim().split(/\r?\n/);
    const version = heading.split(' ')[0];
    const release = published[`v${version}`];
    if (!release) return [];

    const changes = lines
      .filter((line) => line.startsWith('- '))
      .map((line) => line.slice(2).replaceAll('`', ''));
    return [{ ...release, version, date: dateFormat.format(new Date(release.publishedAt)), changes }];
  });

  return (
    <article className="article">
      <header className="docs-header">
        <h1>Changelog</h1>
        <p className="tagline">
          Release history focused on bug fixes, lower latency, smaller binaries, and small
          quality-of-life refinements
        </p>
      </header>

      <div>
        {releases.map((release, index) => (
          <section key={release.version} id={`v${release.version}`} className="release-entry">
            <div className="release-heading">
              <h2>
                <a
                  href={`${REPO_URL}/releases/tag/v${release.version}`}
                  target="_blank"
                  rel="noopener noreferrer"
                >
                  {release.version}
                </a>
              </h2>
              <span className="release-date">
                {release.date}
                {index === 0 && ' · Latest release'}
                {release.version === '0.1.0' && ' · First release'}
              </span>
            </div>
            <ul>
              {release.changes.map((entry, idx) => (
                <li key={idx}>{entry}</li>
              ))}
              {release.timings.map((note) => <li key={note}>{note}</li>)}
            </ul>
            {release.previous && (
              <p>
                Benchmark results for{' '}
                <a href={`${RELEASES_URL}/download/${release.previous}/benchmark-results.json`}>
                  {release.previous}
                </a>{' '}
                and{' '}
                <a href={`${RELEASES_URL}/download/v${release.version}/benchmark-results.json`}>
                  v{release.version}
                </a>
              </p>
            )}
          </section>
        ))}
      </div>

      <p className="docs-note">
        Download binaries and checksums for every version on{' '}
        <a href={RELEASES_URL} target="_blank" rel="noopener noreferrer">
          GitHub Releases
        </a>
        .
      </p>

      <RelatedLinks
        links={[
          { href: '/install/', label: 'Download the latest release' },
          { href: '/benchmarks/', label: 'See benchmark results across versions' },
        ]}
      />
    </article>
  );
}
