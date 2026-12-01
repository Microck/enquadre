import type { Metadata } from 'next';
import { RelatedLinks } from '@/components/site/SitePrimitives';
import { CHANGELOG_RELEASES, RELEASES_URL, REPO_URL } from '@/lib/site/data';

export const metadata: Metadata = {
  title: 'Changelog',
  description:
    'Release history for enquadre: bug fixes, latency and size reductions, and small quality-of-life improvements.',
};

export default function ChangelogPage() {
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
        {CHANGELOG_RELEASES.map((release) => (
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
                {release.label ? ` · ${release.label}` : ''}
              </span>
            </div>
            <ul>
              {release.changes.map((entry, idx) => (
                <li key={idx}>{entry}</li>
              ))}
            </ul>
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
