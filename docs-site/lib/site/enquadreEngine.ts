// Browser canvas implementation of enquadre's capture desktop and GPUI editor renderer.
// Colors, tools, frame presets, redaction cell sizing, highlight alpha, spotlight dim, and
// arrow geometry mirror src/editor_ui.rs, src/chrome.rs, and src/render.rs directly.

export type EditorTool =
  | 'select'
  | 'pen'
  | 'highlight'
  | 'arrow'
  | 'rectangle'
  | 'text'
  | 'redact'
  | 'crop'
  | 'frame'
  | 'spotlight'
  | 'step';

export type RedactStyle = 'pixelate' | 'blur' | 'black';
export type ExportFormat = 'png' | 'jpeg' | 'webp';

export interface Pt {
  x: number;
  y: number;
}

export interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

export type Shape =
  | { id: string; kind: 'pen'; points: Pt[]; color: string; size: number }
  | { id: string; kind: 'arrow'; from: Pt; to: Pt; color: string; size: number }
  | { id: string; kind: 'rectangle'; rect: Rect; color: string; size: number }
  | { id: string; kind: 'highlight'; rect: Rect; color: string }
  | { id: string; kind: 'text'; at: Pt; text: string; color: string; size: number }
  | { id: string; kind: 'redact'; rect: Rect; style: RedactStyle; strength: number }
  | { id: string; kind: 'spotlight'; rect: Rect }
  | { id: string; kind: 'step'; at: Pt; number: number; color: string; size: number };

export interface FrameState {
  enabled: boolean;
  background: 'none' | { preset: number };
  padding: number;
  radius: number;
  shadow: boolean;
}

export interface EditorDoc {
  shapes: Shape[];
  turns: number;
  flip: boolean;
  crop: Rect | null;
  frame: FrameState;
}

// Exact stroke palette in toolbar order from src/editor_ui.rs (COLORS).
export const EDITOR_COLORS = [
  '#ff3b30',
  '#ff9500',
  '#ffcc00',
  '#34c759',
  '#0a84ff',
  '#af52de',
  '#ffffff',
  '#1c1c1e',
] as const;

export interface ToolDef {
  id: EditorTool;
  icon: string;
  label: string;
  shortLabel: string;
  numKey: string;
  letterKey: string;
}

// Exact tool order, icons, labels, and shortcuts from src/editor_ui.rs (TOOLS).
export const EDITOR_TOOLS: ToolDef[] = [
  { id: 'select', icon: 'select.svg', label: 'Select and move', shortLabel: 'Select', numKey: '1', letterKey: 'V' },
  { id: 'pen', icon: 'pen.svg', label: 'Pen', shortLabel: 'Pen', numKey: '2', letterKey: 'P' },
  { id: 'highlight', icon: 'highlight.svg', label: 'Highlight', shortLabel: 'Highlight', numKey: '3', letterKey: 'H' },
  { id: 'arrow', icon: 'arrow.svg', label: 'Arrow', shortLabel: 'Arrow', numKey: '4', letterKey: 'A' },
  { id: 'rectangle', icon: 'rectangle.svg', label: 'Rectangle', shortLabel: 'Rectangle', numKey: '5', letterKey: 'U' },
  { id: 'text', icon: 'text.svg', label: 'Text', shortLabel: 'Text', numKey: '6', letterKey: 'X' },
  { id: 'redact', icon: 'redact.svg', label: 'Redact', shortLabel: 'Redact', numKey: '7', letterKey: 'R' },
  { id: 'crop', icon: 'crop.svg', label: 'Crop', shortLabel: 'Crop', numKey: '8', letterKey: 'C' },
  { id: 'frame', icon: 'frame.svg', label: 'Frame and background', shortLabel: 'Frame', numKey: '9', letterKey: 'B' },
  { id: 'spotlight', icon: 'spotlight.svg', label: 'Spotlight', shortLabel: 'Spotlight', numKey: '', letterKey: 'S' },
  { id: 'step', icon: 'step.svg', label: 'Numbered step', shortLabel: 'Numbered step', numKey: '', letterKey: 'N' },
];

export const CROP_ASPECTS: { label: string; ratio: number | null }[] = [
  { label: 'Free', ratio: null },
  { label: '1:1', ratio: 1 },
  { label: '4:3', ratio: 4 / 3 },
  { label: '16:9', ratio: 16 / 9 },
  { label: '9:16', ratio: 9 / 16 },
];

export interface FrameBlob {
  x: number;
  y: number;
  rx: number;
  ry: number;
  color: string;
  alpha: number;
}

export interface FramePreset {
  name: string;
  base: string;
  blobs: FrameBlob[];
  swatch: [string, string];
}

