import type { Metadata } from 'next';
import { FaqAccordion, RelatedLinks } from '@/components/site/SitePrimitives';
import { FAQ_CATEGORIES } from '@/lib/site/data';

export const metadata: Metadata = {
  title: 'FAQ',
  description:
    'Common questions about enquadre: speed, architecture, privacy, update checks, Wayland, SmartScreen, OCR, and Auto PII.',
};

export default function FaqPage() {
  return (
    <article className="article">
      <header className="docs-header">
        <h1>FAQ</h1>
        <p className="tagline">Common questions about enquadre</p>
      </header>

      <FaqAccordion categories={FAQ_CATEGORIES} />

      <RelatedLinks
        links={[
          { href: '/install/', label: 'Install enquadre on Windows, macOS, or Linux' },
          { href: '/benchmarks/', label: 'Inspect benchmark methodology and numbers' },
          { href: '/docs/', label: 'Browse the full documentation', useAnchor: true },
        ]}
      />
    </article>
  );
}
