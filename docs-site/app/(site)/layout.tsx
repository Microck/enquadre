import './site.css';
import { Inter } from 'next/font/google';
import type { Metadata, Viewport } from 'next';
import type { ReactNode } from 'react';
import { SiteShell } from '@/components/site/SiteShell';

export const viewport: Viewport = {
  themeColor: '#131315',
  colorScheme: 'dark',
};

const inter = Inter({
  subsets: ['latin'],
  variable: '--font-inter',
  display: 'swap',
});

export const metadata: Metadata = {
  metadataBase: new URL('https://enquadre.micr.dev'),
  title: {
    default: 'enquadre: fast, bloat-free screenshot tool for Windows, macOS, and Linux',
    template: '%s | enquadre',
  },
  description:
    'Enquadre is a free, offline screenshot tool for Windows, macOS, and Linux. It opens in 64.8 ms, idles at 1.2 MiB on Windows, and stays simple without cloud suites or bloat.',
  openGraph: {
    type: 'website',
    siteName: 'enquadre',
    title: 'enquadre: fast, bloat-free screenshot tool for Windows, macOS, and Linux',
    description:
      'Capture, annotate, and copy screenshots without a 500 MB suite. Enquadre opens in 64.8 ms, idles at 1.2 MiB on Windows, and runs natively on macOS and Linux.',
    images: [
      {
        url: '/opengraph-image.png',
        width: 1200,
        height: 630,
        alt: 'The enquadre capture screen showing a selected region, its pixel size badge above and the Copy, Save and Edit bar below.',
      },
    ],
  },
  twitter: {
    card: 'summary_large_image',
    title: 'enquadre: fast, bloat-free screenshot tool for Windows, macOS, and Linux',
    description:
      'Capture, annotate, and copy screenshots without a 500 MB suite. Enquadre opens in 64.8 ms, idles at 1.2 MiB on Windows, and runs natively on macOS and Linux.',
    images: ['/opengraph-image.png'],
  },
  icons: {
    icon: '/enquadre-icon.png',
    apple: '/enquadre-icon.png',
  },
};

export default function SiteLayout({ children }: { children: ReactNode }) {
  return (
    <html lang="en" className={inter.variable}>
      <body>
        <SiteShell>{children}</SiteShell>
      </body>
    </html>
  );
}