// Exact 10 mesh-gradient presets ported from src/render.rs (PRESETS).
export const FRAME_PRESETS: FramePreset[] = [
  {
    name: 'Dusk',
    base: '#212759',
    swatch: ['#5c78ee', '#c95ca4'],
    blobs: [
      { x: 0.06, y: 0.06, rx: 0.88, ry: 0.74, color: '#5c78ee', alpha: 0.88 },
      { x: 0.94, y: 0.16, rx: 0.86, ry: 0.78, color: '#c95ca4', alpha: 0.84 },
      { x: 0.96, y: 0.9, rx: 0.82, ry: 0.74, color: '#f5a382', alpha: 0.84 },
      { x: 0.06, y: 0.94, rx: 0.76, ry: 0.68, color: '#3f358f', alpha: 0.74 },
    ],
  },
  {
    name: 'Azure',
    base: '#1a4280',
    swatch: ['#4da3f5', '#5cd2e8'],
    blobs: [
      { x: 0.06, y: 0.1, rx: 0.9, ry: 0.74, color: '#4da3f5', alpha: 0.9 },
      { x: 0.12, y: 0.96, rx: 0.84, ry: 0.7, color: '#5cd2e8', alpha: 0.8 },
      { x: 0.94, y: 0.06, rx: 0.78, ry: 0.68, color: '#b4ccff', alpha: 0.78 },
      { x: 0.94, y: 0.94, rx: 0.76, ry: 0.72, color: '#1d3878', alpha: 0.72 },
    ],
  },
  {
    name: 'Lagoon',
    base: '#0f3a44',
    swatch: ['#2e82bc', '#2bc4b2'],
    blobs: [
      { x: 0.06, y: 0.08, rx: 0.86, ry: 0.72, color: '#2e82bc', alpha: 0.82 },
      { x: 0.94, y: 0.12, rx: 0.88, ry: 0.76, color: '#2bc4b2', alpha: 0.86 },
      { x: 0.1, y: 0.94, rx: 0.84, ry: 0.7, color: '#65d9b0', alpha: 0.8 },
      { x: 0.94, y: 0.94, rx: 0.72, ry: 0.7, color: '#0c2f3b', alpha: 0.72 },
    ],
  },
  {
    name: 'Canopy',
    base: '#173c30',
    swatch: ['#5ca678', '#dbe094'],
    blobs: [
      { x: 0.06, y: 0.12, rx: 0.88, ry: 0.76, color: '#5ca678', alpha: 0.88 },
      { x: 0.96, y: 0.06, rx: 0.86, ry: 0.7, color: '#dbe094', alpha: 0.76 },
      { x: 0.92, y: 0.92, rx: 0.82, ry: 0.74, color: '#1f6f65', alpha: 0.82 },
      { x: 0.1, y: 0.94, rx: 0.78, ry: 0.66, color: '#438a5e', alpha: 0.76 },
    ],
  },
  {
    name: 'Solstice',
    base: '#54213d',
    swatch: ['#7b2d68', '#e85d75'],
    blobs: [
      { x: 0.06, y: 0.94, rx: 0.84, ry: 0.74, color: '#7b2d68', alpha: 0.84 },
      { x: 0.96, y: 0.74, rx: 0.88, ry: 0.8, color: '#e85d75', alpha: 0.86 },
      { x: 0.06, y: 0.08, rx: 0.88, ry: 0.76, color: '#f79552', alpha: 0.9 },
      { x: 0.62, y: 0.04, rx: 0.78, ry: 0.6, color: '#ffcf94', alpha: 0.72 },
    ],
  },
  {
    name: 'Orchid',
    base: '#2c1238',
    swatch: ['#823ec4', '#df4f8e'],
    blobs: [
      { x: 0.06, y: 0.1, rx: 0.86, ry: 0.76, color: '#823ec4', alpha: 0.86 },
      { x: 0.94, y: 0.18, rx: 0.88, ry: 0.78, color: '#df4f8e', alpha: 0.88 },
      { x: 0.96, y: 0.9, rx: 0.82, ry: 0.72, color: '#f59ebc', alpha: 0.8 },
      { x: 0.08, y: 0.94, rx: 0.78, ry: 0.7, color: '#4f1e6b', alpha: 0.8 },
    ],
  },
  {
    name: 'Midnight',
    base: '#0a0f20',
    swatch: ['#233e7a', '#372c6b'],
    blobs: [
      { x: 0.1, y: 0.08, rx: 0.88, ry: 0.74, color: '#233e7a', alpha: 0.88 },
      { x: 0.92, y: 0.88, rx: 0.82, ry: 0.74, color: '#372c6b', alpha: 0.82 },
      { x: 0.9, y: 0.1, rx: 0.72, ry: 0.6, color: '#3d5c99', alpha: 0.58 },
    ],
  },
  {
    name: 'Graphite',
    base: '#111318',
    swatch: ['#37404f', '#282e3b'],
    blobs: [
      { x: 0.22, y: 0.04, rx: 0.9, ry: 0.68, color: '#37404f', alpha: 0.84 },
      { x: 0.92, y: 0.92, rx: 0.8, ry: 0.72, color: '#282e3b', alpha: 0.8 },
      { x: 0.86, y: 0.1, rx: 0.68, ry: 0.58, color: '#465063', alpha: 0.48 },
    ],
  },
  {
    name: 'Mist',
    base: '#d6e0ee',
    swatch: ['#b3ccf0', '#cfcfeb'],
    blobs: [
      { x: 0.08, y: 0.92, rx: 0.86, ry: 0.74, color: '#b3ccf0', alpha: 0.86 },
      { x: 0.94, y: 0.16, rx: 0.84, ry: 0.74, color: '#cfcfeb', alpha: 0.82 },
      { x: 0.1, y: 0.06, rx: 0.78, ry: 0.64, color: '#eff4fa', alpha: 0.78 },
      { x: 0.92, y: 0.94, rx: 0.74, ry: 0.68, color: '#bbc8de', alpha: 0.72 },
    ],
  },
  {
    name: 'Linen',
    base: '#e0d7ca',
    swatch: ['#e3c4b8', '#eed0b2'],
    blobs: [
      { x: 0.08, y: 0.92, rx: 0.86, ry: 0.74, color: '#e3c4b8', alpha: 0.84 },
      { x: 0.94, y: 0.12, rx: 0.84, ry: 0.72, color: '#eed0b2', alpha: 0.84 },
      { x: 0.1, y: 0.08, rx: 0.76, ry: 0.64, color: '#f4ede2', alpha: 0.8 },
      { x: 0.92, y: 0.94, rx: 0.74, ry: 0.68, color: '#ccbba6', alpha: 0.72 },
    ],
  },
];

