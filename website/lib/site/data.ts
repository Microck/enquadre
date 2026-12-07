export const VERSION = '0.1.16';

export type PlatformKey = 'windows' | 'macos' | 'linux';

export interface PlatformHeadlineStat {
  id: PlatformKey;
  label: string;
  capture: string;
  idle: string;
  tagline: string;
}

// Verified figures from docs/COPY.md, scoped to each measured build and OS.
export const PLATFORM_HEADLINE_STATS: Record<PlatformKey, PlatformHeadlineStat> = {
  windows: {
    id: 'windows',
    label: 'Windows',
    capture: '67.6 ms',
    idle: '1.445 MiB',
    tagline:
      'Opens in 67.6 ms and idles at 1.445 MiB on Windows, with native offline builds for macOS and Linux.',
  },
  macos: {
    id: 'macos',
    label: 'macOS',
    capture: '45.8 ms',
    idle: '11.4 MiB',
    tagline:
      'Opens in 45.8 ms and idles at 11.4 MiB on macOS, with native offline builds for Windows and Linux.',
  },
  linux: {
    id: 'linux',
    label: 'Linux',
    capture: '47.2 ms',
    idle: '6.7 MiB',
    tagline:
      'Opens in 47.2 ms and idles at 6.7 MiB on Linux, with native offline builds for Windows and macOS.',
  },
};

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

