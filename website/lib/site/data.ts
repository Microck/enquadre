export const VERSION = '0.1.14';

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
    capture: '59.3 ms',
    idle: '1.2 MiB',
    tagline:
      'Opens in 59.3 ms and idles at 1.2 MiB on Windows, with native offline builds for macOS and Linux.',
  },
  macos: {
    id: 'macos',
    label: 'macOS',
    capture: '37.2 ms',
    idle: '13.3 MiB',
    tagline:
      'Opens in 37.2 ms and idles at 13.3 MiB on macOS, with native offline builds for Windows and Linux.',
  },
  linux: {
    id: 'linux',
    label: 'Linux',
    capture: '60.25 ms',
    idle: '6.5 MiB',
    tagline:
      'Opens in 60.25 ms and idles at 6.5 MiB on Linux, with native offline builds for Windows and macOS.',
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
    version: '0.1.11',
    logo: '/enquadre-icon.png',
    isEnquadre: true,
    featured: true,
    captureMs: 59.3,
    captureLabel: '59.3 ms',
    firstPressMs: 89.2,
    firstPressLabel: '89.2 ms',
    idleMb: 1.2,
    idleLabel: '1.2 MiB',
    editorOpenMs: 24.3,
    editorOpenLabel: '24.3 ms',
    editingMb: 28.6,
    editingLabel: '28.6 MiB',
    afterCloseMb: 2.1,
    afterCloseLabel: '2.1 MiB',
    downloadMb: 1.87,
    downloadLabel: '1.87 MB',
    diskMb: 4.01,
    diskLabel: '4.01 MiB',
  },
  {
    tool: 'ksnip',
    version: '1.10',
    logo: '/logos/ksnip.svg',
    featured: true,
    captureMs: 120.6,
    captureLabel: '120.6 ms',
    firstPressMs: 372.4,
    firstPressLabel: '372.4 ms',
    idleMb: 10.0,
    idleLabel: '10.0 MiB',
    editorOpenMs: 30.7,
    editorOpenLabel: '30.7 ms',
    editingMb: 110.0,
    editingLabel: '110.0 MiB',
    afterCloseMb: 110.0,
    afterCloseLabel: '110.0 MiB',
    downloadMb: 15.8,
    downloadLabel: '15.8 MB',
    diskMb: 37.7,
    diskLabel: '37.7 MiB',
  },
  {
    tool: 'Snipaste',
    version: '2.11',
    logo: '/logos/snipaste.png',
    featured: true,
    captureMs: 135.6,
    captureLabel: '135.6 ms',
    firstPressMs: 283.1,
    firstPressLabel: '283.1 ms',
    idleMb: 18.2,
    idleLabel: '18.2 MiB',
    editorOpenMs: null,
    editorOpenLabel: '-',
    editingMb: 97,
    editingLabel: '97 MiB',
    afterCloseMb: 47.6,
    afterCloseLabel: '47.6 MiB',
    downloadMb: 19.5,
    downloadLabel: '19.5 MB',
    diskMb: 46.9,
    diskLabel: '46.9 MiB',
  },
  {
    tool: 'Flameshot',
    version: '15.0',
    logo: '/logos/flameshot.svg',
    featured: true,
    captureMs: 136.1,
    captureLabel: '136.1 ms',
    firstPressMs: 162.8,
    firstPressLabel: '162.8 ms',
    idleMb: 6.0,
    idleLabel: '6.0 MiB',
    editorOpenMs: null,
    editorOpenLabel: '-',
    editingMb: 35,
    editingLabel: '35 MiB',
    afterCloseMb: null,
    afterCloseLabel: '-',
    downloadMb: 19.1,
    downloadLabel: '19.1 MB',
    diskMb: 95,
    diskLabel: '95 MiB',
  },
  {
    tool: 'Snow Shot',
    version: '1.6',
    logo: '/logos/snowshot.png',
    captureMs: 143.7,
    captureLabel: '143.7 ms',
    firstPressMs: 207.3,
    firstPressLabel: '207.3 ms',
    idleMb: 5.4,
    idleLabel: '5.4 MiB',
    editorOpenMs: null,
    editorOpenLabel: '-',
    editingMb: 74,
    editingLabel: '74 MiB',
    afterCloseMb: 15.3,
    afterCloseLabel: '15.3 MiB',
    downloadMb: 62.8,
    downloadLabel: '62.8 MB',
    diskMb: 144,
    diskLabel: '144 MiB',
  },
  {
    tool: 'Lightshot',
    version: '5.5',
    logo: '/logos/lightshot.png',
    featured: true,
    captureMs: 180.4,
    captureLabel: '180.4 ms',
    firstPressMs: 231.3,
    firstPressLabel: '231.3 ms',
    idleMb: 6.4,
    idleLabel: '6.4 MiB',
    editorOpenMs: null,
    editorOpenLabel: '-',
    editingMb: 31.5,
    editingLabel: '31.5 MiB',
    afterCloseMb: 6.8,
    afterCloseLabel: '6.8 MiB',
    downloadMb: 2.8,
    downloadLabel: '2.8 MB',
    diskMb: 4.1,
    diskLabel: '4.1 MiB',
  },
  {
    tool: 'PixPin',
    version: '3.6',
    logo: '/logos/pixpin.png',
    captureMs: 186.5,
    captureLabel: '186.5 ms',
    firstPressMs: 266.9,
    firstPressLabel: '266.9 ms',
    idleMb: 9.9,
    idleLabel: '9.9 MiB',
    editorOpenMs: null,
    editorOpenLabel: '-',
    editingMb: 93,
    editingLabel: '93 MiB',
    afterCloseMb: 18.2,
    afterCloseLabel: '18.2 MiB',
    downloadMb: 69.2,
    downloadLabel: '69.2 MB',
    diskMb: 150,
    diskLabel: '150 MiB',
  },
  {
    tool: 'ShareX',
    version: '22.5',
    logo: '/logos/sharex.png',
    featured: true,
    captureMs: 194.1,
    captureLabel: '194.1 ms',
    firstPressMs: 653.9,
    firstPressLabel: '653.9 ms',
    idleMb: 29.6,
    idleLabel: '29.6 MiB',
    editorOpenMs: 132.2,
    editorOpenLabel: '132.2 ms',
    editingMb: 184.9,
    editingLabel: '184.9 MiB',
    afterCloseMb: 168.5,
    afterCloseLabel: '168.5 MiB',
    downloadMb: 168,
    downloadLabel: '168 MB',
    diskMb: 517,
    diskLabel: '517 MiB',
  },
  {
    tool: 'Greenshot',
    version: '1.3',
    logo: '/logos/greenshot.svg',
    featured: true,
    captureMs: 371.3,
    captureLabel: '371.3 ms',
    firstPressMs: 644.8,
    firstPressLabel: '644.8 ms',
    idleMb: 21.5,
    idleLabel: '21.5 MiB',
    editorOpenMs: 1617.3,
    editorOpenLabel: '1617.3 ms',
    editingMb: 49.5,
    editingLabel: '49.5 MiB',
    afterCloseMb: 48.7,
    afterCloseLabel: '48.7 MiB',
    downloadMb: 4.0,
    downloadLabel: '4.0 MB',
    diskMb: 9.4,
    diskLabel: '9.4 MiB',
  },
  {
    tool: 'ShareX',
    version: '21.0',
    logo: '/logos/sharex.png',
    captureMs: 412.9,
    captureLabel: '412.9 ms',
    firstPressMs: 608.9,
    firstPressLabel: '608.9 ms',
    idleMb: 11.3,
    idleLabel: '11.3 MiB',
    editorOpenMs: 98.7,
    editorOpenLabel: '98.7 ms',
    editingMb: 171.9,
    editingLabel: '171.9 MiB',
    afterCloseMb: 171.4,
    afterCloseLabel: '171.4 MiB',
    downloadMb: 139,
    downloadLabel: '139 MB',
    diskMb: 517,
    diskLabel: '517 MiB',
  },
  {
    tool: 'XerahS',
    version: '0.35',
    logo: '/logos/xerahs.png',
    captureMs: 522.2,
    captureLabel: '522.2 ms',
    firstPressMs: 2054.1,
    firstPressLabel: '2054.1 ms',
    idleMb: 7.6,
    idleLabel: '7.6 MiB',
    editorOpenMs: null,
    editorOpenLabel: 'Incomplete (9/11)',
    editingMb: 434.8,
    editingLabel: '434.8 MiB',
    afterCloseMb: 432.5,
    afterCloseLabel: '432.5 MiB',
    downloadMb: 137,
    downloadLabel: '137 MB',
    diskMb: 544,
    diskLabel: '544 MiB',
  },
  {
    tool: 'Snagit',
    version: '13.1.2',
    logo: '/logos/snagit.svg',
    captureMs: 760.4,
    captureLabel: '760.4 ms',
    firstPressMs: 914.8,
    firstPressLabel: '914.8 ms',
    idleMb: 162,
    idleLabel: '162 MiB',
    editorOpenMs: 476.8,
    editorOpenLabel: '476.8 ms',
    editingMb: 412.1,
    editingLabel: '412.1 MiB',
    afterCloseMb: 411.7,
    afterCloseLabel: '411.7 MiB',
    downloadMb: 106.232264,
    downloadLabel: '106.2 MB',
    diskMb: 174,
    diskLabel: '174 MiB',
  },
  {
    tool: 'PicPick',
    version: '7.7',
    logo: '/logos/picpick.png',
    captureMs: 842.0,
    captureLabel: '842.0 ms',
    firstPressMs: 922.4,
    firstPressLabel: '922.4 ms',
    idleMb: 42.8,
    idleLabel: '42.8 MiB',
    editorOpenMs: 60.3,
    editorOpenLabel: '60.3 ms',
    editingMb: 77.2,
    editingLabel: '77.2 MiB',
    afterCloseMb: 77.4,
    afterCloseLabel: '77.4 MiB',
    downloadMb: 106,
    downloadLabel: '106 MB',
    diskMb: 190,
    diskLabel: '190 MiB',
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
    firstEditorMs: 42.4,
    editorOpenMs: 39.95,
    editingMb: 79.1,
    afterCloseMb: 19.8,
    version: '0.1.12',
    logo: '/enquadre-icon.png',
    isEnquadre: true,
    captureMs: 37.2,
    captureLabel: '37.2 ms',
    firstPressMs: 65.4,
    firstPressLabel: '65.4 ms',
    idleMb: 13.3,
    idleLabel: '13.3 MiB',
    downloadMb: 1.997152,
    downloadLabel: '2.0 MB',
    diskMb: 3.943968,
    diskLabel: '3.94 MB',
    priceUsd: 0,
    priceLabel: 'Free',
  },
  {
    tool: 'Shottr',
    firstEditorMs: 173.7,
    editorOpenMs: 42.2,
    editingMb: 100.4,
    afterCloseMb: 102.1,
    version: '1.10',
    logo: '/logos/shottr.png',
    captureMs: 53.3,
    captureLabel: '53.3 ms',
    firstPressMs: 113.1,
    firstPressLabel: '113.1 ms',
    idleMb: 60.4,
    idleLabel: '60.4 MiB',
    downloadMb: 2.6,
    downloadLabel: '2.6 MB',
    diskMb: 7.3,
    diskLabel: '7.3 MB',
    priceUsd: 12,
    priceLabel: '$12',
  },
  {
    tool: 'CleanShot X',
    firstEditorMs: 203.5,
    editorOpenMs: 184.25,
    editingMb: 86.5,
    afterCloseMb: 84.0,
    version: '5.0',
    logo: '/logos/cleanshot.png',
    captureMs: 58.3,
    captureLabel: '58.3 ms',
    firstPressMs: 129.2,
    firstPressLabel: '129.2 ms',
    idleMb: 54.0,
    idleLabel: '54.0 MiB',
    downloadMb: 48.8,
    downloadLabel: '48.8 MB',
    diskMb: 69.6,
    diskLabel: '69.6 MB',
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
    firstEditorMs: 14.4,
    editorOpenMs: 29.35,
    editingMb: 18.3,
    afterCloseMb: 10.5,
    version: '0.1.12',
    logo: '/enquadre-icon.png',
    isEnquadre: true,
    captureMs: 60.25,
    captureLabel: '60.25 ms',
    firstPressMs: 87.0,
    firstPressLabel: '87.0 ms',
    idleMb: 6.5,
    idleLabel: '6.5 MiB',
    downloadMb: 3.68454,
    downloadLabel: '3.68 MB',
    diskMb: 11.361629,
    diskLabel: '11.36 MB',
  },
  {
    tool: 'ksnip',
    firstEditorMs: 47.8,
    editorOpenMs: 30.65,
    editingMb: 138.1,
    afterCloseMb: 138.1,
    version: '1.10',
    logo: '/logos/ksnip.svg',
    captureMs: 137.4,
    captureLabel: '137.4 ms',
    firstPressMs: 167.7,
    firstPressLabel: '167.7 ms',
    idleMb: 35.8,
    idleLabel: '35.8 MiB',
    downloadMb: 17.6,
    downloadLabel: '17.6 MB',
    diskMb: 67.7,
    diskLabel: '67.7 MB',
  },
  {
    tool: 'Flameshot',
    firstEditorMs: null,
    editorOpenMs: null,
    editingMb: 34.3,
    afterCloseMb: 25.9,
    version: '15.0',
    logo: '/logos/flameshot.svg',
    captureMs: 202.5,
    captureLabel: '202.5 ms',
    firstPressMs: 183.4,
    firstPressLabel: '183.4 ms',
    idleMb: 25.9,
    idleLabel: '25.9 MiB',
    downloadMb: 16.9,
    downloadLabel: '16.9 MB',
    diskMb: 64.9,
    diskLabel: '64.9 MB',
  },
  {
    tool: 'Spectacle',
    firstEditorMs: null,
    editorOpenMs: null,
    editingMb: 178.1,
    afterCloseMb: null,
    version: '23.08',
    logo: '/logos/spectacle.svg',
    captureMs: 639.7,
    captureLabel: '639.7 ms',
    firstPressMs: 642.2,
    firstPressLabel: '642.2 ms',
    idleMb: null,
    idleLabel: '-',
    downloadMb: 124,
    downloadLabel: '124 MB',
    diskMb: 435,
    diskLabel: '435 MB',
  },
  {
    tool: 'Shutter',
    firstEditorMs: 91.9,
    editorOpenMs: 43.4,
    editingMb: 201.6,
    afterCloseMb: 201.6,
    version: '0.99',
    logo: '/logos/shutter.png',
    captureMs: 745.4,
    captureLabel: '745.4 ms',
    firstPressMs: 794.6,
    firstPressLabel: '794.6 ms',
    idleMb: 91.4,
    idleLabel: '91.4 MiB',
    downloadMb: 15.1,
    downloadLabel: '15.1 MB',
    diskMb: 70.9,
    diskLabel: '70.9 MB',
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
    version: '0.1.14',
    date: 'December 5, 2026',
    label: 'Latest release',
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
        question: 'How does enquadre idle at 1.2 MiB on Windows?',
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
          'The Windows build tested for 0.1.11 ranked first across all eight published metrics against 12 other tools. Only tools with a completed measurement rank in each metric.',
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
