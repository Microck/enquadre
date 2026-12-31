import benchmarkResults from './benchmark-results.json';
import latestRelease from './latest-release.json';

// The downloadable release. Benchmark claims use BENCHMARK_SOURCE.version, which can be older.
export const VERSION = latestRelease.version;
export const BENCHMARK_SOURCE = benchmarkResults;

export type PlatformKey = 'windows' | 'macos' | 'linux';

export interface PlatformHeadlineStat {
  id: PlatformKey;
  label: string;
  capture: string | null;
  idle: string;
  tagline: string;
}

type CaptureRun = { first_ms: number; warm_ms: number };
const windows = benchmarkResults.platforms.windows as typeof benchmarkResults.platforms.windows & {
  capture_protocol?: string;
  capture_runs?: Record<string, CaptureRun[]>;
};

export const VERIFIED_WINDOWS_TIMING = windows.capture_protocol === 'marker-v1';
export const WINDOWS_TIMING_NOTE = VERIFIED_WINDOWS_TIMING
  ? 'Capture and first press show the median across three Windows VMs, with the lowest and highest runs below.'
  : `The Windows capture times for v${BENCHMARK_SOURCE.version} are unverified. The old timer could stop before the screenshot appeared.`;

const tenths = new Intl.NumberFormat('en-US', { minimumFractionDigits: 1, maximumFractionDigits: 1 });

function windowsRange(tool: string, key: keyof CaptureRun) {
  if (!VERIFIED_WINDOWS_TIMING) return;
  const runs = windows.capture_runs?.[tool];
  if (runs?.length !== 3) throw new Error(`Incomplete Windows runs for ${tool}`);
  const times = runs.map((run) => run[key]);
  return `${tenths.format(Math.min(...times))} to ${tenths.format(Math.max(...times))} ms`;
}

export const PLATFORM_HEADLINE_STATS = Object.fromEntries(
  (['windows', 'macos', 'linux'] as const).map((id) => {
    const label = { windows: 'Windows', macos: 'macOS', linux: 'Linux' }[id];
    const metrics = benchmarkResults.platforms[id].metrics;
    const capture = id === 'windows' && !VERIFIED_WINDOWS_TIMING
      ? null : `${tenths.format(metrics.warm_ms)} ms`;
    const idle = `${metrics.idle_mib.toFixed(1)} MiB`;
    const range = id === 'windows' && windowsRange('enquadre', 'warm_ms');
    const tagline = capture
      ? `Enquadre measured ${capture} on repeat captures${range ? ` (range ${range})` : ''} and used ${idle} at idle on ${label}.`
      : `Enquadre uses ${idle} of memory while idle on Windows.`;
    return [id, { id, label, capture, idle, tagline }];
  }),
) as Record<PlatformKey, PlatformHeadlineStat>;

// The site owns presentation only. Versions and numbers come from the same
// release evidence for every tool, including reused competitor results.
function measuredRows<T extends { tool: string; logo: string }>(rows: T[], platform: PlatformKey) {
  const results = benchmarkResults.platforms[platform];
  const competitors: Record<string, Record<string, number>> = results.competitors;
  const versions: Record<string, string> = results.competitor_versions;
  const keys = new Set(rows.map((row) => row.tool));
  if (keys.size !== rows.length || keys.size !== Object.keys(competitors).length + 1 || !keys.has('enquadre')) {
    throw new Error(`Qualified ${platform} roster differs from the website`);
  }
  return rows.map((row) => {
    const isEnquadre = row.tool === 'enquadre';
    const metrics = isEnquadre ? results.metrics : competitors[row.tool];
    const version = isEnquadre ? BENCHMARK_SOURCE.version : versions[row.tool];
    if (!metrics || !version) throw new Error(`Missing qualified result for ${platform}/${row.tool}`);
    return {
      ...row, tool: row.tool === 'ShareX 21' ? 'ShareX' : row.tool, isEnquadre, version,
      ...measurementFields(metrics, platform),
      captureRange: platform === 'windows' ? windowsRange(row.tool, 'warm_ms') : undefined,
      firstPressRange: platform === 'windows' ? windowsRange(row.tool, 'first_ms') : undefined,
    };
  });
}