// Shared logical stage resolution so Capture screen and Annotation editor match 1:1 in size.
export const DESKTOP_W = 820;
export const DESKTOP_H = 496;

export interface SnapTarget {
  id: string;
  label: string;
  rect: Rect;
}

// Ordered innermost-first so hover/click snaps to inner panes first, matching src/selector.rs.
export const DESKTOP_SNAP_TARGETS: SnapTarget[] = [
  { id: 'docs-table', label: 'Benchmark table pane', rect: { x: 48, y: 140, w: 468, h: 196 } },
  { id: 'docs-win', label: 'Enquadre Docs window', rect: { x: 30, y: 56, w: 504, h: 356 } },
  { id: 'term-body', label: 'Terminal pane', rect: { x: 560, y: 118, w: 222, h: 204 } },
  { id: 'term-win', label: 'settings.txt window', rect: { x: 552, y: 86, w: 238, h: 244 } },
];

export const DEFAULT_CAPTURE_RECT: Rect = { x: 48, y: 140, w: 468, h: 196 };

export interface DesktopOcrRegion {
  rect: Rect;
  text: string;
}

// Text lines painted onto the mock desktop so OCR extracts what is actually inside a capture.
export const DESKTOP_OCR_REGIONS: DesktopOcrRegion[] = [
  { rect: { x: 48, y: 100, w: 300, h: 28 }, text: 'Windows capture latency (0.1.9)' },
  { rect: { x: 48, y: 140, w: 468, h: 32 }, text: 'Tool | Capture | First press | Idle RAM' },
  { rect: { x: 48, y: 174, w: 468, h: 32 }, text: 'enquadre 0.1.9 | 64.8 ms | 93.4 ms | 1.2 MiB' },
  { rect: { x: 48, y: 208, w: 468, h: 32 }, text: 'ksnip 1.10 | 120.6 ms | 372.4 ms | 10.0 MiB' },
  { rect: { x: 48, y: 242, w: 468, h: 32 }, text: 'Snipaste 2.11 | 135.6 ms | 283.1 ms | 18.2 MiB' },
  { rect: { x: 48, y: 276, w: 468, h: 32 }, text: 'Flameshot 15.0 | 136.1 ms | 162.8 ms | 6.0 MiB' },
  { rect: { x: 48, y: 310, w: 468, h: 26 }, text: 'ShareX 22.5 | 194.1 ms | 653.9 ms | 29.6 MiB' },
  { rect: { x: 562, y: 132, w: 218, h: 24 }, text: 'shortcut Ctrl+PrtSc' },
  { rect: { x: 562, y: 158, w: 218, h: 24 }, text: 'snap_windows true' },
  { rect: { x: 562, y: 184, w: 218, h: 24 }, text: 'magnifier true' },
  { rect: { x: 562, y: 210, w: 218, h: 24 }, text: 'ocr_engine system' },
  { rect: { x: 562, y: 236, w: 218, h: 24 }, text: 'after upload.sh {file}' },
];

export function extractOcrForRect(captureRect: Rect): string {
  const lines = DESKTOP_OCR_REGIONS.filter((region) => {
    const ix = Math.max(captureRect.x, region.rect.x);
    const iy = Math.max(captureRect.y, region.rect.y);
    const rx = Math.min(captureRect.x + captureRect.w, region.rect.x + region.rect.w);
    const ry = Math.min(captureRect.y + captureRect.h, region.rect.y + region.rect.h);
    return rx - ix > 20 && ry - iy > 8;
  }).map((r) => r.text);
  return lines.length > 0 ? lines.join('\n') : 'enquadre 0.1.9 | 64.8 ms | 1.2 MiB idle';
}

export function isLightColor(hex: string): boolean {
  const clean = hex.replace('#', '');
  const r = parseInt(clean.slice(0, 2), 16) || 0;
  const g = parseInt(clean.slice(2, 4), 16) || 0;
  const b = parseInt(clean.slice(4, 6), 16) || 0;
  return r * 0.299 + g * 0.587 + b * 0.114 > 155;
}

export function markerOnRgb(r: number, g: number, b: number): string {
  return r * 0.299 + g * 0.587 + b * 0.114 > 140 ? '#000000' : '#ffffff';
}

function roundRectPath(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  r: number
) {
  const radius = Math.max(0, Math.min(r, w / 2, h / 2));
  ctx.beginPath();
  ctx.moveTo(x + radius, y);
  ctx.arcTo(x + w, y, x + w, y + h, radius);
  ctx.arcTo(x + w, y + h, x, y + h, radius);
  ctx.arcTo(x, y + h, x, y, radius);
  ctx.arcTo(x, y, x + w, y, radius);
  ctx.closePath();
}