export const WINDOWS_BENCH: WindowsBenchRow[] = [
  {
    tool: 'enquadre',
    version: '0.1.16',
    logo: '/enquadre-icon.png',
    isEnquadre: true,
    featured: true,
    captureMs: 67.6,
    captureLabel: '67.6 ms',
    firstPressMs: 83.1,
    firstPressLabel: '83.1 ms',
    idleMb: 1.445,
    idleLabel: '1.445 MiB',
    editorOpenMs: 24.35,
    editorOpenLabel: '24.35 ms',
    editingMb: 22.1,
    editingLabel: '22.1 MiB',
    afterCloseMb: 9.6,
    afterCloseLabel: '9.6 MiB',
    downloadMb: 1.796875,
    downloadLabel: '1.80 MB',
    diskMb: 3.847474098,
    diskLabel: '3.85 MiB',
  },
  {
    tool: 'ksnip',
    version: '1.10',
    logo: '/logos/ksnip.svg',
    featured: true,
    captureMs: 344.0,
    captureLabel: '344 ms',
    firstPressMs: 430.4,
    firstPressLabel: '430.4 ms',
    idleMb: 10.045,
    idleLabel: '10.045 MiB',
    editorOpenMs: 139.25,
    editorOpenLabel: '139.25 ms',
    editingMb: 205.8,
    editingLabel: '205.8 MiB',
    afterCloseMb: 205.7,
    afterCloseLabel: '205.7 MiB',
    downloadMb: 15.047411,
    downloadLabel: '15.05 MB',
    diskMb: 37.650161743,
    diskLabel: '37.65 MiB',
  },
  {
    tool: 'Snipaste',
    version: '2.11',
    logo: '/logos/snipaste.png',
    featured: true,
    captureMs: 96.55,
    captureLabel: '96.55 ms',
    firstPressMs: 148.0,
    firstPressLabel: '148 ms',
    idleMb: 10.457,
    idleLabel: '10.457 MiB',
    editorOpenMs: null,
    editorOpenLabel: '-',
    editingMb: 87.9,
    editingLabel: '87.9 MiB',
    afterCloseMb: 46.5,
    afterCloseLabel: '46.7 MiB',
    downloadMb: 19.484393,
    downloadLabel: '19.48 MB',
    diskMb: 46.8598032,
    diskLabel: '46.86 MiB',
  },
  {
    tool: 'Flameshot',
    version: '15.0',
    logo: '/logos/flameshot.svg',
    featured: true,
    captureMs: 156.3,
    captureLabel: '156.3 ms',
    firstPressMs: 391.6,
    firstPressLabel: '391.6 ms',
    idleMb: 17.195,
    idleLabel: '17.195 MiB',
    editorOpenMs: null,
    editorOpenLabel: '-',
    editingMb: 70.9,
    editingLabel: '70.9 MiB',
    afterCloseMb: 28.5,
    afterCloseLabel: '28.5 MiB',
    downloadMb: 55.691917,
    downloadLabel: '55.69 MB',
    diskMb: 95.036533356,
    diskLabel: '95.04 MiB',
  },
  {
    tool: 'Snow Shot',
    version: '1.6',
    logo: '/logos/snowshot.png',
    captureMs: 142.05,
    captureLabel: '142.05 ms',
    firstPressMs: 246.2,
    firstPressLabel: '246.2 ms',
    idleMb: 18.4355,
    idleLabel: '18.436 MiB',
    editorOpenMs: null,
    editorOpenLabel: '-',
    editingMb: 97.9,
    editingLabel: '97.9 MiB',
    afterCloseMb: 41.7,
    afterCloseLabel: '41.7 MiB',
    downloadMb: 79.502971,
    downloadLabel: '79.50 MB',
    diskMb: 143.690795898,
    diskLabel: '143.69 MiB',
  },
  {
    tool: 'Lightshot',
    version: '5.5',
    logo: '/logos/lightshot.png',
    featured: true,
    captureMs: 247.6,
    captureLabel: '247.6 ms',
    firstPressMs: 200.6,
    firstPressLabel: '200.6 ms',
    idleMb: 9.9805,
    idleLabel: '9.98 MiB',
    editorOpenMs: null,
    editorOpenLabel: '-',
    editingMb: 31.6,
    editingLabel: '31.6 MiB',
    afterCloseMb: 10.9,
    afterCloseLabel: '10.9 MiB',
    downloadMb: 2.786328,
    downloadLabel: '2.79 MB',
    diskMb: 4.050020218,
    diskLabel: '4.05 MiB',
  },
  {
    tool: 'PixPin',
    version: '3.6',
    logo: '/logos/pixpin.png',
    captureMs: 1107.8,
    captureLabel: '1107.8 ms',
    firstPressMs: 940.9,
    firstPressLabel: '940.9 ms',
    idleMb: 16.02,
    idleLabel: '16.02 MiB',
    editorOpenMs: null,
    editorOpenLabel: '-',
    editingMb: 148.0,
    editingLabel: '148 MiB',
    afterCloseMb: 62.5,
    afterCloseLabel: '62.5 MiB',
    downloadMb: 80.228559,
    downloadLabel: '80.23 MB',
    diskMb: 150.214404106,
    diskLabel: '150.21 MiB',
  },
  {
    tool: 'ShareX',
    version: '22.5',
    logo: '/logos/sharex.png',
    featured: true,
    captureMs: 214.85,
    captureLabel: '214.85 ms',
    firstPressMs: 948.9,
    firstPressLabel: '948.9 ms',
    idleMb: 24.8065,
    idleLabel: '24.806 MiB',
    editorOpenMs: 352.55,
    editorOpenLabel: '352.55 ms',
    editingMb: 426.9,
    editingLabel: '426.9 MiB',
    afterCloseMb: 304.9,
    afterCloseLabel: '304.9 MiB',
    downloadMb: 232.582994,
    downloadLabel: '232.58 MB',
    diskMb: 516.674422264,
    diskLabel: '516.67 MiB',
  },
  {
    tool: 'Greenshot',
    version: '1.3',
    logo: '/logos/greenshot.svg',
    featured: true,
    captureMs: 216.3,
    captureLabel: '216.3 ms',
    firstPressMs: 589.4,
    firstPressLabel: '589.4 ms',
    idleMb: 8.969,
    idleLabel: '8.969 MiB',
    editorOpenMs: 975.55,
    editorOpenLabel: '975.55 ms',
    editingMb: 135.7,
    editingLabel: '135.7 MiB',
    afterCloseMb: 134.3,
    afterCloseLabel: '134.3 MiB',
    downloadMb: 4.030256,
    downloadLabel: '4.03 MB',
    diskMb: 9.40680027,
    diskLabel: '9.41 MiB',
  },
  {
    tool: 'ShareX',
    version: '21.0',
    logo: '/logos/sharex.png',
    captureMs: 214.85,
    captureLabel: '214.85 ms',
    firstPressMs: 948.9,
    firstPressLabel: '948.9 ms',
    idleMb: 24.8065,
    idleLabel: '24.806 MiB',
    editorOpenMs: 352.55,
    editorOpenLabel: '352.55 ms',
    editingMb: 426.9,
    editingLabel: '426.9 MiB',
    afterCloseMb: 304.9,
    afterCloseLabel: '304.9 MiB',
    downloadMb: 232.582994,
    downloadLabel: '232.58 MB',
    diskMb: 516.674422264,
    diskLabel: '516.67 MiB',
  },
  {
    tool: 'XerahS',
    version: '0.35',
    logo: '/logos/xerahs.png',
    captureMs: 271.9,
    captureLabel: '271.9 ms',
    firstPressMs: 1150.7,
    firstPressLabel: '1150.7 ms',
    idleMb: 4.621,
    idleLabel: '4.621 MiB',
    editorOpenMs: 554.65,
    editorOpenLabel: '554.65 ms',
    editingMb: 359.7,
    editingLabel: '359.7 MiB',
    afterCloseMb: 205.5,
    afterCloseLabel: '205.5 MiB',
    downloadMb: 243.011028,
    downloadLabel: '243.01 MB',
    diskMb: 563.768288612,
    diskLabel: '563.77 MiB',
  },
  {
    tool: 'Snagit',
    version: '13.1.2',
    logo: '/logos/snagit.svg',
    captureMs: 220.5,
    captureLabel: '220.5 ms',
    firstPressMs: 197.8,
    firstPressLabel: '197.8 ms',
    idleMb: 156.355,
    idleLabel: '156.355 MiB',
    editorOpenMs: 546.6,
    editorOpenLabel: '546.6 ms',
    editingMb: 599.1,
    editingLabel: '599.1 MiB',
    afterCloseMb: 599.0,
    afterCloseLabel: '599 MiB',
    downloadMb: 106.232264,
    downloadLabel: '106.23 MB',
    diskMb: 173.938708305,
    diskLabel: '173.94 MiB',
  },
  {
    tool: 'PicPick',
    version: '7.7',
    logo: '/logos/picpick.png',
    captureMs: 975.3,
    captureLabel: '975.3 ms',
    firstPressMs: 1197.0,
    firstPressLabel: '1197 ms',
    idleMb: 55.797,
    idleLabel: '55.797 MiB',
    editorOpenMs: 346.2,
    editorOpenLabel: '346.2 ms',
    editingMb: 122.3,
    editingLabel: '122.3 MiB',
    afterCloseMb: 122.3,
    afterCloseLabel: '122.3 MiB',
    downloadMb: 92.068827,
    downloadLabel: '92.07 MB',
    diskMb: 189.554307938,
    diskLabel: '189.55 MiB',
  },
];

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