function measurementFields(metrics: Record<string, number>, platform: PlatformKey) {
  const value = (key: string) => metrics[key] ?? null;
  const label = (key: string, unit: string) => metrics[key] == null ? '-' : `${tenths.format(metrics[key])} ${unit}`;
  const diskDivisor = platform === 'windows' ? 1024 ** 2 : 1_000_000;
  return {
    captureMs: metrics.warm_ms, captureLabel: label('warm_ms', 'ms'),
    firstPressMs: metrics.first_ms, firstPressLabel: label('first_ms', 'ms'),
    idleMb: value('idle_mib'), idleLabel: label('idle_mib', 'MiB'),
    firstEditorMs: value('first_editor_ms'),
    editorOpenMs: value('editor_ms'), editorOpenLabel: label('editor_ms', 'ms'),
    editingMb: value('editing_mib'), editingLabel: label('editing_mib', 'MiB'),
    afterCloseMb: value('after_close_mib'), afterCloseLabel: label('after_close_mib', 'MiB'),
    downloadMb: metrics.download_bytes / 1_000_000,
    downloadLabel: `${(metrics.download_bytes / 1_000_000).toFixed(2)} MB`,
    diskMb: metrics.installed_bytes / diskDivisor,
    diskLabel: `${(metrics.installed_bytes / diskDivisor).toFixed(2)} ${platform === 'windows' ? 'MiB' : 'MB'}`,
  };
}

export function detectVisitorPlatform(): PlatformKey {
  if (typeof navigator === 'undefined') return 'windows';
  const nav = navigator as Navigator & { userAgentData?: { platform?: string } };
  const raw = `${nav.userAgentData?.platform ?? ''} ${navigator.platform ?? ''} ${navigator.userAgent ?? ''}`.toLowerCase();
  if (raw.includes('mac') || raw.includes('darwin')) return 'macos';
  if (raw.includes('linux') && !raw.includes('android')) return 'linux';
  return 'windows';
}
export const REPO_URL = 'https://github.com/Microck/enquadre';
export const RELEASES_URL = `${REPO_URL}/releases`;
export const LATEST_RELEASE_URL = `${REPO_URL}/releases/latest`;
export const RELEASE_TAG_URL = `${REPO_URL}/releases/tag/v${VERSION}`;

export function releaseAssetUrl(filename: string): string {
  return `${REPO_URL}/releases/download/v${VERSION}/${filename}`;
}

export interface TocItem {
  id: string;
  label: string;
}

export interface NavItem {
  href: string;
  label: string;
  external?: boolean;
  badge?: string;
  toc?: TocItem[];
}

export const PRIMARY_NAV: NavItem[] = [
  { href: '/', label: 'Overview' },
  {
    href: '/install/',
    label: 'Install',
    toc: [
      { id: 'downloads', label: 'Downloads' },
      { id: 'windows', label: 'Windows' },
      { id: 'macos', label: 'macOS' },
      { id: 'linux', label: 'Linux' },
      { id: 'package-managers', label: 'Package managers' },
      { id: 'first-launch', label: 'First launch' },
      { id: 'build-from-source', label: 'Build from source' },
    ],
  },
  {
    href: '/features/',
    label: 'Features',
    toc: [
      { id: 'capture', label: 'Capture' },
      { id: 'editor', label: 'Annotation editor' },
      { id: 'workflow', label: 'OCR, PII, and hooks' },
      { id: 'shortcuts', label: 'Shortcuts and config' },
    ],
  },
  {
    href: '/benchmarks/',
    label: 'Benchmarks',
    toc: [
      { id: 'race', label: 'Speed race' },
      { id: 'tables', label: 'Full measurements' },
      { id: 'methodology', label: 'Methodology' },
    ],
  },
];

