'use client';

import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  CROP_ASPECTS,
  DEFAULT_CAPTURE_RECT,
  DESKTOP_H,
  DESKTOP_SNAP_TARGETS,
  DESKTOP_W,
  EDITOR_COLORS,
  EDITOR_TOOLS,
  FRAME_PRESETS,
  composeDocument,
  cropDesktopCanvas,
  drawShape,
  extractOcrForRect,
  flipDocHorizontal,
  getOrientedSize,
  getShapeBounds,
  hitTestShapes,
  isLightColor,
  offsetShape,
  paintMockDesktop,
  resetDocOrientationAndCrop,
  rotateDocClockwise,
  type EditorDoc,
  type EditorTool,
  type ExportFormat,
  type Pt,
  type Rect,
  type RedactStyle,
  type Shape,
} from '@/lib/site/enquadreEngine';

const DESKTOP_SCALE = 2;

type DemoHoverTarget = 'copy' | 'edit' | 'step' | 'redact' | 'frame' | 'solstice' | 'ed-copy';

// Minimum-jerk velocity profile with slight front-loaded Fitts deceleration,
// matching natural human pointer acceleration and settle instead of linear glides.
function humanEase(t: number): number {
  const x = Math.max(0, Math.min(1, t));
  const u = Math.pow(x, 0.88);
  return u * u * u * (10 + u * (-15 + 6 * u));
}

// Organic quadratic Bezier pointer path with subtle lateral wrist arc.
function arcPt(from: Pt, to: Pt, t: number, bend = 0): Pt {
  const e = humanEase(t);
  const dx = to.x - from.x;
  const dy = to.y - from.y;
  const dist = Math.hypot(dx, dy);
  if (dist < 1 || bend === 0) {
    return { x: from.x + dx * e, y: from.y + dy * e };
  }
  const nx = -dy / dist;
  const ny = dx / dist;
  const cx = (from.x + to.x) * 0.5 + nx * bend;
  const cy = (from.y + to.y) * 0.5 + ny * bend;
  const inv = 1 - e;
  return {
    x: inv * inv * from.x + 2 * inv * e * cx + e * e * to.x,
    y: inv * inv * from.y + 2 * inv * e * cy + e * e * to.y,
  };
}

function measureRelRect(
  container: HTMLElement | null,
  el: HTMLElement | null | undefined
): Rect | null {
  if (!container || !el) return null;
  const cr = container.getBoundingClientRect();
  const er = el.getBoundingClientRect();
  if (er.width === 0 || er.height === 0) return null;
  return {
    x: er.left - cr.left - container.clientLeft,
    y: er.top - cr.top - container.clientTop,
    w: er.width,
    h: er.height,
  };
}

function isPtInRect(pt: Pt, rect: Rect | null): boolean {
  if (!rect) return false;
  return pt.x >= rect.x && pt.x <= rect.x + rect.w && pt.y >= rect.y && pt.y <= rect.y + rect.h;
}

function rectCenter(rect: Rect | null, fallback: Pt): Pt {
  if (!rect) return fallback;
  return { x: rect.x + rect.w / 2, y: rect.y + rect.h / 2 };
}

// Draws the capture dim overlay, full-brightness selection cutout, and #e07a95 outline on a lightweight
// canvas instead of repainting a 2400px DOM box-shadow during 60fps drags.
function paintCaptureOverlay(
  canvas: HTMLCanvasElement | null,
  stageW: number,
  stageH: number,
  overlayActive: boolean,
  rect: Rect | null,
  isHover: boolean
) {
  if (!canvas || stageW <= 0 || stageH <= 0) return;
  const dpr = typeof window !== 'undefined' ? Math.min(2, window.devicePixelRatio || 1) : 1;
  const pw = Math.max(1, Math.round(stageW * dpr));
  const ph = Math.max(1, Math.round(stageH * dpr));
  if (canvas.width !== pw) canvas.width = pw;
  if (canvas.height !== ph) canvas.height = ph;

  const ctx = canvas.getContext('2d');
  if (!ctx) return;

  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.clearRect(0, 0, stageW, stageH);
  if (!overlayActive) return;

  ctx.fillStyle = 'rgba(0, 0, 0, 0.22)';
  ctx.fillRect(0, 0, stageW, stageH);

  if (rect && (rect.w >= 1 || rect.h >= 1)) {
    const rx = Math.round(rect.x);
    const ry = Math.round(rect.y);
    const rw = Math.round(rect.w);
    const rh = Math.round(rect.h);
    ctx.clearRect(rx, ry, rw, rh);
    if (isHover) {
      ctx.fillStyle = 'rgba(224, 122, 149, 0.04)';
      ctx.fillRect(rx, ry, rw, rh);
      ctx.strokeStyle = 'rgba(224, 122, 149, 0.92)';
      ctx.lineWidth = 1;
      ctx.strokeRect(rx + 0.5, ry + 0.5, Math.max(0, rw - 1), Math.max(0, rh - 1));
    } else {
      ctx.strokeStyle = '#e07a95';
      ctx.lineWidth = 1.5;
      ctx.strokeRect(rx + 0.75, ry + 0.75, Math.max(0, rw - 1.5), Math.max(0, rh - 1.5));
    }
  }
}

function hitSnapTarget(pt: Pt) {
  for (const target of DESKTOP_SNAP_TARGETS) {
    const r = target.rect;
    if (pt.x >= r.x && pt.x <= r.x + r.w && pt.y >= r.y && pt.y <= r.y + r.h) {
      return target;
    }
  }
  return null;
}

function AppIcon({ name, size = 16, className = '' }: { name: string; size?: number; className?: string }) {
  return (
    <span
      className={`app-ic ${className}`.trim()}
      aria-hidden="true"
      style={{
        width: size,
        height: size,
        WebkitMaskImage: `url(/app-icons/${name})`,
        maskImage: `url(/app-icons/${name})`,
      }}
    />
  );
}

function DemoCursor({
  cursorRef,
  kind,
  clicking,
  visible,
}: {
  cursorRef: React.RefObject<HTMLDivElement | null>;
  kind: 'arrow' | 'crosshair';
  clicking: boolean;
  visible: boolean;
}) {
  return (
    <div
      ref={cursorRef}
      className={`enq-demo-cursor${visible ? ' is-visible' : ''}${clicking ? ' is-clicking' : ''}${kind === 'crosshair' ? ' is-crosshair' : ''}`}
      aria-hidden="true"
    >
      {kind === 'crosshair' ? (
        <svg width="24" height="24" viewBox="0 0 24 24" fill="none">
          <line x1="12" y1="2" x2="12" y2="9" stroke="#131315" strokeWidth="3.4" strokeLinecap="round" />
          <line x1="12" y1="15" x2="12" y2="22" stroke="#131315" strokeWidth="3.4" strokeLinecap="round" />
          <line x1="2" y1="12" x2="9" y2="12" stroke="#131315" strokeWidth="3.4" strokeLinecap="round" />
          <line x1="15" y1="12" x2="22" y2="12" stroke="#131315" strokeWidth="3.4" strokeLinecap="round" />
          <line x1="12" y1="2" x2="12" y2="9" stroke="#fafafa" strokeWidth="1.6" strokeLinecap="round" />
          <line x1="12" y1="15" x2="12" y2="22" stroke="#fafafa" strokeWidth="1.6" strokeLinecap="round" />
          <line x1="2" y1="12" x2="9" y2="12" stroke="#fafafa" strokeWidth="1.6" strokeLinecap="round" />
          <line x1="15" y1="12" x2="22" y2="12" stroke="#fafafa" strokeWidth="1.6" strokeLinecap="round" />
          <circle cx="12" cy="12" r="1.6" fill="#e07a95" />
        </svg>
      ) : (
        <svg width="22" height="24" viewBox="0 0 22 24" fill="none">
          <path
            d="M4.2 3.6L4.2 19.8L8.5 15.8L11.5 22.2L14.1 21L11.1 14.7L17 14.5L4.2 3.6Z"
            fill="rgba(0, 0, 0, 0.45)"
          />
          <path
            d="M3 2L3 18.2L7.3 14.2L10.3 20.6L12.9 19.4L9.9 13.1L15.8 12.9L3 2Z"
            fill="#141417"
            stroke="#fafafa"
            strokeWidth="1.6"
            strokeLinejoin="round"
          />
        </svg>
      )}
      <span className="enq-demo-ripple" />
    </div>
  );
}

function defaultDoc(): EditorDoc {
  return {
    shapes: [],
    turns: 0,
    flip: false,
    crop: null,
    frame: {
      enabled: false,
      background: { preset: 4 },
      padding: 24,
      radius: 12,
      shadow: true,
    },
  };
}

// Completed showcase doc used when prefers-reduced-motion disables the loop.
function settledEditorShowcaseDoc(): EditorDoc {
  return {
    shapes: [
      {
        id: 'demo-arrow',
        kind: 'arrow',
        from: { x: 580, y: 278 },
        to: { x: 448, y: 112 },
        color: '#ff3b30',
        size: 4.2,
      },
      {
        id: 'demo-step',
        kind: 'step',
        at: { x: 714, y: 108 },
        number: 1,
        color: '#ff3b30',
        size: 3,
      },
      {
        id: 'demo-redact',
        kind: 'redact',
        rect: { x: 26, y: 324, w: 884, h: 56 },
        style: 'pixelate',
        strength: 0.55,
      },
    ],
    turns: 0,
    flip: false,
    crop: null,
    frame: {
      enabled: true,
      background: { preset: 4 },
      padding: 24,
      radius: 12,
      shadow: true,
    },
  };
}

function makeShapeId() {
  return `s-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 7)}`;
}

// Mirrors src/chrome.rs::place_bar: right-aligned under selection, flipping inside bottom edge when needed.
function placeActionBar(sel: Rect, barW: number, barH: number, stageW: number, stageH: number) {
  const gap = 8;
  const x = Math.max(8, Math.min(sel.x + sel.w - barW, stageW - barW - 8));
  const y =
    sel.y + sel.h + gap + barH <= stageH - 8
      ? Math.max(8, sel.y + sel.h + gap)
      : Math.max(8, Math.min(sel.y + sel.h - gap - barH, stageH - barH - 8));
  return { x, y };
}

