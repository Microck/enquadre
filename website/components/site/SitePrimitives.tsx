'use client';

import Link from 'next/link';
import { useEffect, useState, useRef } from 'react';
import { ArrowDownToLine, ArrowRight, Check, ChevronDown, Copy, X } from 'lucide-react';
import {
  BENCHMARK_SOURCE,
  PLATFORM_HEADLINE_STATS,
  VERSION,
  detectVisitorPlatform,
  type FaqCategory,
  type PlatformKey,
} from '@/lib/site/data';

export function OverviewPlatformHeader() {
  const [platform, setPlatform] = useState<PlatformKey>('windows');

  useEffect(() => {
    setPlatform(detectVisitorPlatform());
  }, []);

  const stat = PLATFORM_HEADLINE_STATS[platform];

  return (
    <>
      <div className="docs-install-stats">
        <Link href="/benchmarks/" className="stat-summary-link">
          {stat.capture && (
            <>
              <span>{stat.capture}</span>
              <span className="stat-muted">capture</span>
              <span className="stat-muted" aria-hidden="true">·</span>
            </>
          )}
          <span>{stat.idle}</span>
          <span className="stat-muted">{`idle (${stat.label}, v${BENCHMARK_SOURCE.version})`}</span>
        </Link>

        <div className="stat-cta-group">
          <Link href="/install/" className="stat-download-link">
            <ArrowDownToLine size={13} aria-hidden="true" />
            <span>Download v{VERSION}</span>
          </Link>
        </div>
      </div>

      <header className="docs-header">
        <h1>A fast screenshot tool without the bloat</h1>
        <p className="tagline">{stat.tagline}</p>
      </header>
    </>
  );
}

export function BrandMark({ size = 18 }: { size?: number }) {
  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      viewBox="0 0 48 48"
      width={size}
      height={size}
      fill="none"
      stroke="currentColor"
      strokeWidth="3.8"
      strokeLinejoin="miter"
      aria-hidden="true"
    >
      <circle cx="21" cy="27" r="18" />
      <path d="M17 4H44V31H17Z" />
      <path d="M17 9.45A18 18 0 0 1 38.55 31H17Z" fill="currentColor" stroke="none" />
    </svg>
  );
}

export function CopyCommand({
  command,
  label = 'Copy command',
}: {
  command: string;
  label?: string;
}) {
  const [copyState, setCopyState] = useState<'idle' | 'copied' | 'failed'>('idle');
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  const scheduleReset = (ms: number) => {
    if (timerRef.current) clearTimeout(timerRef.current);
    timerRef.current = setTimeout(() => setCopyState('idle'), ms);
  };

  const handleCopy = async () => {
    if (typeof navigator === 'undefined' || !navigator.clipboard?.writeText) {
      setCopyState('failed');
      scheduleReset(2600);
      return;
    }

    try {
      await navigator.clipboard.writeText(command);
      setCopyState('copied');
      scheduleReset(1600);
    } catch {
      setCopyState('failed');
      scheduleReset(2600);
    }
  };

  const buttonLabel =
    copyState === 'copied'
      ? 'Copied'
      : copyState === 'failed'
        ? 'Copy failed, select the command to copy manually'
        : label;

  const liveAnnouncement =
    copyState === 'copied'
      ? 'Copied to clipboard'
      : copyState === 'failed'
        ? 'Copy failed. Select the command to copy manually.'
        : '';

  return (
    <div className="docs-code">
      <pre className="code-block">
        <code>{command}</code>
      </pre>
      <button
        type="button"
        className={`docs-copy docs-code-copy${copyState === 'failed' ? ' is-failed' : ''}`}
        onClick={handleCopy}
        aria-label={buttonLabel}
        title={buttonLabel}
      >
        {copyState === 'copied' ? (
          <Check size={14} aria-hidden="true" />
        ) : copyState === 'failed' ? (
          <X size={14} aria-hidden="true" />
        ) : (
          <Copy size={14} aria-hidden="true" />
        )}
        <span className="docs-sr-only" role="status" aria-live="polite">
          {liveAnnouncement}
        </span>
      </button>
    </div>
  );
}

export function FaqAccordion({ categories }: { categories: FaqCategory[] }) {
  const [openKey, setOpenKey] = useState<string | null>('basics-0');

  return (
    <>
      {categories.map((category) => (
        <section key={category.id} id={category.id} className="faq-category">
          <h2>{category.title}</h2>
          <div>
            {category.items.map((item, idx) => {
              const key = `${category.id}-${idx}`;
              const isOpen = openKey === key;
              return (
                <div key={key} className="faq-item">
                  <button
                    type="button"
                    className="faq-question"
                    aria-expanded={isOpen}
                    onClick={() => setOpenKey(isOpen ? null : key)}
                  >
                    <span>{item.question}</span>
                    <ChevronDown
                      size={15}
                      className={`faq-icon${isOpen ? ' open' : ''}`}
                      aria-hidden="true"
                    />
                  </button>
                  <div className={`faq-answer${isOpen ? ' open' : ''}`}>
                    <div className="faq-answer-inner">
                      {item.answer.map((paragraph, pIdx) => (
                        <p key={pIdx}>{paragraph}</p>
                      ))}
                    </div>
                  </div>
                </div>
              );
            })}
          </div>
        </section>
      ))}
    </>
  );
}

export interface RelatedLinkItem {
  href: string;
  label: string;
  useAnchor?: boolean;
}

export function RelatedLinks({ links }: { links: RelatedLinkItem[] }) {
  return (
    <nav className="quickstart-links" aria-label="Related pages">
      <div className="docs-links">
        {links.map((item) =>
          item.useAnchor ? (
            <a key={item.href} href={item.href}>
              <span>{item.label}</span>
              <ArrowRight size={14} aria-hidden="true" />
            </a>
          ) : (
            <Link key={item.href} href={item.href}>
              <span>{item.label}</span>
              <ArrowRight size={14} aria-hidden="true" />
            </Link>
          ),
        )}
      </div>
    </nav>
  );
}