// Draws the crisp frozen desktop scene at logical (DESKTOP_W x DESKTOP_H) * scale onto a canvas.
// Having a real bitmap lets the capture loupe sample real pixels and lets Edit crop real pixels.
export function paintMockDesktop(canvas: HTMLCanvasElement, scale = 2) {
  canvas.width = DESKTOP_W * scale;
  canvas.height = DESKTOP_H * scale;
  const ctx = canvas.getContext('2d');
  if (!ctx) return;

  ctx.save();
  ctx.scale(scale, scale);

  // Subtle dark desktop wallpaper matching enquadre's own burgundy-charcoal surface.
  const bg = ctx.createRadialGradient(DESKTOP_W * 0.48, DESKTOP_H * 0.42, 40, DESKTOP_W * 0.5, DESKTOP_H * 0.5, 560);
  bg.addColorStop(0, '#361a27');
  bg.addColorStop(0.55, '#22141c');
  bg.addColorStop(1, '#161318');
  ctx.fillStyle = bg;
  ctx.fillRect(0, 0, DESKTOP_W, DESKTOP_H);

  // Subtle dot grid wallpaper texture so the 11x11 pixel loupe shows crisp pixels everywhere.
  ctx.fillStyle = 'rgba(255, 255, 255, 0.035)';
  for (let gx = 16; gx < DESKTOP_W; gx += 24) {
    for (let gy = 16; gy < DESKTOP_H - 34; gy += 24) {
      ctx.fillRect(gx, gy, 1.5, 1.5);
    }
  }

  // ---- Window 1: Light docs / benchmarks app window ----
  ctx.save();
  ctx.shadowColor = 'rgba(0, 0, 0, 0.45)';
  ctx.shadowBlur = 24;
  ctx.shadowOffsetY = 8;
  roundRectPath(ctx, 30, 56, 504, 356, 9);
  ctx.fillStyle = '#ffffff';
  ctx.fill();
  ctx.restore();

  ctx.save();
  roundRectPath(ctx, 30, 56, 504, 356, 9);
  ctx.clip();

  // Titlebar
  ctx.fillStyle = '#ececee';
  ctx.fillRect(30, 56, 504, 30);
  ctx.fillStyle = '#3f3f46';
  ctx.font = '500 12px Inter, system-ui, sans-serif';
  ctx.fillText('enquadre - Benchmarks', 44, 75);
  // Subtle Win32 caption glyphs on the right
  ctx.strokeStyle = '#71717a';
  ctx.lineWidth = 1.2;
  ctx.beginPath();
  ctx.moveTo(466, 71);
  ctx.lineTo(476, 71);
  ctx.stroke();
  ctx.strokeRect(490, 67, 9, 8);
  ctx.beginPath();
  ctx.moveTo(513, 67);
  ctx.lineTo(521, 75);
  ctx.moveTo(521, 67);
  ctx.lineTo(513, 75);
  ctx.stroke();

  // Window body heading
  ctx.fillStyle = '#18181b';
  ctx.font = '600 16px Inter, system-ui, sans-serif';
  ctx.fillText('Windows capture latency (0.1.9)', 48, 116);
  ctx.fillStyle = '#71717a';
  ctx.font = '400 11.5px Inter, system-ui, sans-serif';
  ctx.fillText('Ryzen 5 5600X · 239 Hz · Median of presses 2 to 21', 48, 132);

  // Inner snap-target table pane (x=48, y=140, w=468, h=196)
  roundRectPath(ctx, 48, 140, 468, 196, 7);
  ctx.fillStyle = '#ffffff';
  ctx.fill();
  ctx.strokeStyle = '#e4e1e5';
  ctx.lineWidth = 1;
  ctx.stroke();

  const rows: [string, string, string, string, boolean][] = [
    ['Tool', 'Capture', 'First press', 'Idle RAM', false],
    ['enquadre 0.1.9', '64.8 ms', '93.4 ms', '1.2 MiB', true],
    ['ksnip 1.10', '120.6 ms', '372.4 ms', '10.0 MiB', false],
    ['Snipaste 2.11', '135.6 ms', '283.1 ms', '18.2 MiB', false],
    ['Flameshot 15.0', '136.1 ms', '162.8 ms', '6.0 MiB', false],
    ['ShareX 22.5', '194.1 ms', '653.9 ms', '29.6 MiB', false],
  ];

  const rowH = 32.5;
  rows.forEach((row, idx) => {
    const ry = 140 + idx * rowH;
    if (idx === 0) {
      ctx.fillStyle = '#f2f0f2';
      ctx.fillRect(49, ry + 1, 466, rowH - 1);
    } else if (row[4]) {
      ctx.fillStyle = 'rgba(164, 52, 89, 0.06)';
      ctx.fillRect(49, ry, 466, rowH);
    }
    if (idx > 0) {
      ctx.fillStyle = '#ebe9ec';
      ctx.fillRect(49, ry, 466, 1);
    }

    ctx.font =
      idx === 0 || row[4]
        ? '600 12px Inter, system-ui, sans-serif'
        : '400 12px Inter, system-ui, sans-serif';
    ctx.fillStyle = row[4] ? '#8d264a' : idx === 0 ? '#3f3f46' : '#27272a';
    ctx.fillText(row[0], 62, ry + 20.5);

    ctx.font =
      idx === 0
        ? '600 11.5px Inter, system-ui, sans-serif'
        : '500 11.5px "Ioskeley Mono", monospace';
    ctx.fillStyle = row[4] ? '#a43459' : idx === 0 ? '#52525b' : '#3f3f46';
    ctx.fillText(row[1], 224, ry + 20.5);
    ctx.fillText(row[2], 314, ry + 20.5);
    ctx.fillText(row[3], 420, ry + 20.5);
  });

  // Bottom status line inside docs window
  ctx.fillStyle = '#71717a';
  ctx.font = '400 11px Inter, system-ui, sans-serif';
  ctx.fillText('Click any pane to snap, or drag a custom region.', 48, 364);
  ctx.fillStyle = '#a43459';
  ctx.fillRect(48, 378, 130, 4);
  ctx.fillStyle = '#e4e1e5';
  ctx.fillRect(184, 378, 332, 4);
  ctx.restore();

  // ---- Window 2: Dark terminal / config window ----
  ctx.save();
  ctx.shadowColor = 'rgba(0, 0, 0, 0.5)';
  ctx.shadowBlur = 24;
  ctx.shadowOffsetY = 8;
  roundRectPath(ctx, 552, 86, 238, 244, 9);
  ctx.fillStyle = '#1c1c1f';
  ctx.fill();
  ctx.restore();

  ctx.save();
  roundRectPath(ctx, 552, 86, 238, 244, 9);
  ctx.clip();
  ctx.strokeStyle = 'rgba(128, 128, 138, 0.25)';
  ctx.lineWidth = 1;
  ctx.stroke();

  ctx.fillStyle = '#26262a';
  ctx.fillRect(552, 86, 238, 28);
  ctx.fillStyle = '#d4d4d8';
  ctx.font = '500 11.5px "Ioskeley Mono", monospace';
  ctx.fillText('settings.txt', 564, 104);

  // Inner pane background (x=560, y=118, w=222, h=204)
  roundRectPath(ctx, 560, 118, 222, 204, 6);
  ctx.fillStyle = '#141417';
  ctx.fill();

  const cfgLines: [string, string, boolean][] = [
    ['shortcut', 'Ctrl+PrtSc', false],
    ['snap_windows', 'true', true],
    ['magnifier', 'true', true],
    ['ocr_engine', 'system', false],
    ['after', 'upload.sh {file}', false],
    ['quick_copy', 'false', true],
  ];

  ctx.font = '400 11px "Ioskeley Mono", monospace';
  cfgLines.forEach(([k, v, isBool], i) => {
    const ly = 142 + i * 26;
    ctx.fillStyle = '#ababb4';
    ctx.fillText(k, 570, ly);
    const kw = ctx.measureText(k + ' ').width;
    ctx.fillStyle = isBool ? '#65d9b0' : '#e07a95';
    ctx.fillText(v, 570 + kw, ly);
  });

  // Mini tray hint at bottom of terminal pane
  ctx.fillStyle = '#55555f';
  ctx.font = '400 10px "Ioskeley Mono", monospace';
  ctx.fillText('# idle: 1.2 MiB (Win32 tray)', 570, 306);
  ctx.restore();

  // ---- Subtle OS taskbar at bottom of frozen desktop ----
  ctx.fillStyle = 'rgba(20, 20, 23, 0.9)';
  ctx.fillRect(0, DESKTOP_H - 30, DESKTOP_W, 30);
  ctx.fillStyle = 'rgba(255, 255, 255, 0.08)';
  ctx.fillRect(0, DESKTOP_H - 30, DESKTOP_W, 1);

  // Enquadre wine tray indicator in bottom-right corner of the desktop
  ctx.beginPath();
  ctx.arc(DESKTOP_W - 64, DESKTOP_H - 15, 4.5, 0, Math.PI * 2);
  ctx.fillStyle = '#e07a95';
  ctx.fill();
  ctx.fillStyle = '#ababb4';
  ctx.font = '500 10.5px "Ioskeley Mono", monospace';
  ctx.fillText('15:14', DESKTOP_W - 48, DESKTOP_H - 11.5);

  ctx.restore();
}