export const MAC_BENCH: MacBenchRow[] = [
  {
    tool: 'enquadre',
    firstEditorMs: 66.6,
    editorOpenMs: 58.5,
    editingMb: 57.9,
    afterCloseMb: 16.6,
    version: '0.1.16',
    logo: '/enquadre-icon.png',
    isEnquadre: true,
    captureMs: 45.8,
    captureLabel: '45.8 ms',
    firstPressMs: 73.2,
    firstPressLabel: '73.2 ms',
    idleMb: 11.4,
    idleLabel: '11.4 MiB',
    downloadMb: 2.04586,
    downloadLabel: '2.05 MB',
    diskMb: 4.059263,
    diskLabel: '4.06 MB',
    priceUsd: 0,
    priceLabel: 'Free',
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
    firstPressLabel: '109 ms',
    idleMb: 62.8,
    idleLabel: '62.8 MiB',
    downloadMb: 2.587276,
    downloadLabel: '2.59 MB',
    diskMb: 7.266713,
    diskLabel: '7.27 MB',
    priceUsd: 12,
    priceLabel: '$12',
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
    captureLabel: '68.55 ms',
    firstPressMs: 87.4,
    firstPressLabel: '87.4 ms',
    idleMb: 73.7,
    idleLabel: '73.7 MiB',
    downloadMb: 49.089982,
    downloadLabel: '49.09 MB',
    diskMb: 69.649929,
    diskLabel: '69.65 MB',
    priceUsd: 35,
    priceLabel: '$35',
  },
];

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

