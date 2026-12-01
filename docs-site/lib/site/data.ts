export const VERSION = '0.1.8';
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
      { id: 'preview', label: 'Interactive preview' },
      { id: 'capture', label: 'Capture screen' },
      { id: 'quick-actions', label: 'Quick actions' },
      { id: 'editor', label: 'Annotation editor' },
      { id: 'ocr', label: 'Text recognition' },
      { id: 'after-capture', label: 'After-capture hook' },
      { id: 'settings', label: 'Settings' },
      { id: 'shortcuts', label: 'Keyboard shortcuts' },
    ],
  },
  {
    href: '/benchmarks/',
    label: 'Benchmarks',
    toc: [
      { id: 'race', label: 'Speed race' },
      { id: 'tables', label: 'Full measurements' },
      { id: 'methodology', label: 'Methodology' },
      { id: 'tool-notes', label: 'Tool notes' },
      { id: 'scope', label: 'What is not measured' },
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
      { label: 'x64 installer (.exe)', file: `enquadre-${VERSION}-windows-x64-Setup.exe`, note: '2.2 MB' },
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
      { label: 'Apple silicon (.dmg)', file: `enquadre-${VERSION}-macos-arm64.dmg`, note: '2.4 MB' },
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
      { label: 'amd64 tarball (.tar.xz)', file: `enquadre-${VERSION}-linux-amd64.tar.xz`, note: '4.4 MB' },
      { label: 'arm64 AppImage', file: `enquadre-${VERSION}-linux-arm64.AppImage` },
      { label: 'arm64 Flatpak', file: `enquadre-${VERSION}-linux-arm64.flatpak` },
      { label: 'arm64 tarball (.tar.xz)', file: `enquadre-${VERSION}-linux-arm64.tar.xz` },
    ],
  },
];