// Crops a logical Rect from the desktop canvas (at given scale) into a standalone capture canvas.
export function cropDesktopCanvas(
  desktop: HTMLCanvasElement,
  rect: Rect,
  scale = 2
): HTMLCanvasElement {
  const out = document.createElement('canvas');
  const sx = Math.max(0, Math.round(rect.x * scale));
  const sy = Math.max(0, Math.round(rect.y * scale));
  const sw = Math.max(24, Math.min(desktop.width - sx, Math.round(rect.w * scale)));
  const sh = Math.max(24, Math.min(desktop.height - sy, Math.round(rect.h * scale)));
  out.width = sw;
  out.height = sh;
  const ctx = out.getContext('2d');
  if (ctx) {
    ctx.drawImage(desktop, sx, sy, sw, sh, 0, 0, sw, sh);
  }
  return out;
}

// Applies flip + 90-degree turns matching src/render.rs::oriented.
function buildOrientedCanvas(source: HTMLCanvasElement, turns: number, flip: boolean): HTMLCanvasElement {
  const t = ((turns % 4) + 4) % 4;
  const odd = t % 2 === 1;
  const w = odd ? source.height : source.width;
  const h = odd ? source.width : source.height;
  const c = document.createElement('canvas');
  c.width = w;
  c.height = h;
  const ctx = c.getContext('2d');
  if (!ctx) return c;

  ctx.save();
  ctx.translate(w / 2, h / 2);
  ctx.rotate((t * Math.PI) / 2);
  if (flip) ctx.scale(-1, 1);
  ctx.drawImage(source, -source.width / 2, -source.height / 2);
  ctx.restore();
  return c;
}

// Mirrors src/render.rs::arrow_head and arrow().
function drawArrow(
  ctx: CanvasRenderingContext2D,
  from: Pt,
  to: Pt,
  color: string,
  width: number
) {
  const dx = to.x - from.x;
  const dy = to.y - from.y;
  const len = Math.hypot(dx, dy);
  if (len < 1) return;

  const head = Math.max(10, width * 4);
  const headLen = Math.min(head, len * 0.6);
  const half = head * 0.6 * (headLen / head);
  const cos = dx / len;
  const sin = dy / len;

  const shaftEnd = {
    x: to.x - cos * headLen * 0.8,
    y: to.y - sin * headLen * 0.8,
  };
  const base = {
    x: to.x - cos * headLen,
    y: to.y - sin * headLen,
  };

  ctx.save();
  ctx.strokeStyle = color;
  ctx.fillStyle = color;
  ctx.lineWidth = width;
  ctx.lineCap = 'round';
  ctx.lineJoin = 'round';

  ctx.beginPath();
  ctx.moveTo(from.x, from.y);
  ctx.lineTo(shaftEnd.x, shaftEnd.y);
  ctx.stroke();

  ctx.beginPath();
  ctx.moveTo(to.x, to.y);
  ctx.lineTo(base.x - sin * half, base.y + cos * half);
  ctx.lineTo(base.x + sin * half, base.y - cos * half);
  ctx.closePath();
  ctx.fill();
  ctx.lineWidth = Math.max(1, width / 3);
  ctx.stroke();
  ctx.restore();
}