export const RESOURCE_NAV: NavItem[] = [
  { href: '/docs/', label: 'Documentation' },
  { href: '/changelog/', label: 'Changelog' },
  {
    href: '/faq/',
    label: 'FAQ',
    toc: [
      { id: 'basics', label: 'Basics' },
      { id: 'performance', label: 'Performance' },
      { id: 'privacy', label: 'Privacy and updates' },
      { id: 'platforms', label: 'Platforms' },
    ],
  },
  { href: '/colophon/', label: 'Colophon' },
];

export interface DownloadPackage {
  label: string;
  file: string;
  note?: string;
}

export interface PlatformDownload {
  id: 'windows' | 'macos' | 'linux';
  name: string;
  requirement: string;
  shortcut: string;
  packages: DownloadPackage[];
}

export const PLATFORM_DOWNLOADS: PlatformDownload[] = [
  {
    id: 'windows',
    name: 'Windows',
    requirement: 'Windows 10 and 11 (x64, Arm64)',
    shortcut: 'Ctrl+PrtSc',
    packages: [
      { label: 'x64 installer (.exe)', file: `enquadre-${VERSION}-windows-x64-Setup.exe`, note: '1.9 MB' },
      { label: 'x64 portable (.zip)', file: `enquadre-${VERSION}-windows-x64-portable.zip` },
      { label: 'Arm64 installer (.exe)', file: `enquadre-${VERSION}-windows-arm64-Setup.exe` },
      { label: 'Arm64 portable (.zip)', file: `enquadre-${VERSION}-windows-arm64-portable.zip` },
    ],
  },
  {
    id: 'macos',
    name: 'macOS',
    requirement: 'macOS 12 or later (signed and notarized)',
    shortcut: 'Cmd+Shift+1',
    packages: [
      { label: 'Apple silicon (.dmg)', file: `enquadre-${VERSION}-macos-arm64.dmg`, note: '2.0 MB' },
      { label: 'Intel (.dmg)', file: `enquadre-${VERSION}-macos-x64.dmg` },
    ],
  },
  {
    id: 'linux',
    name: 'Linux',
    requirement: 'glibc 2.39+ (amd64, arm64)',
    shortcut: 'Ctrl+Shift+F9 (X11)',
    packages: [
      { label: 'amd64 AppImage', file: `enquadre-${VERSION}-linux-amd64.AppImage` },
      { label: 'amd64 Flatpak', file: `enquadre-${VERSION}-linux-amd64.flatpak` },
      { label: 'amd64 tarball (.tar.xz)', file: `enquadre-${VERSION}-linux-amd64.tar.xz`, note: '3.7 MB' },
      { label: 'arm64 AppImage', file: `enquadre-${VERSION}-linux-arm64.AppImage` },
      { label: 'arm64 Flatpak', file: `enquadre-${VERSION}-linux-arm64.flatpak` },
      { label: 'arm64 tarball (.tar.xz)', file: `enquadre-${VERSION}-linux-arm64.tar.xz` },
    ],
  },
];

export interface WindowsBenchRow {
  tool: string;
  version: string;
  logo: string;
  isEnquadre?: boolean;
  featured?: boolean;
  captureRange?: string;
  firstPressRange?: string;
  captureMs: number;
  captureLabel: string;
  firstPressMs: number;
  firstPressLabel: string;
  idleMb: number;
  idleLabel: string;
  editorOpenMs: number | null;
  editorOpenLabel: string;
  editingMb: number;
  editingLabel: string;
  afterCloseMb: number | null;
  afterCloseLabel: string;
  downloadMb: number | null;
  downloadLabel: string;
  diskMb: number;
  diskLabel: string;
}