export function CaptureDemo() {
  const [mode, setMode] = useState<'capture' | 'editor'>('capture');
  const [autoPlaying, setAutoPlaying] = useState(true);
  const [demoCursorKind, setDemoCursorKind] = useState<'arrow' | 'crosshair'>('arrow');
  const [demoClicking, setDemoClicking] = useState(false);
  const [demoOverlayActive, setDemoOverlayActive] = useState(false);
  const [demoDragging, setDemoDragging] = useState(false);
  const [demoShortcutBadge, setDemoShortcutBadge] = useState(false);
  const [demoHoverEl, setDemoHoverEl] = useState<DemoHoverTarget | null>(null);
  const [demoActiveEl, setDemoActiveEl] = useState<DemoHoverTarget | null>(null);

  const captureCursorRef = useRef<HTMLDivElement | null>(null);
  const editorCursorRef = useRef<HTMLDivElement | null>(null);
  const copyBarBtnRef = useRef<HTMLButtonElement | null>(null);
  const editBarBtnRef = useRef<HTMLButtonElement | null>(null);
  const editorWindowRef = useRef<HTMLDivElement | null>(null);
  const editorCopyBtnRef = useRef<HTMLButtonElement | null>(null);
  const solsticeBtnRef = useRef<HTMLButtonElement | null>(null);
  const toolBtnRefs = useRef<Partial<Record<EditorTool, HTMLButtonElement | null>>>({});
  const viewportRef = useRef<HTMLDivElement | null>(null);
  const captureOverlayRef = useRef<HTMLCanvasElement | null>(null);
  const sizeBadgeRef = useRef<HTMLDivElement | null>(null);
  const sizeBadgeTextRef = useRef<HTMLSpanElement | null>(null);
  const handoffCursorRef = useRef<{ nx: number; ny: number } | null>(null);
  const liveDemoDocRef = useRef<EditorDoc | null>(null);
  const liveBaseCanvasRef = useRef<HTMLCanvasElement | null>(null);
  const demoInViewRef = useRef(true);
  const demoVisibleRef = useRef(true);
  const visibilityListenersRef = useRef<Set<(visible: boolean) => void>>(new Set());

  // ---- Offscreen 2x frozen desktop bitmap + visible capture canvas ----
  const desktopBitmapRef = useRef<HTMLCanvasElement | null>(null);
  const captureViewRef = useRef<HTMLCanvasElement | null>(null);
  const captureStageRef = useRef<HTMLDivElement | null>(null);
  const actionBarRef = useRef<HTMLDivElement | null>(null);

  // ---- Capture screen state (mirrors src/selector.rs) ----
  const [snapEnabled, setSnapEnabled] = useState(true);
  const [captureRect, setCaptureRect] = useState<Rect>(DEFAULT_CAPTURE_RECT);
  const [lastCaptureRect, setLastCaptureRect] = useState<Rect>(DEFAULT_CAPTURE_RECT);
  const [selected, setSelected] = useState(false);
  const [hoverTarget, setHoverTarget] = useState<Rect | null>(null);
  const [dragStart, setDragStart] = useState<Pt | null>(null);
  const [stageDims, setStageDims] = useState({ w: DESKTOP_W, h: DESKTOP_H, barW: 266, barH: 40 });
  const [captureFeedback, setCaptureFeedback] = useState<string | null>(null);
  const captureTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  // ---- Real GPUI Editor state (mirrors src/editor_ui.rs) ----
  const capturedCanvasRef = useRef<HTMLCanvasElement | null>(null);
  const editorCanvasRef = useRef<HTMLCanvasElement | null>(null);
  const [captureSourceRect, setCaptureSourceRect] = useState<Rect>(DEFAULT_CAPTURE_RECT);
  const [doc, setDoc] = useState<EditorDoc>(defaultDoc);
  const [history, setHistory] = useState<EditorDoc[]>([]);
  const [future, setFuture] = useState<EditorDoc[]>([]);
  const [tool, setTool] = useState<EditorTool>('arrow');
  const [color, setColor] = useState<string>(EDITOR_COLORS[0]);
  const [size, setSize] = useState<number>(3);
  const [redactStyle, setRedactStyle] = useState<RedactStyle>('pixelate');
  const [redactStrength, setRedactStrength] = useState<number>(0.55);
  const [selectedIdx, setSelectedIdx] = useState<number | null>(null);
  const [zoom, setZoom] = useState<number | null>(null);
  const [format, setFormat] = useState<ExportFormat>('png');
  const [jpegQuality, setJpegQuality] = useState<number>(90);
  const [formatMenuOpen, setFormatMenuOpen] = useState(false);
  const [shortcutsOpen, setShortcutsOpen] = useState(false);
  const [editorCopyState, setEditorCopyState] = useState<'idle' | 'copied'>('idle');
  const [headerNotice, setHeaderNotice] = useState<string | null>(null);
  const [outputDims, setOutputDims] = useState({
    w: DEFAULT_CAPTURE_RECT.w * DESKTOP_SCALE,
    h: DEFAULT_CAPTURE_RECT.h * DESKTOP_SCALE,
  });
  const [cropAspectIdx, setCropAspectIdx] = useState(0);
  const [draftCrop, setDraftCrop] = useState<Rect | null>(null);
  const [typingText, setTypingText] = useState<{ at: Pt; value: string } | null>(null);
  const editorDragRef = useRef<
    | null
    | { kind: 'create'; start: Pt; shapeId: string }
    | { kind: 'move'; idx: number; last: Pt; baseDoc: EditorDoc }
    | { kind: 'crop'; start: Pt }
  >(null);
  const editorTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const noticeTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  // Respect prefers-reduced-motion: show settled showcase frame instead of looping animation.
  useEffect(() => {
    if (typeof window === 'undefined') return;
    if (window.matchMedia('(prefers-reduced-motion: reduce)').matches) {
      setAutoPlaying(false);
      setDemoOverlayActive(true);
      setSelected(true);
      setCaptureRect(DEFAULT_CAPTURE_RECT);
      setDoc(settledEditorShowcaseDoc());
      setTool('frame');
    }
  }, []);

  // Pause demo animation loops completely when scrolled off-screen or while the browser tab is hidden.
  useEffect(() => {
    if (typeof window === 'undefined') return;
    const syncVisibility = () => {
      const next = demoInViewRef.current && !document.hidden;
      if (next === demoVisibleRef.current) return;
      demoVisibleRef.current = next;
      visibilityListenersRef.current.forEach((fn) => fn(next));
    };

    const el = viewportRef.current;
    let observer: IntersectionObserver | null = null;
    if (el && typeof IntersectionObserver !== 'undefined') {
      observer = new IntersectionObserver(
        (entries) => {
          demoInViewRef.current = entries.some((entry) => entry.isIntersecting);
          syncVisibility();
        },
        { threshold: 0.05 }
      );
      observer.observe(el);
    }

    document.addEventListener('visibilitychange', syncVisibility);
    return () => {
      observer?.disconnect();
      document.removeEventListener('visibilitychange', syncVisibility);
    };
  }, []);

  // Paint the frozen desktop bitmap once on mount and prepare the initial capture bitmap.
  useEffect(() => {
    const offscreen = document.createElement('canvas');
    paintMockDesktop(offscreen, DESKTOP_SCALE);
    desktopBitmapRef.current = offscreen;

    if (captureViewRef.current) {
      captureViewRef.current.width = offscreen.width;
      captureViewRef.current.height = offscreen.height;
      const ctx = captureViewRef.current.getContext('2d');
      ctx?.drawImage(offscreen, 0, 0);
    }

    if (!capturedCanvasRef.current) {
      capturedCanvasRef.current = cropDesktopCanvas(offscreen, DEFAULT_CAPTURE_RECT, DESKTOP_SCALE);
    }
  }, []);

  // Re-paint visible capture canvas when returning from editor mode.
  useEffect(() => {
    if (mode !== 'capture') return;
    const offscreen = desktopBitmapRef.current;
    const view = captureViewRef.current;
    if (!offscreen || !view) return;
    view.width = offscreen.width;
    view.height = offscreen.height;
    const ctx = view.getContext('2d');
    ctx?.drawImage(offscreen, 0, 0);
  }, [mode]);

  // Measure real rendered capture stage and action bar widths so action bar placement never clips.
  useEffect(() => {
    if (mode !== 'capture') return;
    const stage = captureStageRef.current;
    if (!stage) return;

    const measure = () => {
      setStageDims((prev) => {
        const next = {
          w: stage.clientWidth || prev.w,
          h: stage.clientHeight || prev.h,
          barW: actionBarRef.current?.offsetWidth || prev.barW,
          barH: actionBarRef.current?.offsetHeight || prev.barH,
        };
        if (
          prev.w === next.w &&
          prev.h === next.h &&
          prev.barW === next.barW &&
          prev.barH === next.barH
        ) {
          return prev;
        }
        return next;
      });
    };

    measure();
    if (typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(measure);
    ro.observe(stage);
    if (actionBarRef.current) ro.observe(actionBarRef.current);
    return () => ro.disconnect();
  }, [mode, selected, dragStart, captureFeedback]);

  // Compose the real Editor canvas whenever document, source capture, or crop preview changes.
  useEffect(() => {
    if (mode !== 'editor') return;
    const source = capturedCanvasRef.current;
    const view = editorCanvasRef.current;
    if (!source || !view) return;

    const composed = composeDocument(source, doc, tool !== 'crop', tool !== 'crop');
    view.width = composed.width;
    view.height = composed.height;
    setOutputDims({ w: composed.width, h: composed.height });

    const ctx = view.getContext('2d');
    if (!ctx) return;
    ctx.clearRect(0, 0, view.width, view.height);
    ctx.drawImage(composed, 0, 0);

    // Selection bounding box & corner handles (exact #e07a95 wine accent from editor_ui.rs).
    if (selectedIdx !== null && doc.shapes[selectedIdx] && tool !== 'crop') {
      const b = getShapeBounds(doc.shapes[selectedIdx]);
      const padOff = doc.frame.enabled ? doc.frame.padding * 2 : 0;
      const cropOffX = doc.crop ? doc.crop.x : 0;
      const cropOffY = doc.crop ? doc.crop.y : 0;
      const bx = b.x - cropOffX + padOff;
      const by = b.y - cropOffY + padOff;

      ctx.save();
      ctx.strokeStyle = '#e07a95';
      ctx.lineWidth = 2;
      ctx.setLineDash([6, 4]);
      ctx.strokeRect(bx, by, b.w, b.h);
      ctx.setLineDash([]);
      const handles: [number, number][] = [
        [bx, by],
        [bx + b.w, by],
        [bx, by + b.h],
        [bx + b.w, by + b.h],
      ];
      for (const [hx, hy] of handles) {
        ctx.fillStyle = '#fafafa';
        ctx.strokeStyle = '#e07a95';
        ctx.lineWidth = 2;
        ctx.fillRect(hx - 4.5, hy - 4.5, 9, 9);
        ctx.strokeRect(hx - 4.5, hy - 4.5, 9, 9);
      }
      ctx.restore();
    }

    // Active crop preview overlay when Crop tool is selected.
    if (tool === 'crop' && draftCrop) {
      ctx.save();
      ctx.fillStyle = 'rgba(0, 0, 0, 0.55)';
      ctx.beginPath();
      ctx.rect(0, 0, view.width, view.height);
      ctx.rect(draftCrop.x, draftCrop.y, draftCrop.w, draftCrop.h);
      ctx.fill('evenodd');

      ctx.strokeStyle = '#e07a95';
      ctx.lineWidth = 2;
      ctx.strokeRect(draftCrop.x, draftCrop.y, draftCrop.w, draftCrop.h);
      ctx.restore();
    }
  }, [mode, doc, selectedIdx, tool, draftCrop]);

  const stopAutoDemo = useCallback(() => {
    if (liveDemoDocRef.current) {
      setDoc(liveDemoDocRef.current);
      liveDemoDocRef.current = null;
    }
    handoffCursorRef.current = null;
    setAutoPlaying(false);
    setDemoDragging(false);
    setHoverTarget(null);
    setDemoOverlayActive(true);
    setDemoClicking(false);
    setDemoShortcutBadge(false);
    setDemoHoverEl(null);
    setDemoActiveEl(null);
    setDemoCursorKind('arrow');
  }, []);

  // ---- Choreographed Capture screen phase (zero snap flashes, canvas dim overlay, cached bounds -> Editor) ----
  useEffect(() => {
    if (!autoPlaying || mode !== 'capture') return;
    if (
      typeof window !== 'undefined' &&
      window.matchMedia('(prefers-reduced-motion: reduce)').matches
    ) {
      return;
    }

    let rafId = 0;
    let cancelled = false;
    let pausedElapsed = 0;
    let startedAt = performance.now();
    let lastPhase = '';
    let lastCursorKind: 'arrow' | 'crosshair' = 'arrow';
    let lastHover: DemoHoverTarget | null = null;

    const dragOrigin: Pt = { x: DEFAULT_CAPTURE_RECT.x, y: DEFAULT_CAPTURE_RECT.y };
    const dragEnd: Pt = {
      x: DEFAULT_CAPTURE_RECT.x + DEFAULT_CAPTURE_RECT.w,
      y: DEFAULT_CAPTURE_RECT.y + DEFAULT_CAPTURE_RECT.h,
    };
    const restStart: Pt = { x: 688, y: 398 };
    const restDrift: Pt = { x: 672, y: 384 };

    // Cached stage and floating-bar geometry updated only on phase transitions and resize (zero per-frame reflow).
    const geom = {
      w: DESKTOP_W,
      h: DESKTOP_H,
      barRect: null as Rect | null,
      editRect: null as Rect | null,
      copyRect: null as Rect | null,
    };

    const refreshStageGeom = () => {
      const stage = captureStageRef.current;
      if (!stage) return;
      geom.w = stage.clientWidth || DESKTOP_W;
      geom.h = stage.clientHeight || DESKTOP_H;
      geom.barRect = measureRelRect(stage, actionBarRef.current);
      geom.editRect = measureRelRect(stage, editBarBtnRef.current);
      geom.copyRect = measureRelRect(stage, copyBarBtnRef.current);
    };

    const stagePoint = (lx: number, ly: number): Pt => ({
      x: (lx / DESKTOP_W) * geom.w,
      y: (ly / DESKTOP_H) * geom.h,
    });

    const setCursorPos = (pt: Pt) => {
      if (captureCursorRef.current) {
        captureCursorRef.current.style.transform = `translate3d(${pt.x.toFixed(1)}px, ${pt.y.toFixed(1)}px, 0)`;
      }
    };

    const syncCursorKind = (kind: 'arrow' | 'crosshair') => {
      if (kind !== lastCursorKind) {
        lastCursorKind = kind;
        setDemoCursorKind(kind);
      }
    };

    const syncHover = (next: DemoHoverTarget | null) => {
      if (next !== lastHover) {
        lastHover = next;
        setDemoHoverEl(next);
      }
    };

    refreshStageGeom();
    let ro: ResizeObserver | null = null;
    if (captureStageRef.current && typeof ResizeObserver !== 'undefined') {
      ro = new ResizeObserver(refreshStageGeom);
      ro.observe(captureStageRef.current);
    }

    // Reset capture stage cleanly before frame 0 so no stale square ever renders on mount or loop restart.
    setDemoOverlayActive(false);
    setDemoShortcutBadge(false);
    setDemoDragging(false);
    setSelected(false);
    setDragStart(null);
    setHoverTarget(null);
    setDemoHoverEl(null);
    setDemoActiveEl(null);
    setDemoClicking(false);
    setDemoCursorKind('arrow');
    paintCaptureOverlay(captureOverlayRef.current, geom.w, geom.h, false, null, false);
    setCursorPos(stagePoint(restStart.x, restStart.y));

    const tick = (now: number) => {
      if (cancelled || !demoVisibleRef.current) {
        rafId = 0;
        return;
      }
      const elapsed = now - startedAt;

      if (elapsed < 440) {
        // Clean un-dimmed desktop with pointer resting naturally before shortcut press.
        if (lastPhase !== 'idle') {
          lastPhase = 'idle';
          syncCursorKind('arrow');
        }
        const lp = arcPt(restStart, restDrift, elapsed / 440, 4);
        setCursorPos(stagePoint(lp.x, lp.y));
      } else if (elapsed < 1340) {
        // Ctrl+PrtSc activates dim overlay and crosshair glides directly to drag origin with zero window-snap flicker.
        if (lastPhase !== 'to-drag') {
          lastPhase = 'to-drag';
          setDemoOverlayActive(true);
          setDemoShortcutBadge(true);
          syncCursorKind('crosshair');
          paintCaptureOverlay(captureOverlayRef.current, geom.w, geom.h, true, null, false);
        }
        if (elapsed >= 1060 && lastPhase === 'to-drag') {
          lastPhase = 'to-drag-quiet';
          setDemoShortcutBadge(false);
        }
        const lp = arcPt(restDrift, dragOrigin, (elapsed - 440) / 900, 56);
        setCursorPos(stagePoint(lp.x, lp.y));
      } else if (elapsed < 1520) {
        // Brief natural human beat before pressing mouse button down.
        if (lastPhase !== 'prep-drag') {
          lastPhase = 'prep-drag';
          setDemoShortcutBadge(false);
        }
        setCursorPos(stagePoint(dragOrigin.x, dragOrigin.y));
      } else if (elapsed < 2780) {
        // Locked 60fps+ canvas overlay drag with zero DOM box-shadow repaint or layout thrashing.
        const lp = arcPt(dragOrigin, dragEnd, (elapsed - 1520) / 1260, -10);
        setCursorPos(stagePoint(lp.x, lp.y));

        const rx = Math.min(dragOrigin.x, lp.x);
        const ry = Math.min(dragOrigin.y, lp.y);
        const rw = Math.abs(lp.x - dragOrigin.x);
        const rh = Math.abs(lp.y - dragOrigin.y);
        const showBox = rw >= 4 || rh >= 4;

        if (showBox && lastPhase !== 'drag') {
          lastPhase = 'drag';
          setDemoDragging(true);
          syncCursorKind('crosshair');
        }

        const sxCur = geom.w / DESKTOP_W;
        const syCur = geom.h / DESKTOP_H;
        const box: Rect | null = showBox
          ? { x: rx * sxCur, y: ry * syCur, w: rw * sxCur, h: rh * syCur }
          : null;
        paintCaptureOverlay(captureOverlayRef.current, geom.w, geom.h, true, box, false);

        if (sizeBadgeRef.current && sizeBadgeTextRef.current) {
          if (box) {
            const bx = Math.max(8, Math.min(box.x - 1, geom.w - 92));
            const by = box.y >= 32 ? box.y - 30 : box.y + 6;
            sizeBadgeRef.current.style.display = '';
            sizeBadgeRef.current.style.transform = `translate3d(${bx.toFixed(1)}px, ${by.toFixed(1)}px, 0)`;
            sizeBadgeTextRef.current.textContent = `${Math.round(rw * DESKTOP_SCALE)} × ${Math.round(rh * DESKTOP_SCALE)}`;
          } else {
            sizeBadgeRef.current.style.display = 'none';
          }
        }
      } else if (elapsed < 3080) {
        // Release selection: commit exact rect once so the floating Copy/Save/Edit bar appears.
        if (lastPhase !== 'release') {
          lastPhase = 'release';
          setDemoDragging(false);
          setCaptureRect(DEFAULT_CAPTURE_RECT);
          setSelected(true);
        }
        setCursorPos(stagePoint(dragEnd.x, dragEnd.y));
      } else if (elapsed < 3940) {
        // Glide along a gentle arc directly to Edit using cached button coordinates.
        if (lastPhase !== 'to-edit') {
          lastPhase = 'to-edit';
          refreshStageGeom();
        }
        if (!geom.editRect && editBarBtnRef.current) {
          refreshStageGeom();
        }
        const from = stagePoint(dragEnd.x, dragEnd.y);
        const to = rectCenter(geom.editRect, stagePoint(478, 366));
        const pt = arcPt(from, to, (elapsed - 3080) / 860, -14);
        setCursorPos(pt);

        syncCursorKind(isPtInRect(pt, geom.barRect) ? 'arrow' : 'crosshair');
        syncHover(
          isPtInRect(pt, geom.editRect) ? 'edit' : isPtInRect(pt, geom.copyRect) ? 'copy' : null
        );
      } else if (elapsed < 4100) {
        if (lastPhase !== 'hover-edit') {
          lastPhase = 'hover-edit';
          syncCursorKind('arrow');
          syncHover('edit');
        }
        setCursorPos(rectCenter(geom.editRect, stagePoint(478, 366)));
      } else if (elapsed < 4280) {
        const pt = rectCenter(geom.editRect, stagePoint(478, 366));
        if (lastPhase !== 'click-edit') {
          lastPhase = 'click-edit';
          setDemoClicking(true);
          setDemoActiveEl('edit');
        }
        setCursorPos(pt);
      } else {
        // Seamless handoff into Annotation editor keeping the cursor at the exact clicked pixel.
        const pt = rectCenter(geom.editRect, stagePoint(478, 366));
        handoffCursorRef.current = {
          nx: pt.x / Math.max(1, geom.w),
          ny: pt.y / Math.max(1, geom.h),
        };
        if (desktopBitmapRef.current) {
          capturedCanvasRef.current = cropDesktopCanvas(
            desktopBitmapRef.current,
            DEFAULT_CAPTURE_RECT,
            DESKTOP_SCALE
          );
        }
        setCaptureSourceRect(DEFAULT_CAPTURE_RECT);
        setDoc(defaultDoc());
        setHistory([]);
        setFuture([]);
        setSelectedIdx(null);
        setDraftCrop(null);
        setTypingText(null);
        setZoom(null);
        setTool('arrow');
        setEditorCopyState('idle');
        setHeaderNotice(null);
        setDemoClicking(false);
        setDemoHoverEl(null);
        setDemoActiveEl(null);
        setMode('editor');
        return;
      }

      rafId = requestAnimationFrame(tick);
    };

    const handleVisibility = (visible: boolean) => {
      if (cancelled) return;
      if (!visible) {
        if (rafId) {
          cancelAnimationFrame(rafId);
          rafId = 0;
        }
        pausedElapsed = performance.now() - startedAt;
      } else if (!rafId) {
        startedAt = performance.now() - pausedElapsed;
        rafId = requestAnimationFrame(tick);
      }
    };

    const listeners = visibilityListenersRef.current;
    listeners.add(handleVisibility);
    if (demoVisibleRef.current) {
      rafId = requestAnimationFrame(tick);
    }

    return () => {
      cancelled = true;
      listeners.delete(handleVisibility);
      ro?.disconnect();
      if (rafId) cancelAnimationFrame(rafId);
    };
  }, [autoPlaying, mode]);

  // ---- Choreographed Annotation editor phase (1-blit GPU strokes + cached rects -> loops back to Capture) ----
  useEffect(() => {
    if (!autoPlaying || mode !== 'editor') return;
    if (
      typeof window !== 'undefined' &&
      window.matchMedia('(prefers-reduced-motion: reduce)').matches
    ) {
      return;
    }

    if (desktopBitmapRef.current) {
      capturedCanvasRef.current = cropDesktopCanvas(
        desktopBitmapRef.current,
        DEFAULT_CAPTURE_RECT,
        DESKTOP_SCALE
      );
    }

    let rafId = 0;
    let cancelled = false;
    let pausedElapsed = 0;
    let startedAt = performance.now();
    let lastPhase = '';
    let lastCursorKind: 'arrow' | 'crosshair' = 'arrow';
    let lastHover: DemoHoverTarget | null = null;
    let activeToolInLoop: EditorTool = 'arrow';

    const arrowFrom: Pt = { x: 580, y: 278 };
    const arrowTo: Pt = { x: 448, y: 112 };
    const stepAt: Pt = { x: 714, y: 108 };
    const redactStart: Pt = { x: 26, y: 324 };
    const redactEnd: Pt = { x: 910, y: 380 };

    const entryNorm = handoffCursorRef.current ?? { nx: 0.64, ny: 0.78 };
    handoffCursorRef.current = null;

    // Cached layout rects inside the editor window (measured on phase changes & resize, never per frame).
    const geom = {
      w: DESKTOP_W,
      h: DESKTOP_H,
      canvasRect: null as Rect | null,
      canvasW: DEFAULT_CAPTURE_RECT.w * DESKTOP_SCALE,
      canvasH: DEFAULT_CAPTURE_RECT.h * DESKTOP_SCALE,
      stepRect: null as Rect | null,
      redactRect: null as Rect | null,
      frameRect: null as Rect | null,
      solsticeRect: null as Rect | null,
      copyRect: null as Rect | null,
    };

    const refreshEditorGeom = () => {
      const win = editorWindowRef.current;
      if (!win) return;
      geom.w = win.clientWidth || DESKTOP_W;
      geom.h = win.clientHeight || DESKTOP_H;
      const canvas = editorCanvasRef.current;
      geom.canvasRect = measureRelRect(win, canvas);
      if (canvas && canvas.width > 0 && canvas.height > 0) {
        geom.canvasW = canvas.width;
        geom.canvasH = canvas.height;
      }
      geom.stepRect = measureRelRect(win, toolBtnRefs.current.step);
      geom.redactRect = measureRelRect(win, toolBtnRefs.current.redact);
      geom.frameRect = measureRelRect(win, toolBtnRefs.current.frame);
      geom.solsticeRect = measureRelRect(win, solsticeBtnRef.current);
      geom.copyRect = measureRelRect(win, editorCopyBtnRef.current);
    };

    const winPt = (nx: number, ny: number): Pt => ({ x: nx * geom.w, y: ny * geom.h });

    const canvasPt = (docX: number, docY: number): Pt => {
      const cr = geom.canvasRect;
      if (!cr || geom.canvasW === 0 || geom.canvasH === 0) return winPt(0.5, 0.65);
      return {
        x: cr.x + (docX / geom.canvasW) * cr.w,
        y: cr.y + (docY / geom.canvasH) * cr.h,
      };
    };

    const setCursorPos = (pt: Pt) => {
      if (editorCursorRef.current) {
        editorCursorRef.current.style.transform = `translate3d(${pt.x.toFixed(1)}px, ${pt.y.toFixed(1)}px, 0)`;
      }
    };

    const syncCursorKind = (kind: 'arrow' | 'crosshair') => {
      if (kind !== lastCursorKind) {
        lastCursorKind = kind;
        setDemoCursorKind(kind);
      }
    };

    const syncHover = (next: DemoHoverTarget | null) => {
      if (next !== lastHover) {
        lastHover = next;
        setDemoHoverEl(next);
      }
    };

    // Match real GPUI editor cursor rules using cached bounds (zero layout reads per frame).
    const syncEditorPointer = (pt: Pt) => {
      const overCanvas = isPtInRect(pt, geom.canvasRect);
      const wantsCrosshair =
        overCanvas && activeToolInLoop !== 'select' && activeToolInLoop !== 'frame';
      syncCursorKind(wantsCrosshair ? 'crosshair' : 'arrow');

      if (isPtInRect(pt, geom.stepRect)) {
        syncHover('step');
      } else if (isPtInRect(pt, geom.redactRect)) {
        syncHover('redact');
      } else if (isPtInRect(pt, geom.frameRect)) {
        syncHover('frame');
      } else if (isPtInRect(pt, geom.solsticeRect)) {
        syncHover('solstice');
      } else if (isPtInRect(pt, geom.copyRect)) {
        syncHover('ed-copy');
      } else {
        syncHover(null);
      }
    };

    // Bake static layers once into a reusable offscreen canvas before a live drag so each animation
    // frame only does one GPU blit plus the single active shape (zero canvas allocations per frame).
    const prepareLiveBase = (baseShapes: Shape[]) => {
      const source = capturedCanvasRef.current;
      if (!source) return;
      if (!liveBaseCanvasRef.current) {
        liveBaseCanvasRef.current = document.createElement('canvas');
      }
      const base = liveBaseCanvasRef.current;
      if (base.width !== source.width) base.width = source.width;
      if (base.height !== source.height) base.height = source.height;
      const bctx = base.getContext('2d');
      if (!bctx) return;
      bctx.clearRect(0, 0, base.width, base.height);
      bctx.drawImage(source, 0, 0);
      for (const s of baseShapes) {
        drawShape(bctx, base, s);
      }
    };

    const paintLiveShape = (liveDoc: EditorDoc, liveShape: Shape) => {
      liveDemoDocRef.current = liveDoc;
      const base = liveBaseCanvasRef.current;
      const view = editorCanvasRef.current;
      if (!base || !view) return;
      if (view.width !== base.width) view.width = base.width;
      if (view.height !== base.height) view.height = base.height;
      const ctx = view.getContext('2d');
      if (!ctx) return;
      ctx.drawImage(base, 0, 0);
      drawShape(ctx, view, liveShape);
    };

    const arrowShape = (toPt: Pt): Shape => ({
      id: 'demo-arrow',
      kind: 'arrow',
      from: arrowFrom,
      to: toPt,
      color: '#ff3b30',
      size: 4.2,
    });

    const stepShape: Shape = {
      id: 'demo-step',
      kind: 'step',
      at: stepAt,
      number: 1,
      color: '#ff3b30',
      size: 3,
    };

    const redactShape = (endX: number, endY: number): Shape => ({
      id: 'demo-redact',
      kind: 'redact',
      rect: {
        x: redactStart.x,
        y: redactStart.y,
        w: Math.max(8, endX - redactStart.x),
        h: Math.max(8, endY - redactStart.y),
      },
      style: 'pixelate',
      strength: 0.55,
    });

    refreshEditorGeom();
    let ro: ResizeObserver | null = null;
    if (editorWindowRef.current && typeof ResizeObserver !== 'undefined') {
      ro = new ResizeObserver(refreshEditorGeom);
      ro.observe(editorWindowRef.current);
      if (editorCanvasRef.current) ro.observe(editorCanvasRef.current);
    }

    // Clean starting state on entry into Editor phase.
    liveDemoDocRef.current = null;
    setDoc(defaultDoc());
    setHistory([]);
    setFuture([]);
    setSelectedIdx(null);
    setDraftCrop(null);
    setFormatMenuOpen(false);
    setShortcutsOpen(false);
    setZoom(null);
    setTool('arrow');
    setEditorCopyState('idle');
    setHeaderNotice(null);
    setDemoClicking(false);
    setDemoHoverEl(null);
    setDemoActiveEl(null);
    setDemoCursorKind('arrow');
    setCursorPos(winPt(entryNorm.nx, entryNorm.ny));

    const tick = (now: number) => {
      if (cancelled || !demoVisibleRef.current) {
        rafId = 0;
        return;
      }
      const elapsed = now - startedAt;

      if (elapsed < 860) {
        if (lastPhase !== 'ed-to-arrow') {
          lastPhase = 'ed-to-arrow';
          activeToolInLoop = 'arrow';
          refreshEditorGeom();
        }
        const from = winPt(entryNorm.nx, entryNorm.ny);
        const to = canvasPt(arrowFrom.x, arrowFrom.y);
        const pt = arcPt(from, to, elapsed / 860, 22);
        setCursorPos(pt);
        syncEditorPointer(pt);
      } else if (elapsed < 1020) {
        if (lastPhase !== 'ed-pause-arrow') {
          lastPhase = 'ed-pause-arrow';
          prepareLiveBase([]);
        }
        const pt = canvasPt(arrowFrom.x, arrowFrom.y);
        setCursorPos(pt);
        syncEditorPointer(pt);
      } else if (elapsed < 2040) {
        if (lastPhase !== 'ed-draw-arrow') {
          lastPhase = 'ed-draw-arrow';
          syncCursorKind('crosshair');
          syncHover(null);
        }
        const cur = arcPt(arrowFrom, arrowTo, (elapsed - 1020) / 1020, 8);
        setCursorPos(canvasPt(cur.x, cur.y));
        if (Math.hypot(cur.x - arrowFrom.x, cur.y - arrowFrom.y) >= 4) {
          const shape = arrowShape(cur);
          paintLiveShape({ ...defaultDoc(), shapes: [shape] }, shape);
        }
      } else if (elapsed < 2240) {
        if (lastPhase !== 'ed-commit-arrow') {
          lastPhase = 'ed-commit-arrow';
          const committed = { ...defaultDoc(), shapes: [arrowShape(arrowTo)] };
          liveDemoDocRef.current = null;
          setDoc(committed);
        }
        setCursorPos(canvasPt(arrowTo.x, arrowTo.y));
      } else if (elapsed < 3020) {
        if (lastPhase !== 'ed-to-step') {
          lastPhase = 'ed-to-step';
        }
        const from = canvasPt(arrowTo.x, arrowTo.y);
        const to = rectCenter(geom.stepRect, winPt(0.66, 0.16));
        const pt = arcPt(from, to, (elapsed - 2240) / 780, -18);
        setCursorPos(pt);
        syncEditorPointer(pt);
      } else if (elapsed < 3200) {
        const pt = rectCenter(geom.stepRect, winPt(0.66, 0.16));
        if (lastPhase !== 'ed-click-step') {
          lastPhase = 'ed-click-step';
          activeToolInLoop = 'step';
          setTool('step');
          setDemoClicking(true);
          setDemoActiveEl('step');
        }
        setCursorPos(pt);
      } else if (elapsed < 3920) {
        if (lastPhase !== 'ed-to-step-pt') {
          lastPhase = 'ed-to-step-pt';
          setDemoClicking(false);
          setDemoActiveEl(null);
        }
        const from = rectCenter(geom.stepRect, winPt(0.66, 0.16));
        const to = canvasPt(stepAt.x, stepAt.y);
        const pt = arcPt(from, to, (elapsed - 3200) / 720, 16);
        setCursorPos(pt);
        syncEditorPointer(pt);
      } else if (elapsed < 4180) {
        const pt = canvasPt(stepAt.x, stepAt.y);
        if (lastPhase !== 'ed-place-step') {
          lastPhase = 'ed-place-step';
          setDemoClicking(true);
          setDoc({ ...defaultDoc(), shapes: [arrowShape(arrowTo), stepShape] });
        }
        setCursorPos(pt);
      } else if (elapsed < 4920) {
        if (lastPhase !== 'ed-to-redact') {
          lastPhase = 'ed-to-redact';
          setDemoClicking(false);
        }
        const from = canvasPt(stepAt.x, stepAt.y);
        const to = rectCenter(geom.redactRect, winPt(0.55, 0.16));
        const pt = arcPt(from, to, (elapsed - 4180) / 740, -16);
        setCursorPos(pt);
        syncEditorPointer(pt);
      } else if (elapsed < 5100) {
        const pt = rectCenter(geom.redactRect, winPt(0.55, 0.16));
        if (lastPhase !== 'ed-click-redact') {
          lastPhase = 'ed-click-redact';
          activeToolInLoop = 'redact';
          setTool('redact');
          setDemoClicking(true);
          setDemoActiveEl('redact');
        }
        setCursorPos(pt);
      } else if (elapsed < 5780) {
        if (lastPhase !== 'ed-to-redact-start') {
          lastPhase = 'ed-to-redact-start';
          setDemoClicking(false);
          setDemoActiveEl(null);
          prepareLiveBase([arrowShape(arrowTo), stepShape]);
        }
        const from = rectCenter(geom.redactRect, winPt(0.55, 0.16));
        const to = canvasPt(redactStart.x, redactStart.y);
        const pt = arcPt(from, to, (elapsed - 5100) / 680, -24);
        setCursorPos(pt);
        syncEditorPointer(pt);
      } else if (elapsed < 6820) {
        // Locked 60fps+ 1-blit + GPU pixelation drag with zero getImageData or canvas allocations.
        if (lastPhase !== 'ed-drag-redact') {
          lastPhase = 'ed-drag-redact';
          syncCursorKind('crosshair');
          syncHover(null);
        }
        const cur = arcPt(redactStart, redactEnd, (elapsed - 5780) / 1040, -5);
        setCursorPos(canvasPt(cur.x, cur.y));
        if (cur.x - redactStart.x >= 8 && cur.y - redactStart.y >= 6) {
          const shape = redactShape(cur.x, cur.y);
          paintLiveShape(
            { ...defaultDoc(), shapes: [arrowShape(arrowTo), stepShape, shape] },
            shape
          );
        }
      } else if (elapsed < 7020) {
        if (lastPhase !== 'ed-commit-redact') {
          lastPhase = 'ed-commit-redact';
          const committed = {
            ...defaultDoc(),
            shapes: [arrowShape(arrowTo), stepShape, redactShape(redactEnd.x, redactEnd.y)],
          };
          liveDemoDocRef.current = null;
          setDoc(committed);
        }
        setCursorPos(canvasPt(redactEnd.x, redactEnd.y));
      } else if (elapsed < 7740) {
        if (lastPhase !== 'ed-to-frame') {
          lastPhase = 'ed-to-frame';
        }
        const from = canvasPt(redactEnd.x, redactEnd.y);
        const to = rectCenter(geom.frameRect, winPt(0.61, 0.16));
        const pt = arcPt(from, to, (elapsed - 7020) / 720, 18);
        setCursorPos(pt);
        syncEditorPointer(pt);
      } else if (elapsed < 7920) {
        const pt = rectCenter(geom.frameRect, winPt(0.61, 0.16));
        if (lastPhase !== 'ed-click-frame') {
          lastPhase = 'ed-click-frame';
          activeToolInLoop = 'frame';
          setTool('frame');
          setDemoClicking(true);
          setDemoActiveEl('frame');
        }
        setCursorPos(pt);
      } else if (elapsed < 8540) {
        if (lastPhase !== 'ed-to-solstice') {
          lastPhase = 'ed-to-solstice';
          setDemoClicking(false);
          setDemoActiveEl(null);
          refreshEditorGeom();
        }
        if (!geom.solsticeRect && solsticeBtnRef.current) {
          refreshEditorGeom();
        }
        const from = rectCenter(geom.frameRect, winPt(0.61, 0.16));
        const to = rectCenter(geom.solsticeRect, winPt(0.45, 0.25));
        const pt = arcPt(from, to, (elapsed - 7920) / 620, -10);
        setCursorPos(pt);
        syncEditorPointer(pt);
      } else if (elapsed < 8740) {
        const pt = rectCenter(geom.solsticeRect, winPt(0.45, 0.25));
        if (lastPhase !== 'ed-apply-frame') {
          lastPhase = 'ed-apply-frame';
          setDemoClicking(true);
          setDemoActiveEl('solstice');
          setDoc(settledEditorShowcaseDoc());
        }
        setCursorPos(pt);
      } else if (elapsed < 9380) {
        if (lastPhase !== 'ed-to-copy') {
          lastPhase = 'ed-to-copy';
          setDemoClicking(false);
          setDemoActiveEl(null);
          refreshEditorGeom();
        }
        const from = rectCenter(geom.solsticeRect, winPt(0.45, 0.25));
        const to = rectCenter(geom.copyRect, winPt(0.72, 0.05));
        const pt = arcPt(from, to, (elapsed - 8740) / 640, 14);
        setCursorPos(pt);
        syncEditorPointer(pt);
      } else if (elapsed < 9600) {
        const pt = rectCenter(geom.copyRect, winPt(0.72, 0.05));
        if (lastPhase !== 'ed-click-copy') {
          lastPhase = 'ed-click-copy';
          setDemoClicking(true);
          setDemoActiveEl('ed-copy');
          setEditorCopyState('copied');
        }
        setCursorPos(pt);
      } else if (elapsed < 11050) {
        if (lastPhase !== 'ed-hold') {
          lastPhase = 'ed-hold';
          setDemoClicking(false);
          setDemoActiveEl(null);
        }
        setCursorPos(rectCenter(geom.copyRect, winPt(0.72, 0.05)));
      } else {
        liveDemoDocRef.current = null;
        handoffCursorRef.current = null;
        setDemoClicking(false);
        setDemoHoverEl(null);
        setDemoActiveEl(null);
        setSelected(false);
        setHoverTarget(null);
        setDragStart(null);
        setDemoDragging(false);
        setDemoOverlayActive(false);
        setMode('capture');
        return;
      }

      rafId = requestAnimationFrame(tick);
    };

    const handleVisibility = (visible: boolean) => {
      if (cancelled) return;
      if (!visible) {
        if (rafId) {
          cancelAnimationFrame(rafId);
          rafId = 0;
        }
        pausedElapsed = performance.now() - startedAt;
      } else if (!rafId) {
        startedAt = performance.now() - pausedElapsed;
        rafId = requestAnimationFrame(tick);
      }
    };

    const listeners = visibilityListenersRef.current;
    listeners.add(handleVisibility);
    if (demoVisibleRef.current) {
      rafId = requestAnimationFrame(tick);
    }

    return () => {
      cancelled = true;
      listeners.delete(handleVisibility);
      ro?.disconnect();
      if (rafId) cancelAnimationFrame(rafId);
    };
  }, [autoPlaying, mode]);

  const flashCaptureMsg = (msg: string) => {
    setCaptureFeedback(msg);
    if (captureTimerRef.current) clearTimeout(captureTimerRef.current);
    captureTimerRef.current = setTimeout(() => setCaptureFeedback(null), 1600);
  };

  const flashHeaderNotice = (msg: string) => {
    setHeaderNotice(msg);
    if (noticeTimerRef.current) clearTimeout(noticeTimerRef.current);
    noticeTimerRef.current = setTimeout(() => setHeaderNotice(null), 2000);
  };

  // ---- Coordinate helpers for capture stage (maps CSS stage pixels <-> logical DESKTOP_W x DESKTOP_H) ----
  const stageToLogical = (clientX: number, clientY: number): Pt => {
    const el = captureStageRef.current;
    if (!el) return { x: 0, y: 0 };
    const r = el.getBoundingClientRect();
    const x = Math.max(0, Math.min(DESKTOP_W, ((clientX - r.left) / Math.max(1, r.width)) * DESKTOP_W));
    const y = Math.max(0, Math.min(DESKTOP_H, ((clientY - r.top) / Math.max(1, r.height)) * DESKTOP_H));
    return { x, y };
  };

  const findSnapTarget = (pt: Pt): Rect | null => {
    if (!snapEnabled) return null;
    return hitSnapTarget(pt)?.rect ?? null;
  };

  // ---- Capture stage pointer + keyboard handlers ----
  const onCapturePointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (autoPlaying) stopAutoDemo();
    if ((e.target as HTMLElement).closest('button')) return;
    const pt = stageToLogical(e.clientX, e.clientY);
    setDragStart(pt);
    setSelected(false);
    setCaptureFeedback(null);
    e.currentTarget.setPointerCapture(e.pointerId);
  };

  const onCapturePointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    if (autoPlaying) return;
    const pt = stageToLogical(e.clientX, e.clientY);
    if (dragStart) {
      const x = Math.min(dragStart.x, pt.x);
      const y = Math.min(dragStart.y, pt.y);
      const w = Math.abs(pt.x - dragStart.x);
      const h = Math.abs(pt.y - dragStart.y);
      if (w >= 6 || h >= 6) {
        setCaptureRect({ x: Math.round(x), y: Math.round(y), w: Math.round(w), h: Math.round(h) });
      }
      return;
    }
    if (!selected) {
      setHoverTarget(findSnapTarget(pt));
    }
  };

  const onCapturePointerUp = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!dragStart) return;
    const pt = stageToLogical(e.clientX, e.clientY);
    const dx = Math.abs(pt.x - dragStart.x);
    const dy = Math.abs(pt.y - dragStart.y);
    setDragStart(null);

    if (dx < 8 && dy < 8) {
      const snapped = findSnapTarget(pt);
      if (snapped) {
        setCaptureRect(snapped);
        setLastCaptureRect(snapped);
        setSelected(true);
        setHoverTarget(null);
      } else {
        setSelected(false);
      }
      return;
    }

    const finalRect: Rect = {
      x: Math.round(Math.min(dragStart.x, pt.x)),
      y: Math.round(Math.min(dragStart.y, pt.y)),
      w: Math.max(24, Math.round(dx)),
      h: Math.max(24, Math.round(dy)),
    };
    setCaptureRect(finalRect);
    setLastCaptureRect(finalRect);
    setSelected(true);
    setHoverTarget(null);
  };

  const onCaptureKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (mode !== 'capture') return;
    if (autoPlaying) stopAutoDemo();
    const key = e.key.toLowerCase();
    if (key === 'w') {
      setSnapEnabled((v) => !v);
      e.preventDefault();
      return;
    }
    if (key === 'r') {
      setCaptureRect(lastCaptureRect);
      setSelected(true);
      e.preventDefault();
      return;
    }
    if (key === 'escape') {
      setSelected(false);
      setDragStart(null);
      e.preventDefault();
      return;
    }
    if (!selected) return;

    const step = e.ctrlKey || e.metaKey ? 10 : 1;
    if (['arrowleft', 'arrowright', 'arrowup', 'arrowdown'].includes(key)) {
      e.preventDefault();
      setCaptureRect((r) => {
        if (e.shiftKey) {
          return {
            ...r,
            w: Math.max(
              24,
              Math.min(
                DESKTOP_W - r.x,
                r.w + (key === 'arrowright' ? step : key === 'arrowleft' ? -step : 0)
              )
            ),
            h: Math.max(
              24,
              Math.min(
                DESKTOP_H - r.y,
                r.h + (key === 'arrowdown' ? step : key === 'arrowup' ? -step : 0)
              )
            ),
          };
        }
        return {
          ...r,
          x: Math.max(
            0,
            Math.min(
              DESKTOP_W - r.w,
              r.x + (key === 'arrowright' ? step : key === 'arrowleft' ? -step : 0)
            )
          ),
          y: Math.max(
            0,
            Math.min(
              DESKTOP_H - r.h,
              r.y + (key === 'arrowdown' ? step : key === 'arrowup' ? -step : 0)
            )
          ),
        };
      });
    }
  };

  // ---- Real Copy / Save / Edit actions from the capture screen ----
  const copyCanvasPng = async (canvas: HTMLCanvasElement): Promise<boolean> => {
    if (
      typeof navigator === 'undefined' ||
      !navigator.clipboard?.write ||
      typeof ClipboardItem === 'undefined'
    ) {
      return false;
    }
    const blob = await new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, 'image/png'));
    if (!blob) return false;
    try {
      await navigator.clipboard.write([new ClipboardItem({ 'image/png': blob })]);
      return true;
    } catch {
      return false;
    }
  };

  const downloadCanvas = (
    canvas: HTMLCanvasElement,
    fmt: ExportFormat,
    quality: number,
    filename: string
  ) => {
    const mime = fmt === 'png' ? 'image/png' : fmt === 'jpeg' ? 'image/jpeg' : 'image/webp';
    const dataUrl = canvas.toDataURL(mime, fmt === 'jpeg' ? quality / 100 : undefined);
    const a = document.createElement('a');
    a.href = dataUrl;
    a.download = filename;
    a.click();
  };

  const handleCaptureCopy = async () => {
    stopAutoDemo();
    const desktop = desktopBitmapRef.current;
    if (!desktop) return;
    const cropped = cropDesktopCanvas(desktop, captureRect, DESKTOP_SCALE);
    const ok = await copyCanvasPng(cropped);
    flashCaptureMsg(ok ? 'Copied PNG' : 'Clipboard image blocked; use Save');
  };

  const handleCaptureSave = () => {
    stopAutoDemo();
    const desktop = desktopBitmapRef.current;
    if (!desktop) return;
    const cropped = cropDesktopCanvas(desktop, captureRect, DESKTOP_SCALE);
    downloadCanvas(cropped, 'png', 100, 'enquadre-capture.png');
    flashCaptureMsg('Saved PNG');
  };

  const openInEditor = (rectToEdit: Rect, startLoop = false) => {
    if (!startLoop) {
      handoffCursorRef.current = null;
      liveDemoDocRef.current = null;
      setDemoDragging(false);
      setDemoHoverEl(null);
      setDemoActiveEl(null);
      setDemoClicking(false);
      setDemoShortcutBadge(false);
    }
    const desktop = desktopBitmapRef.current;
    if (desktop) {
      capturedCanvasRef.current = cropDesktopCanvas(desktop, rectToEdit, DESKTOP_SCALE);
    }
    setCaptureSourceRect(rectToEdit);
    setDoc(defaultDoc());
    setHistory([]);
    setFuture([]);
    setSelectedIdx(null);
    setDraftCrop(null);
    setTypingText(null);
    setZoom(null);
    setTool('arrow');
    setEditorCopyState('idle');
    setHeaderNotice(null);
    setAutoPlaying(startLoop);
    setMode('editor');
  };

  // ---- Editor document mutation helpers with real snapshot undo/redo ----
  const commitDoc = (updater: (prev: EditorDoc) => EditorDoc) => {
    setDoc((prev) => {
      const next = updater(prev);
      setHistory((h) => [...h.slice(-29), prev]);
      setFuture([]);
      return next;
    });
  };

  const undo = () => {
    setHistory((h) => {
      if (h.length === 0) return h;
      const previous = h[h.length - 1];
      setFuture((f) => [doc, ...f.slice(0, 29)]);
      setDoc(previous);
      setSelectedIdx(null);
      return h.slice(0, -1);
    });
  };

  const redo = () => {
    setFuture((f) => {
      if (f.length === 0) return f;
      const next = f[0];
      setHistory((h) => [...h.slice(-29), doc]);
      setDoc(next);
      setSelectedIdx(null);
      return f.slice(1);
    });
  };

  // ---- Editor canvas coordinate mapping (CSS pixels -> unframed oriented canvas pixels) ----
  const editorClientToDocPt = (clientX: number, clientY: number): Pt | null => {
    const canvas = editorCanvasRef.current;
    if (!canvas) return null;
    const r = canvas.getBoundingClientRect();
    const cx = ((clientX - r.left) / Math.max(1, r.width)) * canvas.width;
    const cy = ((clientY - r.top) / Math.max(1, r.height)) * canvas.height;
    const padOff = tool !== 'crop' && doc.frame.enabled ? doc.frame.padding * 2 : 0;
    const cropOffX = tool !== 'crop' && doc.crop ? doc.crop.x : 0;
    const cropOffY = tool !== 'crop' && doc.crop ? doc.crop.y : 0;
    return { x: cx - padOff + cropOffX, y: cy - padOff + cropOffY };
  };

  const nextStepNumber = useMemo(() => {
    let max = 0;
    for (const s of doc.shapes) {
      if (s.kind === 'step' && s.number > max) max = s.number;
    }
    return max + 1;
  }, [doc.shapes]);

  const onEditorCanvasDown = (e: React.PointerEvent<HTMLCanvasElement>) => {
    if (autoPlaying) stopAutoDemo();
    setFormatMenuOpen(false);
    setShortcutsOpen(false);
    const pt = editorClientToDocPt(e.clientX, e.clientY);
    if (!pt) return;

    if (tool === 'frame') return;

    if (tool === 'crop') {
      const canvas = editorCanvasRef.current;
      if (!canvas) return;
      const r = canvas.getBoundingClientRect();
      const sx = Math.max(
        0,
        Math.min(canvas.width, ((e.clientX - r.left) / Math.max(1, r.width)) * canvas.width)
      );
      const sy = Math.max(
        0,
        Math.min(canvas.height, ((e.clientY - r.top) / Math.max(1, r.height)) * canvas.height)
      );
      editorDragRef.current = { kind: 'crop', start: { x: sx, y: sy } };
      setDraftCrop({ x: sx, y: sy, w: 12, h: 12 });
      e.currentTarget.setPointerCapture(e.pointerId);
      return;
    }

    if (tool === 'select') {
      const hit = hitTestShapes(doc.shapes, pt);
      setSelectedIdx(hit);
      if (hit !== null) {
        editorDragRef.current = { kind: 'move', idx: hit, last: pt, baseDoc: doc };
        e.currentTarget.setPointerCapture(e.pointerId);
      }
      return;
    }

    if (tool === 'step') {
      const newStep: Shape = {
        id: makeShapeId(),
        kind: 'step',
        at: pt,
        number: nextStepNumber,
        color,
        size,
      };
      commitDoc((prev) => ({ ...prev, shapes: [...prev.shapes, newStep] }));
      setSelectedIdx(doc.shapes.length);
      return;
    }

    if (tool === 'text') {
      setTypingText({ at: pt, value: '' });
      return;
    }

    const id = makeShapeId();
    let initial: Shape;
    if (tool === 'pen') {
      initial = { id, kind: 'pen', points: [pt], color, size: Math.max(2, size * 1.4) };
    } else if (tool === 'arrow') {
      initial = { id, kind: 'arrow', from: pt, to: pt, color, size: Math.max(3, size * 1.4) };
    } else if (tool === 'rectangle') {
      initial = {
        id,
        kind: 'rectangle',
        rect: { x: pt.x, y: pt.y, w: 1, h: 1 },
        color,
        size: Math.max(3, size * 1.4),
      };
    } else if (tool === 'highlight') {
      initial = { id, kind: 'highlight', rect: { x: pt.x, y: pt.y, w: 1, h: 1 }, color };
    } else if (tool === 'redact') {
      initial = {
        id,
        kind: 'redact',
        rect: { x: pt.x, y: pt.y, w: 1, h: 1 },
        style: redactStyle,
        strength: redactStrength,
      };
    } else {
      initial = { id, kind: 'spotlight', rect: { x: pt.x, y: pt.y, w: 1, h: 1 } };
    }

    setHistory((h) => [...h.slice(-29), doc]);
    setFuture([]);
    setDoc((prev) => ({ ...prev, shapes: [...prev.shapes, initial] }));
    setSelectedIdx(null);
    editorDragRef.current = { kind: 'create', start: pt, shapeId: id };
    e.currentTarget.setPointerCapture(e.pointerId);
  };

  const onEditorCanvasMove = (e: React.PointerEvent<HTMLCanvasElement>) => {
    const drag = editorDragRef.current;
    if (!drag) return;

    if (drag.kind === 'crop') {
      const canvas = editorCanvasRef.current;
      if (!canvas) return;
      const r = canvas.getBoundingClientRect();
      const cx = Math.max(
        0,
        Math.min(canvas.width, ((e.clientX - r.left) / Math.max(1, r.width)) * canvas.width)
      );
      const cy = Math.max(
        0,
        Math.min(canvas.height, ((e.clientY - r.top) / Math.max(1, r.height)) * canvas.height)
      );
      const w = Math.max(24, Math.abs(cx - drag.start.x));
      let h = Math.max(24, Math.abs(cy - drag.start.y));
      const ratio = CROP_ASPECTS[cropAspectIdx]?.ratio;
      if (ratio) {
        h = Math.max(24, w / ratio);
      }
      const x = cx < drag.start.x ? Math.max(0, drag.start.x - w) : drag.start.x;
      const y = cy < drag.start.y ? Math.max(0, drag.start.y - h) : drag.start.y;
      setDraftCrop({
        x: Math.round(x),
        y: Math.round(y),
        w: Math.round(Math.min(w, canvas.width - x)),
        h: Math.round(Math.min(h, canvas.height - y)),
      });
      return;
    }

    const pt = editorClientToDocPt(e.clientX, e.clientY);
    if (!pt) return;

    if (drag.kind === 'move') {
      const dx = pt.x - drag.last.x;
      const dy = pt.y - drag.last.y;
      drag.last = pt;
      setDoc((prev) => ({
        ...prev,
        shapes: prev.shapes.map((s, i) => (i === drag.idx ? offsetShape(s, dx, dy) : s)),
      }));
      return;
    }

    if (drag.kind === 'create') {
      const start = drag.start;
      const rect: Rect = {
        x: Math.min(start.x, pt.x),
        y: Math.min(start.y, pt.y),
        w: Math.abs(pt.x - start.x),
        h: Math.abs(pt.y - start.y),
      };
      setDoc((prev) => ({
        ...prev,
        shapes: prev.shapes.map((s) => {
          if (s.id !== drag.shapeId) return s;
          if (s.kind === 'pen') return { ...s, points: [...s.points, pt] };
          if (s.kind === 'arrow') return { ...s, to: pt };
          if (
            s.kind === 'rectangle' ||
            s.kind === 'highlight' ||
            s.kind === 'redact' ||
            s.kind === 'spotlight'
          ) {
            return { ...s, rect };
          }
          return s;
        }),
      }));
    }
  };

  const onEditorCanvasUp = () => {
    const drag = editorDragRef.current;
    if (!drag) return;
    editorDragRef.current = null;

    if (drag.kind === 'move') {
      setHistory((h) => [...h.slice(-29), drag.baseDoc]);
      setFuture([]);
    }
  };

  const commitTypedText = () => {
    if (!typingText) return;
    const trimmed = typingText.value.trim();
    if (trimmed) {
      const shape: Shape = {
        id: makeShapeId(),
        kind: 'text',
        at: typingText.at,
        text: trimmed,
        color,
        size,
      };
      commitDoc((prev) => ({ ...prev, shapes: [...prev.shapes, shape] }));
    }
    setTypingText(null);
  };

  // ---- Selection tray & tool tray helpers ----
  const selectedShape = selectedIdx !== null ? doc.shapes[selectedIdx] ?? null : null;

  const applyColor = (nextHex: string) => {
    setColor(nextHex);
    if (selectedIdx !== null) {
      commitDoc((prev) => ({
        ...prev,
        shapes: prev.shapes.map((s, i) =>
          i === selectedIdx && 'color' in s ? { ...s, color: nextHex } : s
        ),
      }));
    }
  };

  const applySize = (nextSize: number) => {
    setSize(nextSize);
    if (selectedIdx !== null) {
      commitDoc((prev) => ({
        ...prev,
        shapes: prev.shapes.map((s, i) =>
          i === selectedIdx && 'size' in s
            ? { ...s, size: s.kind === 'text' || s.kind === 'step' ? nextSize : nextSize * 1.4 }
            : s
        ),
      }));
    }
  };

  const applyRedactStyle = (nextStyle: RedactStyle) => {
    setRedactStyle(nextStyle);
    if (selectedIdx !== null) {
      commitDoc((prev) => ({
        ...prev,
        shapes: prev.shapes.map((s, i) =>
          i === selectedIdx && s.kind === 'redact' ? { ...s, style: nextStyle } : s
        ),
      }));
    }
  };

  const applyRedactStrength = (nextStrength: number) => {
    setRedactStrength(nextStrength);
    if (selectedIdx !== null) {
      commitDoc((prev) => ({
        ...prev,
        shapes: prev.shapes.map((s, i) =>
          i === selectedIdx && s.kind === 'redact' ? { ...s, strength: nextStrength } : s
        ),
      }));
    }
  };

  const handleEditorCopy = async () => {
    const source = capturedCanvasRef.current;
    if (!source) return;
    const composed = composeDocument(source, doc, true);
    const ok = await copyCanvasPng(composed);
    if (ok) {
      setEditorCopyState('copied');
      if (editorTimerRef.current) clearTimeout(editorTimerRef.current);
      editorTimerRef.current = setTimeout(() => setEditorCopyState('idle'), 1600);
    } else {
      flashHeaderNotice('Clipboard image blocked; use Save');
    }
  };

  const handleEditorSave = () => {
    const source = capturedCanvasRef.current;
    if (!source) return;
    const composed = composeDocument(source, doc, true);
    const ext = format === 'jpeg' ? 'jpg' : format;
    downloadCanvas(composed, format, jpegQuality, `enquadre-edit.${ext}`);
    flashHeaderNotice(`Saved ${format.toUpperCase()}`);
  };

  const handleEditorOcr = async () => {
    const text = extractOcrForRect(captureSourceRect);
    if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
      try {
        await navigator.clipboard.writeText(text);
        flashHeaderNotice('Copied text');
        return;
      } catch {
        // Fall through to line count notice when clipboard permission is unavailable.
      }
    }
    flashHeaderNotice(`Recognized ${text.split('\n').length} lines`);
  };

  const enterCropTool = (currentDoc: EditorDoc = doc) => {
    const source = capturedCanvasRef.current;
    if (!source) return;
    const { w, h } = getOrientedSize(source.width, source.height, currentDoc.turns);
    setDraftCrop(
      currentDoc.crop
        ? { ...currentDoc.crop }
        : {
            x: Math.round(w * 0.08),
            y: Math.round(h * 0.08),
            w: Math.round(w * 0.84),
            h: Math.round(h * 0.84),
          }
    );
  };

  useEffect(() => {
    if (tool !== 'crop') return;
    const source = capturedCanvasRef.current;
    if (!source) return;
    const { w, h } = getOrientedSize(source.width, source.height, doc.turns);
    setDraftCrop(
      doc.crop
        ? { ...doc.crop }
        : {
            x: Math.round(w * 0.08),
            y: Math.round(h * 0.08),
            w: Math.round(w * 0.84),
            h: Math.round(h * 0.84),
          }
    );
  }, [tool, doc.turns, doc.flip, doc.crop]);

  const rotateEditorDoc = () => {
    const source = capturedCanvasRef.current;
    if (!source) return;
    commitDoc((prev) => rotateDocClockwise(prev, source.width, source.height));
  };

  const flipEditorDoc = () => {
    const source = capturedCanvasRef.current;
    if (!source) return;
    commitDoc((prev) => flipDocHorizontal(prev, source.width, source.height));
  };

  const resetEditorDoc = () => {
    const source = capturedCanvasRef.current;
    if (!source) return;
    commitDoc((prev) => resetDocOrientationAndCrop(prev, source.width, source.height));
  };

  const applyCrop = () => {
    if (!draftCrop || draftCrop.w < 16 || draftCrop.h < 16) {
      setTool('select');
      setDraftCrop(null);
      return;
    }
    const source = capturedCanvasRef.current;
    const cropToApply = draftCrop;
    commitDoc((prev) => {
      if (!source) return { ...prev, crop: cropToApply };
      const { w, h } = getOrientedSize(source.width, source.height, prev.turns);
      const isWhole =
        Math.round(cropToApply.x) <= 0 &&
        Math.round(cropToApply.y) <= 0 &&
        Math.round(cropToApply.w) >= w &&
        Math.round(cropToApply.h) >= h;
      return { ...prev, crop: isWhole ? null : cropToApply };
    });
    setDraftCrop(null);
    setTool('select');
  };

  // Editor keyboard shortcuts (Ctrl+C/S/Shift+C/Z/Y/D, 1-9, letter keys, Delete, ], F, 0, ?).
  const onEditorKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (autoPlaying) stopAutoDemo();
    if (typingText || (e.target as HTMLElement).tagName === 'INPUT') return;
    const k = e.key.toLowerCase();
    const mod = e.ctrlKey || e.metaKey;

    if (mod) {
      if (k === 'z') {
        e.preventDefault();
        if (e.shiftKey) redo();
        else undo();
        return;
      }
      if (k === 'y') {
        e.preventDefault();
        redo();
        return;
      }
      if (k === 'c' && e.shiftKey) {
        e.preventDefault();
        void handleEditorOcr();
        return;
      }
      if (k === 'c') {
        e.preventDefault();
        void handleEditorCopy();
        return;
      }
      if (k === 's') {
        e.preventDefault();
        handleEditorSave();
        return;
      }
      if (k === 'd' && selectedIdx !== null && doc.shapes[selectedIdx]) {
        e.preventDefault();
        const copy = { ...offsetShape(doc.shapes[selectedIdx], 16, 16), id: makeShapeId() };
        commitDoc((prev) => ({ ...prev, shapes: [...prev.shapes, copy] }));
        setSelectedIdx(doc.shapes.length);
        return;
      }
      return;
    }

    if (e.altKey) return;

    if ((e.key === 'Delete' || e.key === 'Backspace') && selectedIdx !== null) {
      e.preventDefault();
      const idx = selectedIdx;
      commitDoc((prev) => ({ ...prev, shapes: prev.shapes.filter((_, i) => i !== idx) }));
      setSelectedIdx(null);
      return;
    }
    if (e.key === '?') {
      e.preventDefault();
      setShortcutsOpen((v) => !v);
      setFormatMenuOpen(false);
      return;
    }
    if (e.key === 'Escape') {
      e.preventDefault();
      if (formatMenuOpen || shortcutsOpen) {
        setFormatMenuOpen(false);
        setShortcutsOpen(false);
      } else if (tool === 'crop') {
        setDraftCrop(null);
        setTool('select');
      } else {
        setSelectedIdx(null);
      }
      return;
    }
    if (e.key === ']') {
      e.preventDefault();
      rotateEditorDoc();
      return;
    }
    if (k === 'f') {
      e.preventDefault();
      flipEditorDoc();
      return;
    }
    if (k === '0') {
      e.preventDefault();
      resetEditorDoc();
      return;
    }
    const matched = EDITOR_TOOLS.find((t) => t.numKey === e.key || t.letterKey.toLowerCase() === k);
    if (matched) {
      e.preventDefault();
      setTool(matched.id);
      if (matched.id !== 'select') setSelectedIdx(null);
      if (matched.id === 'crop') {
        enterCropTool();
      } else {
        setDraftCrop(null);
      }
    }
  };

  // ---- Derived capture overlay geometry in CSS stage pixels ----
  const activeLogicalRect = dragStart ? captureRect : selected ? captureRect : hoverTarget;
  const sx = stageDims.w / DESKTOP_W;
  const sy = stageDims.h / DESKTOP_H;

  const activeStageRect: Rect | null = activeLogicalRect
    ? {
        x: activeLogicalRect.x * sx,
        y: activeLogicalRect.y * sy,
        w: activeLogicalRect.w * sx,
        h: activeLogicalRect.h * sy,
      }
    : null;

  const badgePos = activeStageRect
    ? {
        x: Math.max(8, Math.min(activeStageRect.x - 1, stageDims.w - 92)),
        y: activeStageRect.y >= 32 ? activeStageRect.y - 30 : activeStageRect.y + 6,
      }
    : null;

  const actionBarPos =
    selected && !dragStart && activeStageRect
      ? placeActionBar(activeStageRect, stageDims.barW, stageDims.barH, stageDims.w, stageDims.h)
      : null;

  const activeStageX = activeStageRect?.x ?? null;
  const activeStageY = activeStageRect?.y ?? null;
  const activeStageW = activeStageRect?.w ?? null;
  const activeStageH = activeStageRect?.h ?? null;

  // Keep the lightweight capture overlay canvas synced for manual selection, hover snap, and settled states.
  useEffect(() => {
    if (mode !== 'capture' || demoDragging) return;
    const rect: Rect | null =
      activeStageX !== null && activeStageY !== null && activeStageW !== null && activeStageH !== null
        ? { x: activeStageX, y: activeStageY, w: activeStageW, h: activeStageH }
        : null;
    paintCaptureOverlay(
      captureOverlayRef.current,
      stageDims.w,
      stageDims.h,
      !autoPlaying || demoOverlayActive,
      rect,
      !selected && !dragStart
    );
  }, [
    mode,
    demoDragging,
    autoPlaying,
    demoOverlayActive,
    selected,
    dragStart,
    stageDims.w,
    stageDims.h,
    activeStageX,
    activeStageY,
    activeStageW,
    activeStageH,
  ]);

  // ---- Active tray metadata ----
  const currentToolDef = EDITOR_TOOLS.find((t) => t.id === tool) ?? EDITOR_TOOLS[0];
  const trayLabel = selectedShape ? 'Selection' : currentToolDef.shortLabel;
  const showColor = selectedShape
    ? 'color' in selectedShape
    : ['pen', 'highlight', 'arrow', 'rectangle', 'text', 'step'].includes(tool);
  const showSize = selectedShape
    ? 'size' in selectedShape
    : ['pen', 'arrow', 'rectangle', 'text', 'step'].includes(tool);
  const activeColor = selectedShape && 'color' in selectedShape ? selectedShape.color : color;
  const activeSize =
    selectedShape && 'size' in selectedShape
      ? Math.max(
          1,
          Math.min(
            8,
            Math.round(
              selectedShape.kind === 'text' || selectedShape.kind === 'step'
                ? selectedShape.size
                : selectedShape.size / 1.4
            )
          )
        )
      : size;
  const activeRedactStyle =
    selectedShape?.kind === 'redact'
      ? selectedShape.style
      : !selectedShape && tool === 'redact'
        ? redactStyle
        : null;
  const activeStrength =
    selectedShape?.kind === 'redact' ? selectedShape.strength : redactStrength;

  const zoomPercent = Math.round((zoom ?? 1) * 100);

  const switchMode = (nextMode: 'capture' | 'editor') => {
    if (nextMode === mode) return;
    if (!autoPlaying) {
      // Preserve the user's manual selection, drawings, and undo history when switching tabs.
      if (nextMode === 'editor' && !capturedCanvasRef.current && desktopBitmapRef.current) {
        capturedCanvasRef.current = cropDesktopCanvas(
          desktopBitmapRef.current,
          captureRect,
          DESKTOP_SCALE
        );
      }
      setMode(nextMode);
      return;
    }
    const prefersReduced =
      typeof window !== 'undefined' &&
      window.matchMedia('(prefers-reduced-motion: reduce)').matches;
    handoffCursorRef.current = null;
    liveDemoDocRef.current = null;
    setDemoClicking(false);
    setDemoHoverEl(null);
    setDemoActiveEl(null);
    if (nextMode === 'editor') {
      if (prefersReduced) {
        if (desktopBitmapRef.current) {
          capturedCanvasRef.current = cropDesktopCanvas(
            desktopBitmapRef.current,
            DEFAULT_CAPTURE_RECT,
            DESKTOP_SCALE
          );
        }
        setDoc(settledEditorShowcaseDoc());
        setTool('frame');
        setAutoPlaying(false);
        setMode('editor');
      } else {
        openInEditor(DEFAULT_CAPTURE_RECT, true);
      }
      return;
    }
    setDemoDragging(false);
    setHoverTarget(null);
    setDragStart(null);
    setSelected(prefersReduced);
    setDemoOverlayActive(prefersReduced);
    if (prefersReduced) {
      setCaptureRect(DEFAULT_CAPTURE_RECT);
    }
    setMode('capture');
    setAutoPlaying(!prefersReduced);
  };

  return (
    <div className="enq-demo-shell">
      {/* Mode switcher + clean replay/try-it control */}
      <div className="enq-switcher">
        <div className="enq-switcher-pills" role="tablist" aria-label="Interactive product preview">
          <button
            type="button"
            role="tab"
            className="enq-switcher-pill"
            aria-selected={mode === 'capture'}
            onClick={() => switchMode('capture')}
          >
            Capture screen
          </button>
          <button
            type="button"
            role="tab"
            className="enq-switcher-pill"
            aria-selected={mode === 'editor'}
            onClick={() => switchMode('editor')}
          >
            Annotation editor
          </button>
        </div>

        <div className="enq-switcher-opts">
          {autoPlaying ? (
            <button
              type="button"
              className="enq-opt-chip"
              onClick={stopAutoDemo}
              title="Stop the looping demo and interact directly"
            >
              Try it yourself
            </button>
          ) : (
            <>
              {mode === 'editor' ? (
                <button
                  type="button"
                  className="enq-opt-chip"
                  onClick={() => {
                    setMode('capture');
                    setSelected(false);
                    setHoverTarget(null);
                  }}
                >
                  New capture
                </button>
              ) : null}
              <button
                type="button"
                className="enq-opt-chip is-on"
                onClick={() => {
                  handoffCursorRef.current = null;
                  liveDemoDocRef.current = null;
                  setSelected(false);
                  setHoverTarget(null);
                  setDragStart(null);
                  setDemoDragging(false);
                  setDemoOverlayActive(false);
                  setDemoHoverEl(null);
                  setDemoActiveEl(null);
                  setDemoClicking(false);
                  setAutoPlaying(true);
                }}
                title="Replay looping preview"
              >
                Replay demo
              </button>
            </>
          )}
        </div>
      </div>

      {/* Shared locked viewport so Capture screen and Annotation editor match 1:1 in width and height */}
      <div ref={viewportRef} className="enq-demo-viewport">
        {mode === 'capture' ? (
          <div className={`enq-capture-stage${autoPlaying ? ' is-demo' : ''}`}>
            <div
              ref={captureStageRef}
              className="enq-capture-frame"
              tabIndex={0}
              aria-label="Enquadre capture screen preview"
              onPointerDown={onCapturePointerDown}
              onPointerMove={onCapturePointerMove}
              onPointerUp={onCapturePointerUp}
              onPointerLeave={() => {
                if (!autoPlaying) setHoverTarget(null);
              }}
              onKeyDown={onCaptureKeyDown}
            >
              <canvas ref={captureViewRef} className="enq-capture-canvas" />
              <canvas ref={captureOverlayRef} className="enq-capture-overlay" aria-hidden="true" />

            {/* Subtle shortcut toast when capture overlay opens */}
            {demoShortcutBadge ? (
              <div className="enq-panel enq-shortcut-toast">
                <kbd>Ctrl+PrtSc</kbd>
              </div>
            ) : null}

            {/* Exact src/chrome.rs::badge size pill (transform3d ref-driven during demo drag) */}
            {demoDragging ? (
              <div
                ref={sizeBadgeRef}
                className="enq-panel enq-size-badge"
                style={{ display: 'none' }}
              >
                <span ref={sizeBadgeTextRef} />
              </div>
            ) : activeLogicalRect && badgePos ? (
              <div
                className="enq-panel enq-size-badge"
                style={{ transform: `translate3d(${badgePos.x}px, ${badgePos.y}px, 0)` }}
              >
                {Math.round(activeLogicalRect.w * DESKTOP_SCALE)} ×{' '}
                {Math.round(activeLogicalRect.h * DESKTOP_SCALE)}
              </div>
            ) : null}

            {/* Exact src/chrome.rs::bar: Copy / Save / Edit */}
            {actionBarPos ? (
              <div
                ref={actionBarRef}
                className="enq-panel enq-action-bar"
                style={{ left: actionBarPos.x, top: actionBarPos.y }}
              >
                <button
                  ref={copyBarBtnRef}
                  type="button"
                  className={`enq-bar-btn${demoHoverEl === 'copy' ? ' is-demo-hover' : ''}${demoActiveEl === 'copy' ? ' is-demo-active' : ''}`}
                  onClick={handleCaptureCopy}
                >
                  <AppIcon name="copy.svg" size={15} />
                  <span>Copy</span>
                </button>
                <button type="button" className="enq-bar-btn" onClick={handleCaptureSave}>
                  <AppIcon name="download.svg" size={15} />
                  <span>Save</span>
                </button>
                <button
                  ref={editBarBtnRef}
                  type="button"
                  className={`enq-bar-btn${demoHoverEl === 'edit' ? ' is-demo-hover' : ''}${demoActiveEl === 'edit' ? ' is-demo-active' : ''}`}
                  onClick={() => openInEditor(captureRect, false)}
                >
                  <AppIcon name="pen.svg" size={15} />
                  <span>Edit</span>
                </button>
              </div>
            ) : null}

            {captureFeedback ? (
              <div className="enq-panel enq-capture-toast">
                <AppIcon name="tick.svg" size={13} className="enq-ic-accent" />
                <span>{captureFeedback}</span>
              </div>
            ) : null}

            <DemoCursor
              cursorRef={captureCursorRef}
              kind={demoCursorKind}
              clicking={demoClicking}
              visible={autoPlaying}
            />
            </div>
          </div>
        ) : (
          /* Real GPUI Editor window (src/editor_ui.rs) filling exact same viewport dimensions */
          <div
            ref={editorWindowRef}
            className={`enq-editor-window${autoPlaying ? ' is-demo' : ''}`}
            tabIndex={0}
            aria-label="Enquadre GPUI annotation editor preview"
            onPointerDownCapture={() => {
              if (autoPlaying) stopAutoDemo();
            }}
            onKeyDown={onEditorKeyDown}
          >
            {/* Header bar */}
            <div className="enq-ed-header">
              <div className="enq-ed-brand">
                <svg
                  xmlns="http://www.w3.org/2000/svg"
                  viewBox="0 0 48 48"
                  width="18"
                  height="18"
                  fill="none"
                  stroke="#e07a95"
                  strokeWidth="3.8"
                  strokeLinejoin="miter"
                  aria-hidden="true"
                >
                  <circle cx="21" cy="27" r="18" />
                  <path d="M17 4H44V31H17Z" />
                  <path d="M17 9.45A18 18 0 0 1 38.55 31H17Z" fill="#e07a95" stroke="none" />
                </svg>
                <span>Enquadre</span>
              </div>

              <div className="enq-ed-file">
                <AppIcon name="image.svg" size={14} className="enq-ic-file" />
                <span>Capture</span>
                <span className="enq-ed-dims">
                  {outputDims.w} × {outputDims.h}
                </span>
                {headerNotice ? (
                  <span className="enq-ed-notice">
                    {headerNotice.startsWith('Copied') || headerNotice.startsWith('Saved') ? (
                      <AppIcon name="tick.svg" size={12} className="enq-ic-accent" />
                    ) : null}
                    {headerNotice}
                  </span>
                ) : null}
              </div>

              <div className="enq-ed-spacer" />

              <div className="enq-ed-actions">
                <button
                  type="button"
                  className="enq-ed-iconbtn"
                  title="Keyboard shortcuts (?)"
                  aria-label="Keyboard shortcuts"
                  onClick={() => {
                    setShortcutsOpen((v) => !v);
                    setFormatMenuOpen(false);
                  }}
                >
                  <AppIcon name="keyboard.svg" size={15} />
                </button>
                <button
                  type="button"
                  className="enq-ed-iconbtn"
                  title="Copy text (OCR · Ctrl+Shift+C)"
                  aria-label="Copy text with OCR"
                  onClick={handleEditorOcr}
                >
                  <AppIcon name="scan-text.svg" size={15} />
                </button>
                <button
                  type="button"
                  className="enq-ed-iconbtn"
                  title="Undo (Ctrl+Z)"
                  aria-label="Undo"
                  disabled={history.length === 0}
                  onClick={undo}
                >
                  <AppIcon name="undo.svg" size={15} />
                </button>
                <button
                  type="button"
                  className="enq-ed-iconbtn"
                  title="Redo (Ctrl+Y)"
                  aria-label="Redo"
                  disabled={future.length === 0}
                  onClick={redo}
                >
                  <AppIcon name="redo.svg" size={15} />
                </button>

                <button
                  ref={editorCopyBtnRef}
                  type="button"
                  className={`enq-ed-copy${demoHoverEl === 'ed-copy' ? ' is-demo-hover' : ''}${demoActiveEl === 'ed-copy' ? ' is-demo-active' : ''}`}
                  title="Copy image (Ctrl+C)"
                  onClick={handleEditorCopy}
                >
                  <AppIcon
                    name={editorCopyState === 'copied' ? 'tick.svg' : 'copy.svg'}
                    size={15}
                  />
                  <span>{editorCopyState === 'copied' ? 'Copied' : 'Copy'}</span>
                </button>

                <div className="enq-ed-save-wrap">
                  <button
                    type="button"
                    className="enq-ed-save"
                    title={`Save ${format.toUpperCase()} (Ctrl+S)`}
                    onClick={handleEditorSave}
                  >
                    <AppIcon name="download.svg" size={15} />
                    <span>Save {format.toUpperCase()}</span>
                  </button>
                  <button
                    type="button"
                    className="enq-ed-save-more"
                    aria-label="Export format"
                    aria-expanded={formatMenuOpen}
                    onClick={() => {
                      setFormatMenuOpen((v) => !v);
                      setShortcutsOpen(false);
                    }}
                  >
                    <AppIcon name="chevron.svg" size={13} />
                  </button>

                  {formatMenuOpen ? (
                    <div className="enq-panel enq-format-menu">
                      {(['png', 'jpeg', 'webp'] as ExportFormat[]).map((fmt) => (
                        <button
                          key={fmt}
                          type="button"
                          className="enq-format-row"
                          onClick={() => {
                            setFormat(fmt);
                            setFormatMenuOpen(false);
                          }}
                        >
                          <span>{fmt.toUpperCase()} image</span>
                          {format === fmt ? <AppIcon name="tick.svg" size={13} /> : null}
                        </button>
                      ))}
                      <div className="enq-menu-sep" />
                      <div className="enq-quality-row">
                        <span>JPEG quality</span>
                        <div className="enq-quality-step">
                          <button
                            type="button"
                            aria-label="Lower quality"
                            disabled={jpegQuality <= 10}
                            onClick={() => setJpegQuality((q) => Math.max(10, q - 5))}
                          >
                            <AppIcon name="minus.svg" size={12} />
                          </button>
                          <span>{jpegQuality}</span>
                          <button
                            type="button"
                            aria-label="Higher quality"
                            disabled={jpegQuality >= 100}
                            onClick={() => setJpegQuality((q) => Math.min(100, q + 5))}
                          >
                            <AppIcon name="plus.svg" size={12} />
                          </button>
                        </div>
                      </div>
                    </div>
                  ) : null}
                </div>

                <div className="enq-win-ctls">
                  <button
                    type="button"
                    className="enq-win-ctl"
                    aria-label="Back to capture"
                    title="Close editor and return to capture"
                    onClick={() => switchMode('capture')}
                  >
                    <AppIcon name="close.svg" size={13} />
                  </button>
                </div>
              </div>
            </div>

            {/* Alloy 24px dot-grid stage */}
            <div className="enq-ed-stage">
              <div className="enq-ed-floating-top">
                <div className="enq-panel enq-ed-dock" role="toolbar" aria-label="Annotation tools">
                  {EDITOR_TOOLS.map((t, idx) => (
                    <span key={t.id} className="enq-dock-slot">
                      {idx === 6 ? <span className="enq-vdiv" aria-hidden="true" /> : null}
                      <button
                        ref={(el) => {
                          toolBtnRefs.current[t.id] = el;
                        }}
                        type="button"
                        className={`enq-tool-btn${tool === t.id ? ' is-active' : ''}${demoHoverEl === t.id ? ' is-demo-hover' : ''}${demoActiveEl === t.id ? ' is-demo-active' : ''}`}
                        aria-pressed={tool === t.id}
                        title={`${t.label} (${t.numKey ? `${t.numKey} or ` : ''}${t.letterKey})`}
                        onClick={() => {
                          setTool(t.id);
                          setTypingText(null);
                          if (t.id !== 'select') setSelectedIdx(null);
                          if (t.id === 'crop') {
                            enterCropTool();
                          } else {
                            setDraftCrop(null);
                          }
                        }}
                      >
                        <AppIcon name={t.icon} size={15} />
                        {t.numKey ? <span className="enq-tool-num">{t.numKey}</span> : null}
                      </button>
                    </span>
                  ))}
                  <span className="enq-vdiv" aria-hidden="true" />
                  <button
                    type="button"
                    className="enq-tool-btn"
                    title="Rotate 90° (])"
                    aria-label="Rotate 90 degrees"
                    onClick={rotateEditorDoc}
                  >
                    <AppIcon name="rotate.svg" size={15} />
                  </button>
                  <button
                    type="button"
                    className="enq-tool-btn"
                    title="Flip horizontally (F)"
                    aria-label="Flip horizontally"
                    onClick={flipEditorDoc}
                  >
                    <AppIcon name="flip.svg" size={15} />
                  </button>
                  <button
                    type="button"
                    className="enq-tool-btn"
                    title="Reset crop, rotation, and flip (0)"
                    aria-label="Reset orientation and crop"
                    onClick={resetEditorDoc}
                  >
                    <AppIcon name="reset.svg" size={15} />
                  </button>
                </div>

                <div className="enq-panel enq-ed-tray">
                  <span className="enq-tray-badge">{trayLabel}</span>

                  {showColor ? (
                    <>
                      <span className="enq-tray-quiet">Color</span>
                      <div className="enq-swatches">
                        {EDITOR_COLORS.map((hex) => (
                          <button
                            key={hex}
                            type="button"
                            className="enq-swatch-btn"
                            aria-label={`Color ${hex}`}
                            aria-pressed={activeColor === hex}
                            onClick={() => applyColor(hex)}
                          >
                            <span className="enq-swatch-dot" style={{ background: hex }}>
                              {activeColor === hex ? (
                                <AppIcon
                                  name="tick.svg"
                                  size={10}
                                  className={isLightColor(hex) ? 'enq-ic-dark' : 'enq-ic-light'}
                                />
                              ) : null}
                            </span>
                          </button>
                        ))}
                      </div>
                    </>
                  ) : null}

                  {showSize ? (
                    <>
                      {showColor ? <span className="enq-vdiv" aria-hidden="true" /> : null}
                      <label className="enq-slider-wrap">
                        <span className="enq-tray-quiet">Size</span>
                        <input
                          type="range"
                          className="enq-range"
                          min={1}
                          max={8}
                          step={1}
                          value={activeSize}
                          onChange={(e) => applySize(Number(e.target.value))}
                        />
                        <span className="enq-slider-val">{activeSize * 2} px</span>
                      </label>
                    </>
                  ) : null}

                  {activeRedactStyle ? (
                    <>
                      <span className="enq-tray-quiet">Style</span>
                      <div className="enq-seg-group">
                        {(
                          [
                            ['pixelate', 'pixels.svg', 'Pixels'],
                            ['blur', 'blur.svg', 'Blur'],
                            ['black', 'black.svg', 'Black'],
                          ] as [RedactStyle, string, string][]
                        ).map(([st, ic, lbl]) => (
                          <button
                            key={st}
                            type="button"
                            className={`enq-seg-btn${activeRedactStyle === st ? ' is-active' : ''}`}
                            onClick={() => applyRedactStyle(st)}
                          >
                            <AppIcon name={ic} size={13} />
                            <span>{lbl}</span>
                          </button>
                        ))}
                      </div>
                      {activeRedactStyle !== 'black' ? (
                        <>
                          <span className="enq-vdiv" aria-hidden="true" />
                          <label className="enq-slider-wrap">
                            <span className="enq-tray-quiet">Strength</span>
                            <input
                              type="range"
                              className="enq-range"
                              min={0.15}
                              max={1}
                              step={0.05}
                              value={activeStrength}
                              onChange={(e) => applyRedactStrength(Number(e.target.value))}
                            />
                            <span className="enq-slider-val">
                              {Math.round(activeStrength * 100)}%
                            </span>
                          </label>
                        </>
                      ) : null}
                    </>
                  ) : null}

                  {!selectedShape && tool === 'crop' ? (
                    <>
                      <div className="enq-seg-group">
                        {CROP_ASPECTS.map((asp, idx) => (
                          <button
                            key={asp.label}
                            type="button"
                            className={`enq-seg-btn${cropAspectIdx === idx ? ' is-active' : ''}`}
                            onClick={() => setCropAspectIdx(idx)}
                          >
                            {asp.label}
                          </button>
                        ))}
                      </div>
                      {draftCrop ? (
                        <>
                          <span className="enq-vdiv" aria-hidden="true" />
                          <span className="enq-slider-val">
                            {Math.round(draftCrop.w)} × {Math.round(draftCrop.h)}
                          </span>
                        </>
                      ) : null}
                      <button type="button" className="enq-seg-btn is-active" onClick={applyCrop}>
                        <AppIcon name="tick.svg" size={13} />
                        <span>Done</span>
                      </button>
                    </>
                  ) : null}

                  {!selectedShape && tool === 'frame' ? (
                    <>
                      <button
                        type="button"
                        className={`enq-seg-btn${doc.frame.enabled ? ' is-active' : ''}`}
                        onClick={() =>
                          commitDoc((prev) => ({
                            ...prev,
                            frame: { ...prev.frame, enabled: !prev.frame.enabled },
                          }))
                        }
                      >
                        {doc.frame.enabled ? 'On' : 'Off'}
                      </button>
                      <div className="enq-frame-swatches">
                        <button
                          type="button"
                          className={`enq-frame-dot${doc.frame.enabled && doc.frame.background === 'none' ? ' is-active' : ''}`}
                          title="No background"
                          aria-label="No background"
                          onClick={() =>
                            commitDoc((prev) => ({
                              ...prev,
                              frame: { ...prev.frame, enabled: true, background: 'none' },
                            }))
                          }
                        >
                          <AppIcon name="transparency.svg" size={13} />
                        </button>
                        {FRAME_PRESETS.map((preset, idx) => {
                          const isCur =
                            doc.frame.enabled &&
                            doc.frame.background !== 'none' &&
                            doc.frame.background.preset === idx;
                          return (
                            <button
                              key={preset.name}
                              ref={idx === 4 ? solsticeBtnRef : undefined}
                              type="button"
                              className={`enq-frame-dot${isCur ? ' is-active' : ''}${idx === 4 && demoHoverEl === 'solstice' ? ' is-demo-hover' : ''}${idx === 4 && demoActiveEl === 'solstice' ? ' is-demo-active' : ''}`}
                              title={preset.name}
                              aria-label={`Frame background ${preset.name}`}
                              onClick={() =>
                                commitDoc((prev) => ({
                                  ...prev,
                                  frame: {
                                    ...prev.frame,
                                    enabled: true,
                                    background: { preset: idx },
                                  },
                                }))
                              }
                            >
                              <span
                                style={{
                                  background: `linear-gradient(135deg, ${preset.swatch[0]}, ${preset.swatch[1]})`,
                                }}
                              />
                            </button>
                          );
                        })}
                      </div>
                      <span className="enq-vdiv" aria-hidden="true" />
                      <label className="enq-slider-wrap">
                        <span className="enq-tray-quiet">Padding</span>
                        <input
                          type="range"
                          className="enq-range"
                          min={8}
                          max={48}
                          step={4}
                          value={doc.frame.padding}
                          onChange={(e) => {
                            const padding = Number(e.target.value);
                            setDoc((prev) => ({
                              ...prev,
                              frame: { ...prev.frame, enabled: true, padding },
                            }));
                          }}
                        />
                      </label>
                      <button
                        type="button"
                        className={`enq-seg-btn${doc.frame.shadow ? ' is-active' : ''}`}
                        onClick={() =>
                          commitDoc((prev) => ({
                            ...prev,
                            frame: { ...prev.frame, shadow: !prev.frame.shadow },
                          }))
                        }
                      >
                        Shadow
                      </button>
                    </>
                  ) : null}

                  {selectedShape ? (
                    <>
                      <span className="enq-vdiv" aria-hidden="true" />
                      <button
                        type="button"
                        className="enq-ed-iconbtn sm"
                        title="Bring forward"
                        aria-label="Bring forward"
                        onClick={() => {
                          if (selectedIdx === null || selectedIdx >= doc.shapes.length - 1) return;
                          const i = selectedIdx;
                          commitDoc((prev) => {
                            const arr = [...prev.shapes];
                            [arr[i], arr[i + 1]] = [arr[i + 1], arr[i]];
                            return { ...prev, shapes: arr };
                          });
                          setSelectedIdx(i + 1);
                        }}
                      >
                        <AppIcon name="forward.svg" size={13} />
                      </button>
                      <button
                        type="button"
                        className="enq-ed-iconbtn sm"
                        title="Send backward"
                        aria-label="Send backward"
                        onClick={() => {
                          if (selectedIdx === null || selectedIdx <= 0) return;
                          const i = selectedIdx;
                          commitDoc((prev) => {
                            const arr = [...prev.shapes];
                            [arr[i], arr[i - 1]] = [arr[i - 1], arr[i]];
                            return { ...prev, shapes: arr };
                          });
                          setSelectedIdx(i - 1);
                        }}
                      >
                        <AppIcon name="backward.svg" size={13} />
                      </button>
                      <button
                        type="button"
                        className="enq-ed-iconbtn sm"
                        title="Duplicate"
                        aria-label="Duplicate shape"
                        onClick={() => {
                          if (selectedIdx === null) return;
                          const copy = offsetShape(
                            { ...doc.shapes[selectedIdx], id: makeShapeId() },
                            16,
                            16
                          );
                          commitDoc((prev) => ({ ...prev, shapes: [...prev.shapes, copy] }));
                          setSelectedIdx(doc.shapes.length);
                        }}
                      >
                        <AppIcon name="copy.svg" size={13} />
                      </button>
                      <button
                        type="button"
                        className="enq-ed-iconbtn sm"
                        title="Delete (Del)"
                        aria-label="Delete shape"
                        onClick={() => {
                          if (selectedIdx === null) return;
                          const idx = selectedIdx;
                          commitDoc((prev) => ({
                            ...prev,
                            shapes: prev.shapes.filter((_, i) => i !== idx),
                          }));
                          setSelectedIdx(null);
                        }}
                      >
                        <AppIcon name="delete.svg" size={13} />
                      </button>
                    </>
                  ) : tool === 'select' ? (
                    <span className="enq-tray-quiet">Click a drawing to select and drag</span>
                  ) : tool === 'spotlight' ? (
                    <span className="enq-tray-quiet">Drag a box to keep bright</span>
                  ) : tool === 'step' ? (
                    <>
                      <span className="enq-vdiv" aria-hidden="true" />
                      <span className="enq-tray-quiet">Click to place #{nextStepNumber}</span>
                    </>
                  ) : null}
                </div>
              </div>

              {/* Composed screenshot canvas auto-fitted inside the fixed viewport, scrollable when zoomed */}
              <div className="enq-ed-canvas-wrap">
                <div className={`enq-ed-canvas-box${zoom !== null ? ' is-zoomed' : ''}`}>
                  <canvas
                    ref={editorCanvasRef}
                    className={`enq-ed-canvas${tool === 'select' || tool === 'frame' ? '' : ' is-crosshair'}`}
                    style={
                      zoom !== null
                        ? {
                            maxWidth: 'none',
                            maxHeight: 'none',
                            width: Math.max(120, Math.round(outputDims.w * 0.65 * zoom)),
                            height: 'auto',
                          }
                        : undefined
                    }
                    onPointerDown={onEditorCanvasDown}
                    onPointerMove={onEditorCanvasMove}
                    onPointerUp={onEditorCanvasUp}
                  />

                  {typingText ? (
                    <div className="enq-text-overlay">
                      <input
                        type="text"
                        autoFocus
                        className="enq-text-input"
                        placeholder="Type label, press Enter"
                        value={typingText.value}
                        style={{ color }}
                        onChange={(e) => setTypingText({ ...typingText, value: e.target.value })}
                        onKeyDown={(e) => {
                          if (e.key === 'Enter') {
                            e.preventDefault();
                            commitTypedText();
                          } else if (e.key === 'Escape') {
                            setTypingText(null);
                          }
                        }}
                        onBlur={commitTypedText}
                      />
                    </div>
                  ) : null}
                </div>
              </div>

              {shortcutsOpen ? (
                <div className="enq-panel enq-shortcuts-card">
                  <div className="enq-shortcuts-head">
                    <span>Shortcuts</span>
                    <button
                      type="button"
                      className="enq-ed-iconbtn sm"
                      aria-label="Close shortcuts"
                      onClick={() => setShortcutsOpen(false)}
                    >
                      <AppIcon name="close.svg" size={12} />
                    </button>
                  </div>
                  <div className="enq-shortcuts-grid">
                    <span>Tools 1 to 9</span>
                    <kbd>1-9</kbd>
                    <span>Spotlight / Step</span>
                    <kbd>S / N</kbd>
                    <span>Rotate / Flip</span>
                    <kbd>] / F</kbd>
                    <span>Undo / Redo</span>
                    <kbd>Ctrl+Z / Y</kbd>
                    <span>Delete selected</span>
                    <kbd>Del</kbd>
                  </div>
                </div>
              ) : null}

              <div className="enq-panel enq-zoom-pill">
                <button
                  type="button"
                  className="enq-ed-iconbtn sm"
                  title="Zoom out"
                  aria-label="Zoom out"
                  onClick={() =>
                    setZoom((z) => Math.max(0.5, Number(((z ?? 1) - 0.15).toFixed(2))))
                  }
                >
                  <AppIcon name="minus.svg" size={13} />
                </button>
                <button
                  type="button"
                  className="enq-zoom-val"
                  title="Reset to 100%"
                  onClick={() => setZoom(1)}
                >
                  {zoomPercent}%
                </button>
                <button
                  type="button"
                  className="enq-ed-iconbtn sm"
                  title="Zoom in"
                  aria-label="Zoom in"
                  onClick={() =>
                    setZoom((z) => Math.min(1.6, Number(((z ?? 1) + 0.15).toFixed(2))))
                  }
                >
                  <AppIcon name="plus.svg" size={13} />
                </button>
                <button
                  type="button"
                  className={`enq-zoom-fit${zoom === null ? ' is-fitted' : ''}`}
                  onClick={() => setZoom(null)}
                >
                  Fit
                </button>
              </div>
            </div>

            <DemoCursor
              cursorRef={editorCursorRef}
              kind={demoCursorKind}
              clicking={demoClicking}
              visible={autoPlaying}
            />
          </div>
        )}
      </div>

      <p className="demo-caption">
        {autoPlaying
          ? 'Click anywhere inside the preview to take control and test it live.'
          : mode === 'capture'
            ? 'Click a window to snap, drag a custom region, or press Edit to annotate.'
            : 'Draw with any tool, try Redact or Frame presets, or export PNG, JPEG, or WebP.'}
      </p>
    </div>
  );
}