export interface WindowsBenchRow {
  tool: string;
  version: string;
  editorVersion?: string;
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
    version: '0.1.5',
    editorVersion: '0.1.1',
    logo: '/enquadre-icon.png',
    isEnquadre: true,
    featured: true,
    captureMs: 93.6,
    captureLabel: '94 ms',
    firstPressMs: 143.7,
    firstPressLabel: '144 ms',
    idleMb: 1.2,
    idleLabel: '1.2 MB',
    editorOpenMs: 116,
    editorOpenLabel: '116 ms',
    editingMb: 38,
    editingLabel: '38 MB',
    afterCloseMb: 3.8,
    afterCloseLabel: '3.8 MB',
    downloadMb: 2.5,
    downloadLabel: '2.5 MB',
    diskMb: 7.7,
    diskLabel: '7.7 MB',
  },
  {
    tool: 'ksnip',
    version: '1.10',
    logo: '/logos/ksnip.svg',
    featured: true,
    captureMs: 120.6,
    captureLabel: '121 ms',
    firstPressMs: 372.4,
    firstPressLabel: '372 ms',
    idleMb: 10.0,
    idleLabel: '10.0 MB',
    editorOpenMs: 81,
    editorOpenLabel: '81 ms',
    editingMb: 134,
    editingLabel: '134 MB',
    afterCloseMb: 134,
    afterCloseLabel: '134 MB',
    downloadMb: 15.8,
    downloadLabel: '15.8 MB',
    diskMb: 37.7,
    diskLabel: '37.7 MB',
  },
  {
    tool: 'Snipaste',
    version: '2.11',
    logo: '/logos/snipaste.png',
    featured: true,
    captureMs: 135.6,
    captureLabel: '136 ms',
    firstPressMs: 283.1,
    firstPressLabel: '283 ms',
    idleMb: 18.2,
    idleLabel: '18.2 MB',
    editorOpenMs: null,
    editorOpenLabel: '-',
    editingMb: 97,
    editingLabel: '97 MB',
    afterCloseMb: 47.6,
    afterCloseLabel: '47.6 MB',
    downloadMb: 19.5,
    downloadLabel: '19.5 MB',
    diskMb: 46.9,
    diskLabel: '46.9 MB',
  },
  {
    tool: 'Flameshot',
    version: '15.0',
    logo: '/logos/flameshot.svg',
    featured: true,
    captureMs: 136.1,
    captureLabel: '136 ms',
    firstPressMs: 162.8,
    firstPressLabel: '163 ms',
    idleMb: 6.0,
    idleLabel: '6.0 MB',
    editorOpenMs: null,
    editorOpenLabel: '-',
    editingMb: 35,
    editingLabel: '35 MB',
    afterCloseMb: null,
    afterCloseLabel: '-',
    downloadMb: 19.1,
    downloadLabel: '19.1 MB',
    diskMb: 95,
    diskLabel: '95 MB',
  },
  {
    tool: 'Snow Shot',
    version: '1.6',
    logo: '/logos/snowshot.png',
    captureMs: 143.7,
    captureLabel: '144 ms',
    firstPressMs: 207.3,
    firstPressLabel: '207 ms',
    idleMb: 5.4,
    idleLabel: '5.4 MB',
    editorOpenMs: null,
    editorOpenLabel: '-',
    editingMb: 74,
    editingLabel: '74 MB',
    afterCloseMb: 15.3,
    afterCloseLabel: '15.3 MB',
    downloadMb: 62.8,
    downloadLabel: '62.8 MB',
    diskMb: 144,
    diskLabel: '144 MB',
  },
  {
    tool: 'Lightshot',
    version: '5.5',
    logo: '/logos/lightshot.png',
    featured: true,
    captureMs: 180.4,
    captureLabel: '180 ms',
    firstPressMs: 231.3,
    firstPressLabel: '231 ms',
    idleMb: 6.4,
    idleLabel: '6.4 MB',
    editorOpenMs: null,
    editorOpenLabel: '-',
    editingMb: 31.5,
    editingLabel: '31.5 MB',
    afterCloseMb: 6.8,
    afterCloseLabel: '6.8 MB',
    downloadMb: 2.8,
    downloadLabel: '2.8 MB',
    diskMb: 4.1,
    diskLabel: '4.1 MB',
  },
  {
    tool: 'PixPin',
    version: '3.6',
    logo: '/logos/pixpin.png',
    captureMs: 186.5,
    captureLabel: '187 ms',
    firstPressMs: 266.9,
    firstPressLabel: '267 ms',
    idleMb: 9.9,
    idleLabel: '9.9 MB',
    editorOpenMs: null,
    editorOpenLabel: '-',
    editingMb: 93,
    editingLabel: '93 MB',
    afterCloseMb: 18.2,
    afterCloseLabel: '18.2 MB',
    downloadMb: 69.2,
    downloadLabel: '69.2 MB',
    diskMb: 150,
    diskLabel: '150 MB',
  },
  {
    tool: 'ShareX',
    version: '22.5',
    logo: '/logos/sharex.png',
    featured: true,
    captureMs: 194.1,
    captureLabel: '194 ms',
    firstPressMs: 653.9,
    firstPressLabel: '654 ms',
    idleMb: 29.6,
    idleLabel: '29.6 MB',
    editorOpenMs: 287,
    editorOpenLabel: '287 ms',
    editingMb: 207,
    editingLabel: '207 MB',
    afterCloseMb: 179,
    afterCloseLabel: '179 MB',
    downloadMb: 168,
    downloadLabel: '168 MB',
    diskMb: 517,
    diskLabel: '517 MB',
  },
  {
    tool: 'Greenshot',
    version: '1.3',
    logo: '/logos/greenshot.svg',
    featured: true,
    captureMs: 371.3,
    captureLabel: '371 ms',
    firstPressMs: 644.8,
    firstPressLabel: '645 ms',
    idleMb: 21.5,
    idleLabel: '21.5 MB',
    editorOpenMs: 216,
    editorOpenLabel: '216 ms',
    editingMb: 50,
    editingLabel: '50 MB',
    afterCloseMb: 49,
    afterCloseLabel: '49 MB',
    downloadMb: 4.0,
    downloadLabel: '4.0 MB',
    diskMb: 9.4,
    diskLabel: '9.4 MB',
  },
  {
    tool: 'ShareX',
    version: '21.0',
    logo: '/logos/sharex.png',
    captureMs: 412.9,
    captureLabel: '413 ms',
    firstPressMs: 608.9,
    firstPressLabel: '609 ms',
    idleMb: 11.3,
    idleLabel: '11.3 MB',
    editorOpenMs: 176,
    editorOpenLabel: '176 ms',
    editingMb: 193,
    editingLabel: '193 MB',
    afterCloseMb: 189,
    afterCloseLabel: '189 MB',
    downloadMb: 139,
    downloadLabel: '139 MB',
    diskMb: 517,
    diskLabel: '517 MB',
  },
  {
    tool: 'XerahS',
    version: '0.35',
    logo: '/logos/xerahs.png',
    captureMs: 522.2,
    captureLabel: '522 ms',
    firstPressMs: 2054.1,
    firstPressLabel: '2054 ms',
    idleMb: 7.6,
    idleLabel: '7.6 MB',
    editorOpenMs: 552,
    editorOpenLabel: '552 ms',
    editingMb: 295,
    editingLabel: '295 MB',
    afterCloseMb: 267,
    afterCloseLabel: '267 MB',
    downloadMb: 137,
    downloadLabel: '137 MB',
    diskMb: 544,
    diskLabel: '544 MB',
  },
  {
    tool: 'Snagit',
    version: '13.1',
    logo: '/logos/snagit.svg',
    captureMs: 760.4,
    captureLabel: '760 ms',
    firstPressMs: 914.8,
    firstPressLabel: '915 ms',
    idleMb: 161.7,
    idleLabel: '162 MB',
    editorOpenMs: 711,
    editorOpenLabel: '711 ms',
    editingMb: 398,
    editingLabel: '398 MB',
    afterCloseMb: 398,
    afterCloseLabel: '398 MB',
    downloadMb: null,
    downloadLabel: '-',
    diskMb: 174,
    diskLabel: '174 MB',
  },
  {
    tool: 'PicPick',
    version: '7.7',
    logo: '/logos/picpick.png',
    captureMs: 842.0,
    captureLabel: '842 ms',
    firstPressMs: 922.4,
    firstPressLabel: '922 ms',
    idleMb: 42.8,
    idleLabel: '42.8 MB',
    editorOpenMs: 104,
    editorOpenLabel: '104 ms',
    editingMb: 77.5,
    editingLabel: '77.5 MB',
    afterCloseMb: 74.5,
    afterCloseLabel: '74.5 MB',
    downloadMb: 106,
    downloadLabel: '106 MB',
    diskMb: 190,
    diskLabel: '190 MB',
  },
];

