import benchmarkResults from './benchmark-results.json';
import latestRelease from './latest-release.json';

// The downloadable release. Benchmark claims use BENCHMARK_SOURCE.version, which can be older.
export const VERSION = latestRelease.version;
export const BENCHMARK_SOURCE = benchmarkResults;

export type PlatformKey = 'windows' | 'macos' | 'linux';

export interface PlatformHeadlineStat {
  id: PlatformKey;
  label: string;
  capture: string;
  idle: string;
  tagline: string;
}

export const PLATFORM_HEADLINE_STATS = Object.fromEntries(
  (['windows', 'macos', 'linux'] as const).map((id) => {
    const label = { windows: 'Windows', macos: 'macOS', linux: 'Linux' }[id];
    const metrics = benchmarkResults.platforms[id].metrics;
    const capture = `${metrics.warm_ms.toFixed(1)} ms`;
    const idle = `${metrics.idle_mib.toFixed(1)} MiB`;
    return [id, { id, label, capture, idle,
      tagline: `Opens in ${capture} and idles at ${idle} on ${label}, with native offline builds for Windows, macOS and Linux.` }];
  }),
) as Record<PlatformKey, PlatformHeadlineStat>;

// These unchanged competitor rows belong to these published comparison setups.
const PUBLISHED_COMPARISONS = {
  "windows": "34ae9715f14712b11ad276cb63419a2278fc1ced8f99d9b4f4f9132b3c93f44b",
  "macos": "b7955b7f8a4a6d4eea99c73a2ff7a620fc0afbb3bb262c9353832ae8e0d0d230"
} as const;

function measuredRow<T extends { tool: string; version: string; isEnquadre?: boolean }>(row: T, platform: PlatformKey): T {
  const results = benchmarkResults.platforms[platform];
  const refreshCompetitors = platform === 'linux' || results.comparison_id !== PUBLISHED_COMPARISONS[platform];
  const tool = row.tool === 'ShareX' && row.version.startsWith('21.') ? 'ShareX 21' : row.tool;
  const metrics: Record<string, number> | undefined = row.isEnquadre
    ? results.metrics
    : refreshCompetitors
      ? (results.competitors as Record<string, Record<string, number>>)[tool]
      : undefined;
  if (!metrics) {
    if (row.isEnquadre || refreshCompetitors) throw new Error(`Missing qualified result for ${platform}/${tool}`);
    return row;
  }
  return { ...row,
    version: row.isEnquadre ? benchmarkResults.version : (results.competitor_versions as Record<string, string>)[tool],
    ...measurementFields(metrics, platform),
  };
}

function measuredRows<T extends { tool: string; version: string; isEnquadre?: boolean }>(rows: T[], platform: PlatformKey): T[] {
  const keys = rows.filter((row) => !row.isEnquadre).map((row) =>
    row.tool === 'ShareX' && row.version.startsWith('21.') ? 'ShareX 21' : row.tool);
  const expected = Object.keys(benchmarkResults.platforms[platform].competitors);
  if (new Set(keys).size !== expected.length || keys.some((key) => !expected.includes(key))) {
    throw new Error(`Qualified ${platform} roster differs from the website`);
  }
  return rows.map((row) => measuredRow(row, platform));
}

