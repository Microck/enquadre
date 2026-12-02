import type { Metadata } from 'next';
import { REPO_URL } from '@/lib/site/data';

export const metadata: Metadata = {
  title: 'Colophon',
  description: 'How enquadre and enquadre.micr.dev are built, licensed, and credited.',
};

const ROWS: { label: string; value: string; href?: string }[] = [
  { label: 'Application', value: 'Rust + GPUI', href: 'https://www.gpui.rs' },
  { label: 'Tray & capture', value: 'Win32, AppKit, X11, Wayland' },
  { label: 'Website', value: 'Next.js static export', href: 'https://nextjs.org' },
  { label: 'Documentation', value: 'Fumadocs', href: '/docs/' },
  { label: 'Typefaces', value: 'Inter & JetBrains Mono', href: 'https://rsms.me/inter' },
  { label: 'Icons', value: 'Hugeicons Free (MIT) & Lucide', href: 'https://hugeicons.com' },
  { label: 'Editor layout', value: 'Inspired by edit.here (MIT)', href: 'https://github.com/opencoredev/edit.here' },
  { label: 'License', value: 'AGPLv3', href: `${REPO_URL}/blob/main/LICENSE` },
];

export default function ColophonPage() {
  return (
    <article className="article">
      <header className="docs-header">
        <h1>Colophon</h1>
        <p className="tagline">Tools, credits, and licensing behind enquadre</p>
      </header>

      <p>
        Enquadre is a single Rust crate built by{' '}
        <a href="https://github.com/Microck" target="_blank" rel="noopener noreferrer">
          Microck
        </a>
        . The tray stays in plain native OS code so idle memory stays low, while the annotation
        editor and settings window run as short-lived GPUI processes that exit when closed.
      </p>

      <div className="colophon-table">
        {ROWS.map((row) => (
          <div key={row.label} className="colophon-row">
            <span className="colophon-label">{row.label}</span>
            <span className="colophon-value">
              {row.href ? (
                row.href.startsWith('/') ? (
                  <a href={row.href}>{row.value}</a>
                ) : (
                  <a href={row.href} target="_blank" rel="noopener noreferrer">
                    {row.value}
                  </a>
                )
              ) : (
                row.value
              )}
            </span>
          </div>
        ))}
      </div>
    </article>
  );
}