// Reused scratch canvas so interactive/demo redaction never allocates canvases or stalls GPU with getImageData.
let redactScratchCanvas: HTMLCanvasElement | null = null;
function getRedactScratch(w: number, h: number): HTMLCanvasElement {
  if (!redactScratchCanvas) {
    redactScratchCanvas = document.createElement('canvas');
  }
  if (redactScratchCanvas.width !== w) redactScratchCanvas.width = w;
  if (redactScratchCanvas.height !== h) redactScratchCanvas.height = h;
  return redactScratchCanvas;
}

// Mirrors src/render.rs::redact (Pixelate, Blur, Black) with redaction_cell formula.
function drawRedact(
  ctx: CanvasRenderingContext2D,
  canvas: HTMLCanvasElement,
  rect: Rect,
  style: RedactStyle,
  strength: number
) {
  const x = Math.max(0, Math.round(rect.x));
  const y = Math.max(0, Math.round(rect.y));
  const w = Math.max(1, Math.min(canvas.width - x, Math.round(rect.w)));
  const h = Math.max(1, Math.min(canvas.height - y, Math.round(rect.h)));
  if (w <= 1 || h <= 1) return;

  if (style === 'black') {
    ctx.fillStyle = '#0e0e10';
    ctx.fillRect(x, y, w, h);
    return;
  }

  const longEdge = Math.max(canvas.width, canvas.height);
  const cell = Math.max(4, Math.round(longEdge * (0.008 + 0.03 * Math.max(0, Math.min(1, strength)))));

  if (style === 'pixelate') {
    // GPU-native bilinear downscale + nearest-neighbor upscale avoids synchronous getImageData readback stalls.
    const sw = Math.max(1, Math.ceil(w / cell));
    const sh = Math.max(1, Math.ceil(h / cell));
    const tiny = getRedactScratch(sw, sh);
    const tctx = tiny.getContext('2d');
    if (!tctx) return;
    tctx.filter = 'none';
    tctx.clearRect(0, 0, sw, sh);
    tctx.imageSmoothingEnabled = true;
    tctx.imageSmoothingQuality = 'low';
    tctx.drawImage(canvas, x, y, w, h, 0, 0, sw, sh);

    ctx.save();
    ctx.imageSmoothingEnabled = false;
    ctx.drawImage(tiny, 0, 0, sw, sh, x, y, w, h);
    ctx.restore();
    return;
  }

  // Blur: draw clipped region through reused scratch canvas with CSS blur filter.
  const tmp = getRedactScratch(w, h);
  const tctx = tmp.getContext('2d');
  if (!tctx) return;
  tctx.clearRect(0, 0, w, h);
  tctx.filter = `blur(${Math.max(3, Math.round(cell * 0.65))}px)`;
  tctx.drawImage(canvas, x, y, w, h, 0, 0, w, h);
  tctx.filter = 'none';
  ctx.save();
  ctx.beginPath();
  ctx.rect(x, y, w, h);
  ctx.clip();
  ctx.drawImage(tmp, x, y);
  ctx.restore();
}

export function drawShape(ctx: CanvasRenderingContext2D, canvas: HTMLCanvasElement, shape: Shape) {
  switch (shape.kind) {
    case 'pen': {
      if (shape.points.length < 2) return;
      ctx.save();
      ctx.strokeStyle = shape.color;
      ctx.lineWidth = shape.size;
      ctx.lineCap = 'round';
      ctx.lineJoin = 'round';
      ctx.beginPath();
      ctx.moveTo(shape.points[0].x, shape.points[0].y);
      for (let i = 1; i < shape.points.length; i++) {
        ctx.lineTo(shape.points[i].x, shape.points[i].y);
      }
      ctx.stroke();
      ctx.restore();
      return;
    }
    case 'arrow':
      drawArrow(ctx, shape.from, shape.to, shape.color, shape.size);
      return;
    case 'rectangle':
      ctx.save();
      ctx.strokeStyle = shape.color;
      ctx.lineWidth = shape.size;
      ctx.lineJoin = 'round';
      ctx.strokeRect(shape.rect.x, shape.rect.y, shape.rect.w, shape.rect.h);
      ctx.restore();
      return;
    case 'highlight':
      // Exact ShareX/enquadre 25% highlight opacity (63/255) from src/render.rs.
      ctx.save();
      ctx.globalAlpha = 63 / 255;
      ctx.fillStyle = shape.color;
      ctx.fillRect(shape.rect.x, shape.rect.y, shape.rect.w, shape.rect.h);
      ctx.restore();
      return;
    case 'spotlight': {
      // Exact 30% dim (77/255) outside box from src/render.rs.
      const { x, y, w, h } = shape.rect;
      if (w < 2 || h < 2) return;
      ctx.save();
      ctx.fillStyle = 'rgba(0, 0, 0, 0.302)';
      ctx.beginPath();
      ctx.rect(0, 0, canvas.width, canvas.height);
      ctx.rect(x, y, w, h);
      ctx.fill('evenodd');
      ctx.restore();
      return;
    }
    case 'redact':
      drawRedact(ctx, canvas, shape.rect, shape.style, shape.strength);
      return;
    case 'text': {
      if (!shape.text) return;
      const fontSize = Math.max(16, shape.size * 5.2);
      ctx.save();
      ctx.font = `600 ${fontSize}px Inter, system-ui, sans-serif`;
      ctx.fillStyle = shape.color;
      ctx.textBaseline = 'top';
      const lines = shape.text.split('\n');
      lines.forEach((line, idx) => {
        ctx.fillText(line, shape.at.x, shape.at.y + idx * fontSize * 1.25);
      });
      ctx.restore();
      return;
    }
    case 'step': {
      const radius = Math.max(14, shape.size * 3.8);
      ctx.save();
      ctx.beginPath();
      ctx.arc(shape.at.x, shape.at.y, radius, 0, Math.PI * 2);
      ctx.fillStyle = shape.color;
      ctx.fill();
      ctx.fillStyle = isLightColor(shape.color) ? '#1c1c1e' : '#ffffff';
      ctx.font = `700 ${Math.round(radius * 1.15)}px Inter, system-ui, sans-serif`;
      ctx.textAlign = 'center';
      ctx.textBaseline = 'middle';
      ctx.fillText(String(shape.number), shape.at.x, shape.at.y + 0.5);
      ctx.restore();
      return;
    }
  }
}

