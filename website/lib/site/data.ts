import benchmarkResults from './benchmark-results.json';

export const VERSION = benchmarkResults.version;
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
      { id: 'workflow', label: 'OCR and automation' },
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

export interface ChangelogRelease {
  version: string;
  date: string;
  label?: string;
  changes: string[];
}

export const CHANGELOG_RELEASES: ChangelogRelease[] = [
  {
    version: '0.1.17',
    date: 'December 10, 2026',
    label: 'Latest release',
    changes: [
      'Windows captures remain available with a click-to-activate prompt when another application prevents automatic focus.',
      'On Linux, screenshots appear sooner in the editor, and window controls now sit in its header.',
      'Windows HDR screenshots now preserve normal brightness instead of appearing overexposed.',
      'On Windows, the capture overlay keeps a hidden window ready and prepares the dimmed frame before taking focus, reducing first-press capture time.',
      'On Windows x64, the editor uses a software renderer and releases its backing bitmap while idle, reducing editing memory and installed size.',
    ],
  },

  {
    version: '0.1.16',
    date: 'December 7, 2026',
    changes: [
      'The Windows editor prepares the selected image before you click Edit, so the screenshot appears sooner.',
      'On Windows Arm64, the editor uses less memory while open and frees the screenshot when you close it.',
      'Fixed copying screenshots from the Linux Wayland editor when capture started from a keyboard shortcut.',
    ],
  },
  {
    version: '0.1.15',
    date: 'December 6, 2026',
    changes: [
      'Added an optional Capture sounds toggle in Settings (off by default) that plays a short shutter click on capture confirmation and a completion chime after copying, saving, or copying text with OCR. Both cues are synthesized on first play, so there are no bundled audio files and no audio runtime overhead while sound is off.',
      'On Linux, the Copied and Saved notifications follow the Notifications setting, which is off by default, as on Windows. Errors still show.',
    ],
  },
  {
    version: '0.1.14',
    date: 'December 5, 2026',
    changes: [
      'On macOS, enquadre now hides its Dock icon by default and lives in the menu bar. Turn on Show Dock icon in Settings or the menu bar menu to keep it in the Dock.',
      'Added an Ask where to save toggle and Save folder option in Settings so you can save screenshots straight to a chosen folder without a file dialog. Use Save as... or Ctrl+Shift+S (Cmd+Shift+S on macOS) in the editor to pick a different folder for a single image.',
      "Anchored the editor's OCR chooser directly under the Copy text (OCR) button and replaced the reset button in Settings with a direct Text recognition selector (Windows native, macOS native, or Tesseract vs. PaddleOCR) with inline PaddleOCR download support.",
    ],
  },
  {
    version: '0.1.13',
    date: 'December 5, 2026',
    changes: [
      'Fixed rebinding the capture shortcut to shifted digit combinations (such as Cmd+Shift+1 or Ctrl+Shift+1) in Settings across keyboard layouts on Windows, macOS and Linux.',
      'Added an opt-in --debug (or --debug=<path>) launch flag that writes a JSONL timing trace of captures, slow frames, editor opens, exports and OCR for diagnosing lag. Without the flag, debug logging stays off with no background thread or files.',
    ],
  },
  {
    version: '0.1.12',
    date: 'December 5, 2026',
    changes: [
      'Editors open faster on macOS and Linux by preparing their windows while you select a region.',
      'Linux editing uses less memory with a native software renderer; closing the editor keeps the tray and shortcut available.',
      'macOS editing uses less graphics memory and prepares its editor controls before showing the window.',
      'Right-click cancels a capture on Windows, macOS, X11 and Wayland.',
      'Copy and Save from a standalone macOS or Linux editor now run the configured after-capture command.',
    ],
  },
  {
    version: '0.1.11',
    date: 'December 4, 2026',
    changes: [
      'Fixed sideways or stretched capture overlays on rotated Hyprland displays.',
      'Wayland now redraws the capture overlay at most once per display frame, making the magnifier follow the pointer smoothly.',
      'The editor uses Ioskeley Mono for measurements, shortcuts, and other monospaced text.',
      'Update checks use enquadre.micr.dev and avoid GitHub API rate limits on shared networks.',
      'Enquadre is now licensed under AGPLv3.',
    ],
  },
  {
    version: '0.1.10',
    date: 'December 1, 2026',
    changes: [
      'On macOS, enquadre no longer asks for permission to control other apps when showing notifications, routing them directly through Notification Center.',
      'On macOS, enquadre no longer touches screen capture at launch, so the Screen Recording prompt appears only when you take your first screenshot.',
    ],
  },
  {
    version: '0.1.9',
    date: 'December 1, 2026',
    changes: [
      'On Windows, the capture screen freezes faster (64.8 ms median) and the editor opens faster (29.8 ms) with lower editing memory (28.3 MiB).',
      'Smaller installs across every platform: 1.9 MB x64 Windows installer (4.0 MiB installed), 2.0 MB macOS disk image (3.9 MB installed), and 4.0 MB Linux tarball (12.4 MB installed).',
    ],
  },
  {
    version: '0.1.8',
    date: 'December 1, 2026',
    changes: [
      'Smaller downloads across platforms. The macOS disk image dropped from 4.4 MB to 2.4 MB, and the Linux archive moved to .tar.xz.',
    ],
  },
  {
    version: '0.1.7',
    date: 'November 30, 2026',
    changes: [
      'On macOS, the capture screen now appears reliably when enquadre was started hidden at login instead of opening out of sight.',
      'On Linux (X11), enquadre no longer retains a copy of the whole screen after each capture, keeping memory around 12 MB after closing the editor instead of growing with each capture.',
      'Fixed a crash on Linux when closing the editor window.',
    ],
  },
  {
    version: '0.1.6',
    date: 'November 30, 2026',
    changes: [
      'The settings window now uses a compact two-column layout instead of one tall scrolling column.',
      'On macOS, enquadre includes a Dock icon that matches the Windows tray icon: click to capture, or right-click for the tray menu.',
      'The macOS disk image opens in a styled window showing where to drag the application.',
    ],
  },
  {
    version: '0.1.5',
    date: 'November 29, 2026',
    changes: [
      'On macOS, the tray prepares the capture screen at launch and shows the selection at final brightness on the first frame, cutting first-press capture time from about 103 ms to 65 to 75 ms on an M5 Mac.',
    ],
  },
  {
    version: '0.1.4',
    date: 'November 29, 2026',
    changes: [
      'Press Ctrl+C (or Cmd+C on macOS) directly on the capture screen to copy the selection even when Save or Edit has focus.',
      'The first time you copy text from a capture, choose either your system OCR engine or download offline PaddleOCR (about 32 MB), changeable later in Settings.',
    ],
  },
  {
    version: '0.1.3',
    date: 'November 29, 2026',
    changes: [
      'The capture screen opens faster on macOS and X11 because the tray draws it directly instead of spawning a separate process.',
      'On macOS, the capture screen takes keyboard focus so Escape closes it, and Include cursor draws the pointer.',
      'The default Linux X11 shortcut changed to Ctrl+Shift+F9 because some desktops such as Cinnamon reserve Super+Shift+S.',
      'Added notify-only update checks against GitHub Releases without auto-downloading or auto-installing.',
      'Tray notifications on Windows now default to off and can be turned back on in Settings.',
      'You can now start a new capture while editor windows remain open.',
    ],
  },
  {
    version: '0.1.2',
    date: 'November 28, 2026',
    changes: [
      'Change the capture shortcut directly inside the settings window without opening a separate dialog.',
      'Paste an image from the clipboard or drop an image file into the editor to add it as a movable, resizable layer.',
      'After a few uses, the editor asks once for a GitHub star, and any answer is final.',
    ],
  },
  {
    version: '0.1.1',
    date: 'November 28, 2026',
    changes: [
      'Smaller release builds on every platform, cutting the Windows installer from 4.3 MB to 2.5 MB.',
      'Added native builds for Windows on Arm (installer and portable zip).',
      'Added a GitHub button in the editor header to open the repository.',
    ],
  },
  {
    version: '0.1.0',
    date: 'November 28, 2026',
    label: 'First release',
    changes: [
      'Region and window capture from a tray shortcut on Windows, macOS, X11, and Wayland, with a pixel magnifier and arrow-key nudging.',
      'Copy, save, or edit from the bar under a selection, or bypass the bar with quick copy and quick save.',
      'Annotation editor with arrows, text, rectangles, highlights, redaction, crop, numbered steps, spotlight, and background frames.',
      'Copy text from captures using system OCR (Windows.Media.Ocr, macOS Vision, or Tesseract on Linux).',
      'Optional after-capture shell command that copies any returned URL to the clipboard.',
      'On-screen delay countdown, plain-text settings file, and first-launch welcome window.',
    ],
  },
];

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
          'A free, offline Rust screenshot tool for Windows, macOS, and Linux with region and window capture, a separate GPUI annotation editor, and offline OCR.',
        ],
      },
      {
        question: 'Is enquadre free and open source?',
        answer: [
          'Yes, licensed under AGPLv3 with no paid tiers, license nags, or feature locks.',
        ],
      },
      {
        question: 'Will you add screen recording, cloud storage, or AI features?',
        answer: [
          'No. Updates stay focused on bug fixes, lower latency, smaller binaries, and small daily polish.',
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
          'The tray runs in plain native OS code with no UI framework loaded, and the GPUI editor runs in a separate process that releases the screenshot when closed.',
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
          `The Windows build tested for ${VERSION} passed all eight release benchmark gates against 12 other tools. Only tools with a completed measurement rank in each metric.`,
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
          'No. Enquadre runs offline by default with no account, analytics, or built-in uploads.',
        ],
      },
      {
        question: 'How do update checks work?',
        answer: [
          'Direct installs check enquadre.micr.dev once a day and only notify you; package-manager installs skip checks completely.',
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
    ],
  },
];
