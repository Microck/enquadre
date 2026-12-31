import type { Metadata } from 'next';
import { CopyCommand, RelatedLinks } from '@/components/site/SitePrimitives';
import {
  LATEST_RELEASE_URL,
  PLATFORM_DOWNLOADS,
  RELEASE_TAG_URL,
  REPO_URL,
  VERSION,
  releaseAssetUrl,
} from '@/lib/site/data';

export const metadata: Metadata = {
  title: 'Install',
  description:
    'Download native offline builds of enquadre for Windows, macOS, and Linux, or build from source with Cargo.',
};

export default function InstallPage() {
  return (
    <article className="article">
      <header className="docs-header">
        <h1>Install</h1>
        <p className="tagline">
          Native offline packages for Windows, macOS, and Linux (v{VERSION})
        </p>
      </header>

      <p className="docs-note">
        Browse{' '}
        <a href={LATEST_RELEASE_URL} target="_blank" rel="noopener noreferrer">
          GitHub Releases
        </a>{' '}
        or verify checksums with{' '}
        <a href={releaseAssetUrl('SHA256SUMS.txt')} target="_blank" rel="noopener noreferrer">
          SHA256SUMS.txt
        </a>
        .
      </p>

      <section id="downloads">
        <h2>Downloads</h2>
        <div className="table-scroll">
          <table className="docs-reference-table">
            <thead>
              <tr>
                <th scope="col">Platform</th>
                <th scope="col">Requirements</th>
                <th scope="col">Default shortcut</th>
              </tr>
            </thead>
            <tbody>
              {PLATFORM_DOWNLOADS.map((platform) => (
                <tr key={platform.id}>
                  <td>
                    <strong>{platform.name}</strong>
                  </td>
                  <td>{platform.requirement}</td>
                  <td>
                    <code>{platform.shortcut}</code>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </section>

      <section id="windows">
        <h2>Windows</h2>
        <p className="docs-note">
          Per-user installer (no admin rights) or portable zip; both save settings in{' '}
          <code>%LOCALAPPDATA%\Enquadre</code>.
        </p>

        <div className="download-list">
          {PLATFORM_DOWNLOADS[0].packages.map((pkg) => (
            <div key={pkg.file} className="download-row">
              <span className="download-row-main">
                <a href={releaseAssetUrl(pkg.file)}>{pkg.label}</a>
                {pkg.note ? <span className="download-row-note">{pkg.note}</span> : null}
              </span>
              <span className="download-row-file">{pkg.file}</span>
            </div>
          ))}
        </div>

        <ul className="compact-notes">
          <li>
            Unsigned binary, so SmartScreen may prompt once on first run. Free code signing by{' '}
            <a href="https://about.signpath.io/" target="_blank" rel="noopener noreferrer">
              SignPath.io
            </a>
            , with a certificate by{' '}
            <a href="https://signpath.org/" target="_blank" rel="noopener noreferrer">
              SignPath Foundation
            </a>
            , is planned but not active yet. See the{' '}
            <a href="/docs/code-signing/">code signing policy</a>.
          </li>
          <li>
            Uses <code>Ctrl+PrtSc</code> because Windows 11 reserves bare Print Screen for Snipping
            Tool.
          </li>
        </ul>
      </section>

      <section id="macos">
        <h2>macOS</h2>
        <p className="docs-note">
          Signed and notarized disk image; drag <code>Enquadre.app</code> to Applications and grant
          Screen Recording on first capture.
        </p>

        <div className="download-list">
          {PLATFORM_DOWNLOADS[1].packages.map((pkg) => (
            <div key={pkg.file} className="download-row">
              <span className="download-row-main">
                <a href={releaseAssetUrl(pkg.file)}>{pkg.label}</a>
                {pkg.note ? <span className="download-row-note">{pkg.note}</span> : null}
              </span>
              <span className="download-row-file">{pkg.file}</span>
            </div>
          ))}
        </div>
      </section>

      <section id="linux">
        <h2>Linux</h2>
        <p className="docs-note">
          Targets glibc 2.39+ (Ubuntu 24.04) on amd64 and arm64 via AppImage, Flatpak, or{' '}
          <code>.tar.xz</code>.
        </p>

        <div className="download-list">
          {PLATFORM_DOWNLOADS[2].packages.map((pkg) => (
            <div key={pkg.file} className="download-row">
              <span className="download-row-main">
                <a href={releaseAssetUrl(pkg.file)}>{pkg.label}</a>
                {pkg.note ? <span className="download-row-note">{pkg.note}</span> : null}
              </span>
              <span className="download-row-file">{pkg.file}</span>
            </div>
          ))}
        </div>

        <h3>Flatpak</h3>
        <CopyCommand
          command={`flatpak install --user ./enquadre-${VERSION}-linux-amd64.flatpak
flatpak run dev.micr.enquadre`}
          label="Copy Flatpak install commands"
        />

        <h3>AppImage</h3>
        <CopyCommand
          command={`chmod +x enquadre-${VERSION}-linux-amd64.AppImage
./enquadre-${VERSION}-linux-amd64.AppImage`}
          label="Copy AppImage commands"
        />

        <ul className="compact-notes">
          <li>Tray needs a StatusNotifierItem host (KDE, XFCE, Cinnamon, or GNOME AppIndicator).</li>
          <li>
            On Wayland, bind <code>Enquadre --capture</code> in desktop keyboard settings (see{' '}
            <a href="/docs/linux/">Linux docs</a>).
          </li>
          <li>
            Flatpak runs offline without bundled Tesseract or optional downloads; use the AppImage
            or <code>.tar.xz</code> tarball for Copy text (OCR) and Auto PII.
          </li>
        </ul>
      </section>

      <section id="package-managers">
        <h2>Package managers</h2>
        <p className="docs-note">
          Scoop (<code>enquadre.json</code>) and Homebrew (<code>enquadre.rb</code>) manifests are
          attached to{' '}
          <a href={RELEASE_TAG_URL} target="_blank" rel="noopener noreferrer">
            release v{VERSION}
          </a>{' '}
          and skip built-in update checks.
        </p>
      </section>

      <section id="first-launch">
        <h2>First launch</h2>
        <p className="docs-note">
          The welcome window saves every setting immediately; click the key caps to rebind your
          shortcut or toggle <strong>Start at login</strong>.
        </p>
      </section>

      <section id="build-from-source">
        <h2>Build from source</h2>
        <CopyCommand
          command={`git clone ${REPO_URL}.git
cd enquadre
cargo build --release --locked`}
          label="Copy build commands"
        />
        <p className="docs-note">
          Use <code>--profile dist</code> for release sizing; platform prerequisites are in the{' '}
          <a href="/docs/building/">build guide</a>.
        </p>
      </section>

      <RelatedLinks
        links={[
          { href: '/features/', label: 'Explore capture, annotation, OCR, Auto PII, and hooks' },
          { href: '/benchmarks/', label: 'Compare latency, idle RAM, and download size' },
          { href: '/docs/install/', label: 'Open detailed install docs', useAnchor: true },
        ]}
      />
    </article>
  );
}