// Mirrors src/render.rs::frame: mesh gradient preset, rounded capture, and ambient/contact shadow.
function applyFrame(inner: HTMLCanvasElement, frame: FrameState): HTMLCanvasElement {
  const pad = Math.round(frame.padding * 2);
  const out = document.createElement('canvas');
  out.width = inner.width + pad * 2;
  out.height = inner.height + pad * 2;
  const ctx = out.getContext('2d');
  if (!ctx) return out;

  if (frame.background !== 'none') {
    const preset = FRAME_PRESETS[frame.background.preset] ?? FRAME_PRESETS[0];
    ctx.fillStyle = preset.base;
    ctx.fillRect(0, 0, out.width, out.height);

    for (const blob of preset.blobs) {
      const cx = blob.x * out.width;
      const cy = blob.y * out.height;
      const rx = blob.rx * out.width;
      const ry = blob.ry * out.height;
      ctx.save();
      ctx.translate(cx, cy);
      ctx.scale(1, ry / Math.max(1, rx));
      const grad = ctx.createRadialGradient(0, 0, 0, 0, 0, rx);
      grad.addColorStop(0, blob.color);
      grad.addColorStop(1, 'rgba(0,0,0,0)');
      ctx.globalAlpha = blob.alpha;
      ctx.fillStyle = grad;
      ctx.beginPath();
      ctx.arc(0, 0, rx, 0, Math.PI * 2);
      ctx.fill();
      ctx.restore();
    }
  }

  const rad = frame.radius * 2;
  if (frame.shadow) {
    ctx.save();
    ctx.shadowColor = 'rgba(0, 0, 0, 0.36)';
    ctx.shadowBlur = 34;
    ctx.shadowOffsetY = 14;
    roundRectPath(ctx, pad, pad, inner.width, inner.height, rad);
    ctx.fillStyle = '#000000';
    ctx.fill();
    ctx.restore();
  }

  ctx.save();
  roundRectPath(ctx, pad, pad, inner.width, inner.height, rad);
  ctx.clip();
  ctx.drawImage(inner, pad, pad);
  ctx.restore();

  return out;
}

export function getOrientedSize(sourceW: number, sourceH: number, turns: number): { w: number; h: number } {
  const t = ((turns % 4) + 4) % 4;
  return t % 2 === 1 ? { w: sourceH, h: sourceW } : { w: sourceW, h: sourceH };
}

function rotatePointCW(p: Pt, h: number): Pt {
  return { x: h - p.y, y: p.x };
}

function rotateRectCW(r: Rect, h: number): Rect {
  return { x: h - (r.y + r.h), y: r.x, w: r.h, h: r.w };
}

function flipPointH(p: Pt, w: number): Pt {
  return { x: w - p.x, y: p.y };
}

function flipRectH(r: Rect, w: number): Rect {
  return { x: w - (r.x + r.w), y: r.y, w: r.w, h: r.h };
}

function transformShape(shape: Shape, mapPt: (p: Pt) => Pt, mapRect: (r: Rect) => Rect): Shape {
  switch (shape.kind) {
    case 'pen':
      return { ...shape, points: shape.points.map(mapPt) };
    case 'arrow':
      return { ...shape, from: mapPt(shape.from), to: mapPt(shape.to) };
    case 'rectangle':
    case 'highlight':
    case 'redact':
    case 'spotlight':
      return { ...shape, rect: mapRect(shape.rect) };
    case 'text':
    case 'step':
      return { ...shape, at: mapPt(shape.at) };
  }
}

// Mirrors src/edit.rs::Document::rotate and keeps shapes + crop aligned in oriented space.
export function rotateDocClockwise(doc: EditorDoc, sourceW: number, sourceH: number): EditorDoc {
  const { h } = getOrientedSize(sourceW, sourceH, doc.turns);
  return {
    ...doc,
    turns: (doc.turns + 1) % 4,
    crop: doc.crop ? rotateRectCW(doc.crop, h) : null,
    shapes: doc.shapes.map((s) => transformShape(s, (p) => rotatePointCW(p, h), (r) => rotateRectCW(r, h))),
  };
}

// Mirrors src/edit.rs::Document::flip and keeps shapes + crop aligned in oriented space.
export function flipDocHorizontal(doc: EditorDoc, sourceW: number, sourceH: number): EditorDoc {
  const { w } = getOrientedSize(sourceW, sourceH, doc.turns);
  const nextTurns = doc.turns % 2 === 1 ? (doc.turns + 2) % 4 : doc.turns;
  return {
    ...doc,
    flip: !doc.flip,
    turns: nextTurns,
    crop: doc.crop ? flipRectH(doc.crop, w) : null,
    shapes: doc.shapes.map((s) => transformShape(s, (p) => flipPointH(p, w), (r) => flipRectH(r, w))),
  };
}

