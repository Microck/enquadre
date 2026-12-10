import './site.css';
import { PLATFORM_HEADLINE_STATS } from '@/lib/site/data';
import { Inter } from 'next/font/google';
import type { Metadata, Viewport } from 'next';
import type { ReactNode } from 'react';
import { SkulletProvider } from 'skullet/react';
import { SiteShell } from '@/components/site/SiteShell';

export const viewport: Viewport = {
  themeColor: '#131315',
  colorScheme: 'dark',
};

const inter = Inter({
  subsets: ['latin'],
  variable: '--font-inter',
  display: 'optional',
});

export const metadata: Metadata = {
  metadataBase: new URL('https://enquadre.micr.dev'),
  title: {
    default: 'enquadre: fast, bloat-free screenshot tool for Windows, macOS, and Linux',
    template: '%s | enquadre',
  },
  description:
    `Enquadre is a free, offline screenshot tool for Windows, macOS, and Linux. It opens in ${PLATFORM_HEADLINE_STATS.windows.capture}, idles at ${PLATFORM_HEADLINE_STATS.windows.idle} on Windows, and stays simple without cloud suites or bloat.`,
  openGraph: {
    type: 'website',
    siteName: 'enquadre',
    title: 'enquadre: fast, bloat-free screenshot tool for Windows, macOS, and Linux',
    description:
      `Capture, annotate, and copy screenshots without a 500 MB suite. Enquadre opens in ${PLATFORM_HEADLINE_STATS.windows.capture}, idles at ${PLATFORM_HEADLINE_STATS.windows.idle} on Windows, and runs natively on macOS and Linux.`,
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
      `Capture, annotate, and copy screenshots without a 500 MB suite. Enquadre opens in ${PLATFORM_HEADLINE_STATS.windows.capture}, idles at ${PLATFORM_HEADLINE_STATS.windows.idle} on Windows, and runs natively on macOS and Linux.`,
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
        <SkulletProvider
          mode="dark"
          reveal="sweep"
          theme={{
            dark: {
              base: 'rgba(255, 255, 255, 0.075)',
              highlight: 'rgba(224, 122, 149, 0.14)',
            },
            radius: '4px',
            animation: 'shimmer',
            speed: 'fast',
          }}
        >
          <SiteShell>{children}</SiteShell>
        </SkulletProvider>
      </body>
    </html>
  );
}
