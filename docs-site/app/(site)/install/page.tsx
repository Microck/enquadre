import Link from 'next/link';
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

      <p>
        Download the build for your system below or browse{' '}
        <a href={LATEST_RELEASE_URL} target="_blank" rel="noopener noreferrer">
          GitHub Releases
        </a>
        . Every release includes{' '}
        <a href={releaseAssetUrl('SHA256SUMS.txt')} target="_blank" rel="noopener noreferrer">
          SHA256SUMS.txt
        </a>{' '}
        so you can verify file hashes before running the package.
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
        <p>
          Run the installer for a per-user install under <code>%LOCALAPPDATA%\Programs\Enquadre</code>{' '}
          with Start menu and uninstall entries and no admin rights required, or extract the
          portable zip to any folder and run <code>Enquadre.exe</code>. Both copies store settings
          in <code>%LOCALAPPDATA%\Enquadre</code>.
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

        <p className="docs-note">
          The Windows executable has no paid code signature, so SmartScreen may ask you to confirm
          the first launch. The default shortcut is <code>Ctrl+PrtSc</code> because Windows 11
          assigns bare Print Screen to Snipping Tool. To bind Print Screen alone, turn off{' '}
          <strong>Use the Print screen key to open screen capture</strong> under{' '}
          <strong>Settings &gt; Accessibility &gt; Keyboard</strong>, then assign Print Screen in
          Enquadre Settings.
        </p>
      </section>

      <section id="macos">
        <h2>macOS</h2>
        <p>
          Download the signed and notarized disk image for your Mac, open it, and drag{' '}
          <code>Enquadre.app</code> to Applications. On first launch, click{' '}
          <strong>Allow...</strong> in the welcome window to grant Screen Recording permission so
          captures include open windows rather than only the wallpaper.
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
        <p>
          Linux packages target glibc 2.39 or later (matching Ubuntu 24.04) on amd64 and arm64.
          Choose an AppImage, a user Flatpak bundle, or a portable <code>.tar.xz</code> archive.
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

        <p className="docs-note">
          The tray requires a StatusNotifierItem host such as KDE, XFCE, Cinnamon, or GNOME with
          the AppIndicator extension. On Wayland, bind <code>Enquadre --capture</code> in your
          desktop keyboard settings (the welcome window copies the exact command for your install).
          See the <a href="/docs/linux/">Linux documentation</a> for Flatpak folder overrides and
          Tesseract OCR setup.
        </p>
      </section>

      <section id="package-managers">
        <h2>Package managers</h2>
        <p>
          Every GitHub release attaches a ready-to-use Scoop manifest (<code>enquadre.json</code>)
          for Windows and a Homebrew cask (<code>enquadre.rb</code>) for macOS alongside the
          release archives. Both templates live in{' '}
          <a href={`${REPO_URL}/tree/main/packaging`} target="_blank" rel="noopener noreferrer">
            packaging/
          </a>
          , and the generated manifests for v{VERSION} are attached to{' '}
          <a href={RELEASE_TAG_URL} target="_blank" rel="noopener noreferrer">
            release v{VERSION}
          </a>
          .
        </p>
        <p className="docs-note">
          Package-manager installs skip automatic update notifications and defer updates to your
          package manager.
        </p>
      </section>

      <section id="first-launch">
        <h2>First launch</h2>
        <p>
          The first run opens a compact welcome window where every change saves immediately. Click
          the shortcut key caps to bind a different combination, and leave{' '}
          <strong>Start at login</strong> turned on if you want enquadre ready in your tray after a
          restart.
        </p>
      </section>

      <section id="build-from-source">
        <h2>Build from source</h2>
        <p>
          Enquadre is a single Rust crate. Install Rust with <code>rustup</code> and compile a
          release binary locally:
        </p>
        <CopyCommand
          command={`git clone ${REPO_URL}.git
cd enquadre
cargo build --release --locked`}
          label="Copy build commands"
        />
        <p className="docs-note">
          Use <code>--profile dist</code> to reproduce the size-optimized release binaries. Full
          platform prerequisites (MSVC, Xcode tools, and Linux GPUI libraries) are documented in
          the <a href="/docs/building/">build guide</a>.
        </p>
      </section>

      <RelatedLinks
        links={[
          { href: '/features/', label: 'Explore capture, annotation, OCR, and hooks' },
          { href: '/benchmarks/', label: 'Compare latency, idle RAM, and download size' },
          { href: '/docs/install/', label: 'Open detailed install docs', useAnchor: true },
        ]}
      />
    </article>
  );
}