// Restores unrotated, unflipped, uncropped orientation while mapping shapes back onto the same source pixels.
export function resetDocOrientationAndCrop(doc: EditorDoc, sourceW: number, sourceH: number): EditorDoc {
  let shapes = doc.shapes;
  let turns = ((doc.turns % 4) + 4) % 4;
  // Undo clockwise turns first (since buildOrientedCanvas applies flip then rotate).
  while (turns !== 0) {
    const { h } = getOrientedSize(sourceW, sourceH, turns);
    shapes = shapes.map((s) => transformShape(s, (p) => rotatePointCW(p, h), (r) => rotateRectCW(r, h)));
    turns = (turns + 1) % 4;
  }
  if (doc.flip) {
    shapes = shapes.map((s) => transformShape(s, (p) => flipPointH(p, sourceW), (r) => flipRectH(r, sourceW)));
  }
  return {
    ...doc,
    turns: 0,
    flip: false,
    crop: null,
    shapes,
  };
}

// Composes the full editor output image (matching src/render.rs::compose).
// When applyCrop is false (active Crop tool), returns the whole oriented image so repeated crops
// operate directly in oriented source coordinates like src/edit.rs::render(uncropped = true).
export function composeDocument(
  source: HTMLCanvasElement,
  doc: EditorDoc,
  includeFrame: boolean,
  applyCrop = true
): HTMLCanvasElement {
  const work = buildOrientedCanvas(source, doc.turns, doc.flip);
  const ctx = work.getContext('2d');
  if (ctx) {
    for (const shape of doc.shapes) {
      drawShape(ctx, work, shape);
    }
  }

  let cropped = work;
  if (applyCrop && doc.crop) {
    const cx = Math.max(0, Math.round(doc.crop.x));
    const cy = Math.max(0, Math.round(doc.crop.y));
    const cw = Math.max(16, Math.min(work.width - cx, Math.round(doc.crop.w)));
    const ch = Math.max(16, Math.min(work.height - cy, Math.round(doc.crop.h)));
    const out = document.createElement('canvas');
    out.width = cw;
    out.height = ch;
    const octx = out.getContext('2d');
    if (octx) {
      octx.drawImage(work, cx, cy, cw, ch, 0, 0, cw, ch);
    }
    cropped = out;
  }

  if (includeFrame && doc.frame.enabled) {
    return applyFrame(cropped, doc.frame);
  }
  return cropped;
}

export function getShapeBounds(shape: Shape): Rect {
  switch (shape.kind) {
    case 'pen': {
      let minX = Infinity,
        minY = Infinity,
        maxX = -Infinity,
        maxY = -Infinity;
      for (const p of shape.points) {
        if (p.x < minX) minX = p.x;
        if (p.y < minY) minY = p.y;
        if (p.x > maxX) maxX = p.x;
        if (p.y > maxY) maxY = p.y;
      }
      const pad = Math.max(6, shape.size);
      return { x: minX - pad, y: minY - pad, w: maxX - minX + pad * 2, h: maxY - minY + pad * 2 };
    }
    case 'arrow': {
      const x = Math.min(shape.from.x, shape.to.x) - 12;
      const y = Math.min(shape.from.y, shape.to.y) - 12;
      const w = Math.abs(shape.to.x - shape.from.x) + 24;
      const h = Math.abs(shape.to.y - shape.from.y) + 24;
      return { x, y, w, h };
    }
    case 'rectangle':
    case 'highlight':
    case 'redact':
    case 'spotlight':
      return shape.rect;
    case 'text': {
      const fontSize = Math.max(16, shape.size * 5.2);
      const lines = shape.text.split('\n');
      const maxChars = Math.max(1, ...lines.map((l) => l.length));
      return {
        x: shape.at.x - 4,
        y: shape.at.y - 4,
        w: maxChars * fontSize * 0.58 + 12,
        h: lines.length * fontSize * 1.25 + 8,
      };
    }
    case 'step': {
      const r = Math.max(14, shape.size * 3.8);
      return { x: shape.at.x - r, y: shape.at.y - r, w: r * 2, h: r * 2 };
    }
  }
}

export function hitTestShapes(shapes: Shape[], pt: Pt): number | null {
  for (let i = shapes.length - 1; i >= 0; i--) {
    const b = getShapeBounds(shapes[i]);
    if (pt.x >= b.x - 8 && pt.x <= b.x + b.w + 8 && pt.y >= b.y - 8 && pt.y <= b.y + b.h + 8) {
      return i;
    }
  }
  return null;
}

export function offsetShape(shape: Shape, dx: number, dy: number): Shape {
  switch (shape.kind) {
    case 'pen':
      return { ...shape, points: shape.points.map((p) => ({ x: p.x + dx, y: p.y + dy })) };
    case 'arrow':
      return {
        ...shape,
        from: { x: shape.from.x + dx, y: shape.from.y + dy },
        to: { x: shape.to.x + dx, y: shape.to.y + dy },
      };
    case 'rectangle':
    case 'highlight':
    case 'redact':
    case 'spotlight':
      return { ...shape, rect: { ...shape.rect, x: shape.rect.x + dx, y: shape.rect.y + dy } };
    case 'text':
    case 'step':
      return { ...shape, at: { x: shape.at.x + dx, y: shape.at.y + dy } };
  }
}