function measurementFields(metrics: Record<string, number>, platform: PlatformKey) {
  const value = (key: string) => metrics[key] ?? null;
  const label = (key: string, unit: string) => metrics[key] == null ? '-' : `${metrics[key].toFixed(1)} ${unit}`;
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
  {
    ...measurementFields(benchmarkResults.platforms.windows.metrics, 'windows'),
    tool: 'enquadre',
    version: benchmarkResults.version,
    logo: '/enquadre-icon.png',
    isEnquadre: true,
    featured: true,
  },
  {
    tool: 'Snipaste',
    version: '2.11',
    logo: '/logos/snipaste.png',
    featured: true,
    captureMs: 60.65,
    captureLabel: '60.7 ms',
    firstPressMs: 82.4,
    firstPressLabel: '82.4 ms',
    idleMb: 21.391,
    idleLabel: '21.4 MiB',
    editorOpenMs: null,
    editorOpenLabel: '-',
    editingMb: 39.1,
    editingLabel: '39.1 MiB',
    afterCloseMb: 23.2,
    afterCloseLabel: '23.2 MiB',
    downloadMb: 19.484393,
    downloadLabel: '19.5 MB',
    diskMb: 46.8598032,
    diskLabel: '46.9 MiB',
  },
  {
    tool: 'Snow Shot',
    version: '1.6',
    logo: '/logos/snowshot.png',
    captureMs: 74.75,
    captureLabel: '74.8 ms',
    firstPressMs: 81.0,
    firstPressLabel: '81.0 ms',
    idleMb: 10.191,
    idleLabel: '10.2 MiB',
    editorOpenMs: null,
    editorOpenLabel: '-',
    editingMb: 40.2,
    editingLabel: '40.2 MiB',
    afterCloseMb: 13.4,
    afterCloseLabel: '13.4 MiB',
    downloadMb: 79.502971,
    downloadLabel: '79.5 MB',
    diskMb: 143.690795898,
    diskLabel: '144 MiB',
  },
  {
    tool: 'Snagit',
    version: '13.1.2',
    logo: '/logos/snagit.svg',
    captureMs: 104.5,
    captureLabel: '104.5 ms',
    firstPressMs: 121.2,
    firstPressLabel: '121.2 ms',
    idleMb: 120.686,
    idleLabel: '120.7 MiB',
    editorOpenMs: 175.45,
    editorOpenLabel: '175.5 ms',
    editingMb: 213.3,
    editingLabel: '213.3 MiB',
    afterCloseMb: 213.2,
    afterCloseLabel: '213.2 MiB',
    downloadMb: 106.232264,
    downloadLabel: '106 MB',
    diskMb: 173.938708305,
    diskLabel: '174 MiB',
  },
  {
    tool: 'Flameshot',
    version: '15.0',
    logo: '/logos/flameshot.svg',
    featured: true,
    captureMs: 112.85,
    captureLabel: '112.9 ms',
    firstPressMs: 157.8,
    firstPressLabel: '157.8 ms',
    idleMb: 12.227,
    idleLabel: '12.2 MiB',
    editorOpenMs: null,
    editorOpenLabel: '-',
    editingMb: 31.9,
    editingLabel: '31.9 MiB',
    afterCloseMb: 15.2,
    afterCloseLabel: '15.2 MiB',
    downloadMb: 55.691917,
    downloadLabel: '55.7 MB',
    diskMb: 95.036533356,
    diskLabel: '95.0 MiB',
  },
  {
    tool: 'PixPin',
    version: '3.6',
    logo: '/logos/pixpin.png',
    captureMs: 115.4,
    captureLabel: '115.4 ms',
    firstPressMs: 136.6,
    firstPressLabel: '136.6 ms',
    idleMb: 17.324,
    idleLabel: '17.3 MiB',
    editorOpenMs: null,
    editorOpenLabel: '-',
    editingMb: 62.6,
    editingLabel: '62.6 MiB',
    afterCloseMb: 30.2,
    afterCloseLabel: '30.2 MiB',
    downloadMb: 80.228559,
    downloadLabel: '80.2 MB',
    diskMb: 150.214404106,
    diskLabel: '150 MiB',
  },
  {
    tool: 'Lightshot',
    version: '5.5',
    logo: '/logos/lightshot.png',
    featured: true,
    captureMs: 142.75,
    captureLabel: '142.8 ms',
    firstPressMs: 396.3,
    firstPressLabel: '396.3 ms',
    idleMb: 2.977,
    idleLabel: '3.0 MiB',
    editorOpenMs: null,
    editorOpenLabel: '-',
    editingMb: 11.3,
    editingLabel: '11.3 MiB',
    afterCloseMb: 3.4,
    afterCloseLabel: '3.4 MiB',
    downloadMb: 2.786328,
    downloadLabel: '2.79 MB',
    diskMb: 4.047225952,
    diskLabel: '4.05 MiB',
  },
  {
    tool: 'XerahS',
    version: '0.35',
    logo: '/logos/xerahs.png',
    captureMs: 177.45,
    captureLabel: '177.5 ms',
    firstPressMs: 864.8,
    firstPressLabel: '864.8 ms',
    idleMb: 4.09,
    idleLabel: '4.1 MiB',
    editorOpenMs: 510.25,
    editorOpenLabel: '510.3 ms',
    editingMb: 154.8,
    editingLabel: '154.8 MiB',
    afterCloseMb: 148.7,
    afterCloseLabel: '148.7 MiB',
    downloadMb: 250.886457,
    downloadLabel: '251 MB',
    diskMb: 542.837845802,
    diskLabel: '543 MiB',
  },
  {
    tool: 'Greenshot',
    version: '1.3',
    logo: '/logos/greenshot.svg',
    featured: true,
    captureMs: 178.4,
    captureLabel: '178.4 ms',
    firstPressMs: 258.1,
    firstPressLabel: '258.1 ms',
    idleMb: 18.453,
    idleLabel: '18.5 MiB',
    editorOpenMs: 162.5,
    editorOpenLabel: '162.5 ms',
    editingMb: 30.8,
    editingLabel: '30.8 MiB',
    afterCloseMb: 29.8,
    afterCloseLabel: '29.8 MiB',
    downloadMb: 4.030256,
    downloadLabel: '4.03 MB',
    diskMb: 9.40680027,
    diskLabel: '9.41 MiB',
  },
  {
    tool: 'ShareX',
    version: '22.5',
    logo: '/logos/sharex.png',
    featured: true,
    captureMs: 195.25,
    captureLabel: '195.3 ms',
    firstPressMs: 772.1,
    firstPressLabel: '772.1 ms',
    idleMb: 44.402,
    idleLabel: '44.4 MiB',
    editorOpenMs: 356.65,
    editorOpenLabel: '356.7 ms',
    editingMb: 143.4,
    editingLabel: '143.4 MiB',
    afterCloseMb: 137.8,
    afterCloseLabel: '137.8 MiB',
    downloadMb: 232.582994,
    downloadLabel: '233 MB',
    diskMb: 516.674422264,
    diskLabel: '517 MiB',
  },
  {
    tool: 'ShareX',
    version: '21.0',
    logo: '/logos/sharex.png',
    captureMs: 246.05,
    captureLabel: '246.1 ms',
    firstPressMs: 530.6,
    firstPressLabel: '530.6 ms',
    idleMb: 28.261,
    idleLabel: '28.3 MiB',
    editorOpenMs: 221.15,
    editorOpenLabel: '221.2 ms',
    editingMb: 124.6,
    editingLabel: '124.6 MiB',
    afterCloseMb: 124.7,
    afterCloseLabel: '124.7 MiB',
    downloadMb: 208.850419,
    downloadLabel: '209 MB',
    diskMb: 516.528268814,
    diskLabel: '517 MiB',
  },
  {
    tool: 'ksnip',
    version: '1.10',
    logo: '/logos/ksnip.svg',
    featured: true,
    captureMs: 285.3,
    captureLabel: '285.3 ms',
    firstPressMs: 266.5,
    firstPressLabel: '266.5 ms',
    idleMb: 24.262,
    idleLabel: '24.3 MiB',
    editorOpenMs: 45.35,
    editorOpenLabel: '45.4 ms',
    editingMb: 58.7,
    editingLabel: '58.7 MiB',
    afterCloseMb: 58.7,
    afterCloseLabel: '58.7 MiB',
    downloadMb: 15.047411,
    downloadLabel: '15.0 MB',
    diskMb: 37.650161743,
    diskLabel: '37.7 MiB',
  },
  {
    tool: 'PicPick',
    version: '7.7',
    logo: '/logos/picpick.png',
    captureMs: 578.8,
    captureLabel: '578.8 ms',
    firstPressMs: 645.0,
    firstPressLabel: '645.0 ms',
    idleMb: 48.363,
    idleLabel: '48.4 MiB',
    editorOpenMs: 314.85,
    editorOpenLabel: '314.9 ms',
    editingMb: 73.0,
    editingLabel: '73.0 MiB',
    afterCloseMb: 73.1,
    afterCloseLabel: '73.1 MiB',
    downloadMb: 92.068827,
    downloadLabel: '92.1 MB',
    diskMb: 189.554307938,
    diskLabel: '190 MiB',
  },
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
  {
    ...measurementFields(benchmarkResults.platforms.macos.metrics, 'macos'),
    tool: 'enquadre',
    version: benchmarkResults.version,
    logo: '/enquadre-icon.png',
    isEnquadre: true,
    priceUsd: 0,
    priceLabel: 'Free',
  },
  {
    tool: 'CleanShot X',
    firstEditorMs: 218.7,
    editorOpenMs: 191.95,
    editingMb: 92.9,
    afterCloseMb: 89.8,
    version: '5.0',
    logo: '/logos/cleanshot.png',
    captureMs: 68.55,
    captureLabel: '68.6 ms',
    firstPressMs: 87.4,
    firstPressLabel: '87.4 ms',
    idleMb: 73.7,
    idleLabel: '73.7 MiB',
    downloadMb: 49.089982,
    downloadLabel: '49.1 MB',
    diskMb: 69.649929,
    diskLabel: '69.6 MB',
    priceUsd: 35,
    priceLabel: '$35',
  },
  {
    tool: 'Shottr',
    firstEditorMs: 221.1,
    editorOpenMs: 89.9,
    editingMb: 73.0,
    afterCloseMb: 71.3,
    version: '1.10',
    logo: '/logos/shottr.png',
    captureMs: 84.3,
    captureLabel: '84.3 ms',
    firstPressMs: 109.0,
    firstPressLabel: '109.0 ms',
    idleMb: 62.8,
    idleLabel: '62.8 MiB',
    downloadMb: 2.587276,
    downloadLabel: '2.59 MB',
    diskMb: 7.266713,
    diskLabel: '7.27 MB',
    priceUsd: 12,
    priceLabel: '$12',
  },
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
  {
    ...measurementFields(benchmarkResults.platforms.linux.metrics, 'linux'),
    tool: 'enquadre',
    version: benchmarkResults.version,
    logo: '/enquadre-icon.png',
    isEnquadre: true,
  },
  {
    ...measurementFields(benchmarkResults.platforms.linux.competitors['ksnip'], 'linux'),
    tool: 'ksnip',
    version: '1.10',
    logo: '/logos/ksnip.svg',
  },
  {
    ...measurementFields(benchmarkResults.platforms.linux.competitors['Flameshot'], 'linux'),
    tool: 'Flameshot',
    version: '12.1',
    logo: '/logos/flameshot.svg',
  },
  {
    ...measurementFields(benchmarkResults.platforms.linux.competitors['Spectacle'], 'linux'),
    tool: 'Spectacle',
    version: '6.3',
    logo: '/logos/spectacle.svg',
  },
  {
    ...measurementFields(benchmarkResults.platforms.linux.competitors['Shutter'], 'linux'),
    tool: 'Shutter',
    version: '0.99',
    logo: '/logos/shutter.png',
  },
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
          'Each tool ran alone on one machine per OS for 21 shortcut presses after 3 minutes idle, stopping the clock when a frame-changing test square froze. All scripts and raw logs live in bench/.',
        ],
      },
      {
        question: 'Which Windows metrics does enquadre lead?',
        answer: [
          `The Windows build tested for ${BENCHMARK_SOURCE.version} passed all eight release benchmark gates against 12 other tools. Only tools with a completed measurement rank in each metric.`,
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