export const WINDOWS_BENCH: WindowsBenchRow[] = measuredRows([
  { tool: 'enquadre', logo: '/enquadre-icon.png', featured: true },
  { tool: 'Snipaste', logo: '/logos/snipaste.png', featured: true },
  { tool: 'Snow Shot', logo: '/logos/snowshot.png' },
  ...('Snagit' in windows.competitors ? [{ tool: 'Snagit', logo: '/logos/snagit.svg' }] : []),
  { tool: 'Flameshot', logo: '/logos/flameshot.svg', featured: true },
  { tool: 'PixPin', logo: '/logos/pixpin.png' },
  { tool: 'Lightshot', logo: '/logos/lightshot.png', featured: true },
  { tool: 'XerahS', logo: '/logos/xerahs.png' },
  { tool: 'Greenshot', logo: '/logos/greenshot.svg', featured: true },
  { tool: 'ShareX', logo: '/logos/sharex.png', featured: true },
  { tool: 'ShareX 21', logo: '/logos/sharex.png' },
  { tool: 'ksnip', logo: '/logos/ksnip.svg', featured: true },
  { tool: 'PicPick', logo: '/logos/picpick.png' },
], 'windows');

export interface UnixEditorMetrics {
  firstEditorMs: number | null;
  editorOpenMs: number | null;
  editingMb: number;
  afterCloseMb: number | null;
}

export interface MacBenchRow extends UnixEditorMetrics {
  tool: string;
  version: string;
  logo: string;
  isEnquadre?: boolean;
  captureMs: number;
  captureLabel: string;
  firstPressMs: number;
  firstPressLabel: string;
  idleMb: number;
  idleLabel: string;
  downloadMb: number;
  downloadLabel: string;
  diskMb: number;
  diskLabel: string;
  priceUsd: number;
  priceLabel: string;
}

export const MAC_BENCH: MacBenchRow[] = measuredRows([
  { tool: 'enquadre', logo: '/enquadre-icon.png', priceUsd: 0, priceLabel: 'Free' },
  { tool: 'CleanShot X', logo: '/logos/cleanshot.png', priceUsd: 35, priceLabel: '$35' },
  { tool: 'Shottr', logo: '/logos/shottr.png', priceUsd: 12, priceLabel: '$12' },
], 'macos');

export interface LinuxBenchRow extends UnixEditorMetrics {
  tool: string;
  version: string;
  logo: string;
  isEnquadre?: boolean;
  captureMs: number;
  captureLabel: string;
  firstPressMs: number;
  firstPressLabel: string;
  idleMb: number | null;
  idleLabel: string;
  downloadMb: number;
  downloadLabel: string;
  diskMb: number;
  diskLabel: string;
}

export const LINUX_BENCH: LinuxBenchRow[] = measuredRows([
  { tool: 'enquadre', logo: '/enquadre-icon.png' },
  { tool: 'ksnip', logo: '/logos/ksnip.svg' },
  { tool: 'Flameshot', logo: '/logos/flameshot.svg' },
  { tool: 'Spectacle', logo: '/logos/spectacle.svg' },
  { tool: 'Shutter', logo: '/logos/shutter.png' },
], 'linux');

export interface FaqEntry {
  question: string;
  answer: string[];
}

export interface FaqCategory {
  id: string;
  title: string;
  items: FaqEntry[];
}