export interface MacBenchRow {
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
    version: '0.1.8',
    logo: '/enquadre-icon.png',
    isEnquadre: true,
    captureMs: 43,
    captureLabel: '43 ms',
    firstPressMs: 41,
    firstPressLabel: '41 ms',
    idleMb: 13.5,
    idleLabel: '13.5 MB',
    downloadMb: 2.4,
    downloadLabel: '2.4 MB',
    diskMb: 6.0,
    diskLabel: '6.0 MB',
    priceUsd: 0,
    priceLabel: 'Free',
  },
  {
    tool: 'Shottr',
    version: '1.10',
    logo: '/logos/shottr.png',
    captureMs: 53,
    captureLabel: '53 ms',
    firstPressMs: 113,
    firstPressLabel: '113 ms',
    idleMb: 60.4,
    idleLabel: '60.4 MB',
    downloadMb: 2.6,
    downloadLabel: '2.6 MB',
    diskMb: 7.3,
    diskLabel: '7.3 MB',
    priceUsd: 12,
    priceLabel: '$12',
  },
  {
    tool: 'CleanShot X',
    version: '5.0',
    logo: '/logos/cleanshot.png',
    captureMs: 58,
    captureLabel: '58 ms',
    firstPressMs: 129,
    firstPressLabel: '129 ms',
    idleMb: 54.0,
    idleLabel: '54.0 MB',
    downloadMb: 48.8,
    downloadLabel: '48.8 MB',
    diskMb: 69.6,
    diskLabel: '69.6 MB',
    priceUsd: 35,
    priceLabel: '$35',
  },
];