export const LINUX_BENCH: LinuxBenchRow[] = [
  {
    tool: 'enquadre',
    firstEditorMs: 24.2,
    editorOpenMs: 24.45,
    editingMb: 16.5,
    afterCloseMb: 10.8,
    version: '0.1.16',
    logo: '/enquadre-icon.png',
    isEnquadre: true,
    captureMs: 47.2,
    captureLabel: '47.2 ms',
    firstPressMs: 42.7,
    firstPressLabel: '42.7 ms',
    idleMb: 6.7,
    idleLabel: '6.7 MiB',
    downloadMb: 3.483972,
    downloadLabel: '3.48 MB',
    diskMb: 9.555869,
    diskLabel: '9.56 MB',
  },
  {
    tool: 'ksnip',
    firstEditorMs: 16.5,
    editorOpenMs: 30.75,
    editingMb: 92.9,
    afterCloseMb: 92.9,
    version: '1.10',
    logo: '/logos/ksnip.svg',
    captureMs: 148.25,
    captureLabel: '148.25 ms',
    firstPressMs: 121.0,
    firstPressLabel: '121 ms',
    idleMb: 48.3,
    idleLabel: '48.3 MiB',
    downloadMb: 15.967536,
    downloadLabel: '15.97 MB',
    diskMb: 72.881837,
    diskLabel: '72.88 MB',
  },
  {
    tool: 'Flameshot',
    firstEditorMs: null,
    editorOpenMs: null,
    editingMb: 39.4,
    afterCloseMb: 31.7,
    version: '12.1.0',
    logo: '/logos/flameshot.svg',
    captureMs: 183.3,
    captureLabel: '183.3 ms',
    firstPressMs: 176.5,
    firstPressLabel: '176.5 ms',
    idleMb: 31.7,
    idleLabel: '31.7 MiB',
    downloadMb: 26.112812,
    downloadLabel: '26.11 MB',
    diskMb: 111.056275,
    diskLabel: '111.06 MB',
  },
  {
    tool: 'Spectacle',
    firstEditorMs: null,
    editorOpenMs: null,
    editingMb: 114.1,
    afterCloseMb: null,
    version: '6.3.5',
    logo: '/logos/spectacle.svg',
    captureMs: 644.7,
    captureLabel: '644.7 ms',
    firstPressMs: 698.8,
    firstPressLabel: '698.8 ms',
    idleMb: null,
    idleLabel: '-',
    downloadMb: 207.886452,
    downloadLabel: '207.89 MB',
    diskMb: 702.116457,
    diskLabel: '702.12 MB',
  },
  {
    tool: 'Shutter',
    firstEditorMs: 66.5,
    editorOpenMs: 61.4,
    editingMb: 171.6,
    afterCloseMb: 167.0,
    version: '0.99.6',
    logo: '/logos/shutter.png',
    captureMs: 774.7,
    captureLabel: '774.7 ms',
    firstPressMs: 781.8,
    firstPressLabel: '781.8 ms',
    idleMb: 93.5,
    idleLabel: '93.5 MiB',
    downloadMb: 39.916696,
    downloadLabel: '39.92 MB',
    diskMb: 180.078736,
    diskLabel: '180.08 MB',
  },
];

export interface ChangelogRelease {
  version: string;
  date: string;
  label?: string;
  changes: string[];
}

export const CHANGELOG_RELEASES: ChangelogRelease[] = [
  {
    version: '0.1.16',
    date: 'December 7, 2026',
    label: 'Latest release',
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
        question: 'How does enquadre idle at 1.445 MiB on Windows?',
        answer: [
          'The tray runs in plain native OS code with no UI framework loaded, and the GPUI editor spawns as a separate process that exits when closed.',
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
          'The Windows build tested for 0.1.16 ranked first across all eight published metrics against 12 other tools. Only tools with a completed measurement rank in each metric.',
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