export const FAQ_CATEGORIES: FaqCategory[] = [
  {
    id: 'basics',
    title: 'Basics',
    items: [
      {
        question: 'What is enquadre?',
        answer: [
          'A free, offline Rust screenshot tool for Windows, macOS, and Linux with region and window capture, a separate GPUI annotation editor, offline OCR, and local PII auto-redaction.',
        ],
      },
      {
        question: 'Is enquadre free and open source?',
        answer: [
          'Yes, licensed under AGPLv3 with no paid tiers, license nags, or feature locks.',
        ],
      },
      {
        question: 'Will you add screen recording, cloud storage, or an AI suite?',
        answer: [
          'No. Enquadre stays a focused offline screenshot tool with updates aimed at bug fixes, lower latency, smaller binaries, and small daily polish. Optional local utilities like PaddleOCR and Auto PII run only on demand, stay out of the tray process, and never upload captures.',
        ],
      },
    ],
  },
  {
    id: 'performance',
    title: 'Performance',
    items: [
      {
        question: 'How does enquadre idle at 1.4 MiB on Windows?',
        answer: [
          'The tray runs in plain native OS code with no UI framework loaded, and the GPUI editor runs in a separate process that releases the screenshot when closed. Optional OCR and PII helpers run only during a scan and exit immediately afterward, adding zero idle memory.',
        ],
      },
      {
        question: 'How were the benchmarks measured?',
        answer: [
          'Each tool runs alone. After three minutes idle and one minute of memory sampling, the observer records the first press and the median of 20 repeat presses. Routine checks reuse the competitor measurements from the same setup.',
          WINDOWS_TIMING_NOTE,
        ],
      },
      {
        question: 'What does a release have to beat?',
        answer: [
          'Enquadre must beat the best eligible competitor in every measured category. Ties and incomplete runs block release.',
        ],
      },
    ],
  },
  {
    id: 'privacy',
    title: 'Privacy and updates',
    items: [
      {
        question: 'Does enquadre send telemetry or upload captures?',
        answer: [
          'No. Enquadre runs offline by default with no account, analytics, or built-in uploads. Optional PaddleOCR and PII model downloads happen only when you opt in, and all recognition and auto-redaction run locally on your machine.',
        ],
      },
      {
        question: 'How do update checks work?',
        answer: [
          'Direct installs check enquadre.micr.dev automatically once a day and install a signed update only when you choose to; package-manager installs skip checks completely.',
        ],
      },
      {
        question: 'How do I upload screenshots to my own host?',
        answer: [
          'Add an after command in Settings or settings.txt using {file} as the image path; any http or https URL printed to stdout copies to your clipboard.',
        ],
      },
    ],
  },
  {
    id: 'platforms',
    title: 'Platforms',
    items: [
      {
        question: 'Why is Ctrl+PrtSc the default on Windows instead of Print Screen?',
        answer: [
          'Windows 11 reserves bare Print Screen for Snipping Tool. Turn that off in Settings > Accessibility > Keyboard if you want to bind bare Print Screen in Enquadre.',
        ],
      },
      {
        question: 'Why does Windows SmartScreen warn on first launch?',
        answer: [
          'The Windows executable has no paid Authenticode signature. Verify downloads with SHA256SUMS.txt or build from source with Cargo.',
        ],
      },
      {
        question: 'Does enquadre work on Wayland?',
        answer: [
          'Yes. Bind Enquadre --capture (or --copy / --save) in your desktop keyboard settings; Settings includes a one-click Copy command button.',
        ],
      },
      {
        question: 'How does offline OCR work?',
        answer: [
          'Press Ctrl+Shift+C (Cmd+Shift+C on macOS) in the editor to copy text using system OCR or an optional 32 MB offline PaddleOCR download.',
        ],
      },
      {
        question: 'How does Auto PII redaction work?',
        answer: [
          'Press Ctrl+Shift+R (Cmd+Shift+R on macOS) or click Auto PII in the Redact bar. Basic scan needs no PII download and uses local OCR (built-in on Windows and macOS, or tesseract-ocr on Linux; see the Linux docs for PaddleOCR reuse) with deterministic rules for emails, phone numbers, payment cards, IBANs, Spanish IDs, US SSNs, IP addresses, API keys, URI credentials, and bearer tokens.',
          'An optional 12.7 MB local download adds the pinned newmean-ai/pii-small model (Apache-2.0) and the short-lived enquadre-pii helper (verified by SHA-256 and minisign) to also detect person names, street addresses, account handles, dates of birth, QR codes, and 1D barcodes offline. Auto-redacted boxes default to solid black, stay editable, and undo in one Ctrl+Z. Auto PII is unavailable in the Flatpak sandbox; use the AppImage or tarball on Linux.',
        ],
      },
    ],
  },
];