export interface LinuxBenchRow {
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
    version: '0.1.8',
    logo: '/enquadre-icon.png',
    isEnquadre: true,
    captureMs: 68.3,
    captureLabel: '68 ms',
    firstPressMs: 78.5,
    firstPressLabel: '79 ms',
    idleMb: 7.7,
    idleLabel: '7.7 MB',
    downloadMb: 4.37,
    downloadLabel: '4.4 MB',
    diskMb: 15.15,
    diskLabel: '15.1 MB',
  },
  {
    tool: 'ksnip',
    version: '1.10',
    logo: '/logos/ksnip.svg',
    captureMs: 137.4,
    captureLabel: '137 ms',
    firstPressMs: 167.7,
    firstPressLabel: '168 ms',
    idleMb: 35.8,
    idleLabel: '35.8 MB',
    downloadMb: 17.6,
    downloadLabel: '17.6 MB',
    diskMb: 67.69,
    diskLabel: '67.7 MB',
  },
  {
    tool: 'Flameshot',
    version: '15.0',
    logo: '/logos/flameshot.svg',
    captureMs: 202.5,
    captureLabel: '202 ms',
    firstPressMs: 183.4,
    firstPressLabel: '183 ms',
    idleMb: 25.9,
    idleLabel: '25.9 MB',
    downloadMb: 16.92,
    downloadLabel: '16.9 MB',
    diskMb: 64.9,
    diskLabel: '64.9 MB',
  },
  {
    tool: 'Spectacle',
    version: '23.08',
    logo: '/logos/spectacle.svg',
    captureMs: 639.7,
    captureLabel: '640 ms',
    firstPressMs: 642.2,
    firstPressLabel: '642 ms',
    idleMb: null,
    idleLabel: '-',
    downloadMb: 124.17,
    downloadLabel: '124 MB',
    diskMb: 434.81,
    diskLabel: '435 MB',
  },
  {
    tool: 'Shutter',
    version: '0.99',
    logo: '/logos/shutter.png',
    captureMs: 745.4,
    captureLabel: '745 ms',
    firstPressMs: 794.6,
    firstPressLabel: '795 ms',
    idleMb: 91.4,
    idleLabel: '91.4 MB',
    downloadMb: 15.07,
    downloadLabel: '15.1 MB',
    diskMb: 70.85,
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
    version: '0.1.8',
    date: 'December 1, 2026',
    changes: [
      'Smaller downloads across platforms. The macOS disk image is about 2.4 MB, down from 4.4 MB, and takes about 6 MB once installed. The Linux archive is now .tar.xz, about 4.4 MB instead of 8.3 MB.',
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
          'Enquadre is a free, offline screenshot tool for Windows, macOS, and Linux written in Rust. Press a shortcut, drag a region or click a window, then copy, save, extract text, or mark it up in a separate editor window.',
        ],
      },
      {
        question: 'Is enquadre free and open source?',
        answer: [
          'Yes. Enquadre is free and open source under the MIT license, with no paid tiers, license nags, or feature walls across Windows, macOS, and Linux.',
        ],
      },
      {
        question: 'Will you add screen recording, cloud storage, or AI features?',
        answer: [
          'No. A screenshot tool does not need a roadmap full of gimmicks. Updates fix bugs, reduce latency or memory use, and add small quality-of-life refinements while keeping the app focused on capturing and annotating screenshots.',
        ],
      },
    ],
  },
  {
    id: 'performance',
    title: 'Performance',
    items: [
      {
        question: 'How does enquadre idle at 1.2 MB on Windows?',
        answer: [
          'The tray process is written in plain native code (Win32 on Windows, AppKit on macOS, native X11 and Wayland bindings on Linux) with no UI framework loaded while waiting for your shortcut.',
          'The GPUI annotation editor and settings window spawn as separate child processes from the same executable and exit the moment you close them, leaving nothing behind in RAM.',
        ],
      },
      {
        question: 'How were the benchmarks measured?',
        answer: [
          'Each tool ran alone at default settings on the same machine per platform. A test harness fills the screen with a known pattern and a frame-changing square, triggers the tool shortcut 21 times after a 3-minute idle period, and stops the clock when the frozen screenshot appears on screen.',
          'All harness scripts and raw JSON measurements live in the bench directory of the repository so anyone can inspect or reproduce them.',
        ],
      },
      {
        question: 'Where does enquadre not rank first?',
        answer: [
          'On Windows, enquadre ranks #1 on capture latency (94 ms), first press (144 ms), idle memory (1.2 MB), memory after closing the editor (3.8 MB), and installer download (2.2 MB on 0.1.8, 2.5 MB on 0.1.5).',
          'It does not rank #1 on Windows installed disk size (6.5 MB on 0.1.8 vs. 4.1 MB for Lightshot), editor open time (116 ms vs. 81 ms for ksnip and 104 ms for PicPick), or memory while editing (38 MB vs. 31.5 MB for Lightshot and 35 MB for Flameshot). Work on those numbers continues.',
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
          'No. Enquadre runs offline by default, requires no account, and never uploads images or collects analytics.',
        ],
      },
      {
        question: 'How do update checks work?',
        answer: [
          'Direct installs check GitHub Releases once a day and only notify you when a new version is published. Enquadre never downloads or installs updates by itself, and package-manager installs skip update checks completely.',
        ],
      },
      {
        question: 'How do I upload screenshots automatically to my own host?',
        answer: [
          'Configure an after-capture shell command in Settings or settings.txt using {file} as the image path placeholder, for example: after curl -s -F file=@{file} https://example.com/upload. Whenever the command prints an http or https URL, enquadre puts that link on your clipboard automatically.',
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
          'Windows 11 reserves the bare Print Screen key for Snipping Tool by default. To bind Print Screen alone, turn off "Use the Print screen key to open screen capture" in Windows Settings > Accessibility > Keyboard, then assign Print Screen inside Enquadre Settings.',
        ],
      },
      {
        question: 'Why does Windows SmartScreen warn on first launch?',
        answer: [
          'The Windows binary is not signed with a paid Authenticode certificate, so SmartScreen may ask you to confirm on the first run. You can verify every download against SHA256SUMS.txt on GitHub Releases or build directly from source with Cargo.',
        ],
      },
      {
        question: 'Does enquadre work on Wayland?',
        answer: [
          'Yes. Because Wayland does not grant global shortcuts to desktop applications, bind Enquadre --capture (or --capture --copy and --capture --save for quick actions) in your desktop keyboard settings. The welcome window and Settings both provide a Copy command button tailored to your install.',
        ],
      },
      {
        question: 'How does offline OCR work?',
        answer: [
          'Press Ctrl+Shift+C (Cmd+Shift+C on macOS) in the editor to copy text from the screenshot. Enquadre supports built-in system OCR (Windows.Media.Ocr, macOS Vision, and Tesseract on Linux when installed) as well as an optional one-time offline PaddleOCR download (about 32 MB) for stronger multi-language recognition.',
        ],
      },
    ],
  },
];
