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
const CAPTURE_LOOP_MS = 8600;
const EDITOR_LOOP_MS = 10400;

function easeInOut(t: number): number {
  const x = Math.max(0, Math.min(1, t));
  return x < 0.5 ? 4 * x * x * x : 1 - Math.pow(-2 * x + 2, 3) / 2;
}

function lerp(a: number, b: number, t: number): number {
  return a + (b - a) * t;
}

function lerpPt(a: Pt, b: Pt, t: number): Pt {
  const e = easeInOut(t);
  return { x: lerp(a.x, b.x, e), y: lerp(a.y, b.y, e) };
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
  const [demoShortcutBadge, setDemoShortcutBadge] = useState(false);
  const [demoCopiedBar, setDemoCopiedBar] = useState(false);
  const [demoHoverBtn, setDemoHoverBtn] = useState<'copy' | 'edit' | null>(null);

  const captureCursorRef = useRef<HTMLDivElement | null>(null);
  const editorCursorRef = useRef<HTMLDivElement | null>(null);
  const copyBarBtnRef = useRef<HTMLButtonElement | null>(null);
  const editBarBtnRef = useRef<HTMLButtonElement | null>(null);
  const editorWindowRef = useRef<HTMLDivElement | null>(null);
  const editorCopyBtnRef = useRef<HTMLButtonElement | null>(null);
  const solsticeBtnRef = useRef<HTMLButtonElement | null>(null);
  const toolBtnRefs = useRef<Partial<Record<EditorTool, HTMLButtonElement | null>>>({});

  // ---- Offscreen 2x frozen desktop bitmap + visible capture canvas ----
  const desktopBitmapRef = useRef<HTMLCanvasElement | null>(null);
  const captureViewRef = useRef<HTMLCanvasElement | null>(null);
  const captureStageRef = useRef<HTMLDivElement | null>(null);
  const actionBarRef = useRef<HTMLDivElement | null>(null);

  // ---- Capture screen state (mirrors src/selector.rs) ----
  const [snapEnabled, setSnapEnabled] = useState(true);
  const [captureRect, setCaptureRect] = useState<Rect>(DEFAULT_CAPTURE_RECT);
  const [lastCaptureRect, setLastCaptureRect] = useState<Rect>(DEFAULT_CAPTURE_RECT);
  const [selected, setSelected] = useState(true);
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
      setSelected(true);
      setCaptureRect(DEFAULT_CAPTURE_RECT);
      setDoc(settledEditorShowcaseDoc());
      setTool('frame');
    }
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
  }, [mode, selected, dragStart, captureFeedback, demoCopiedBar]);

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
    setAutoPlaying(false);
    setDemoClicking(false);
    setDemoShortcutBadge(false);
    setDemoCopiedBar(false);
    setDemoHoverBtn(null);
    setDemoCursorKind('arrow');
  }, []);

  // ---- Choreographed looping Capture screen demo ----
  useEffect(() => {
    if (!autoPlaying || mode !== 'capture') return;
    let rafId = 0;
    const startedAt = performance.now();
    let lastPhase = '';
    let lastDragKey = '';

    const termWin = DESKTOP_SNAP_TARGETS[3].rect;
    const docsTable = DESKTOP_SNAP_TARGETS[0].rect;
    const dragOrigin: Pt = { x: 44, y: 134 };
    const dragEnd: Pt = { x: 520, y: 340 };

    const stagePoint = (lx: number, ly: number): Pt => {
      const el = captureStageRef.current;
      const w = el?.clientWidth || DESKTOP_W;
      const h = el?.clientHeight || DESKTOP_H;
      return { x: (lx / DESKTOP_W) * w, y: (ly / DESKTOP_H) * h };
    };

    const buttonCenter = (btn: HTMLButtonElement | null, fallback: Pt): Pt => {
      const stage = captureStageRef.current;
      if (!stage || !btn) return fallback;
      const sr = stage.getBoundingClientRect();
      const br = btn.getBoundingClientRect();
      if (br.width === 0 || br.height === 0) return fallback;
      return {
        x: br.left - sr.left - stage.clientLeft + br.width / 2,
        y: br.top - sr.top - stage.clientTop + br.height / 2,
      };
    };

    const setCursorPos = (pt: Pt) => {
      if (captureCursorRef.current) {
        captureCursorRef.current.style.transform = `translate3d(${pt.x.toFixed(1)}px, ${pt.y.toFixed(1)}px, 0)`;
      }
    };

    const tick = (now: number) => {
      const elapsed = (now - startedAt) % CAPTURE_LOOP_MS;

      if (elapsed < 750) {
        if (lastPhase !== 'intro') {
          lastPhase = 'intro';
          setDemoShortcutBadge(true);
          setSelected(false);
          setDragStart(null);
          setHoverTarget(null);
          setDemoCopiedBar(false);
          setDemoHoverBtn(null);
          setDemoClicking(false);
          setDemoCursorKind('arrow');
        }
        const p = lerpPt(stagePoint(710, 415), stagePoint(668, 205), elapsed / 750);
        setCursorPos(p);
      } else if (elapsed < 1800) {
        if (lastPhase !== 'snap-term') {
          lastPhase = 'snap-term';
          setDemoShortcutBadge(false);
          setHoverTarget(termWin);
          setSelected(false);
          setDemoCursorKind('crosshair');
        }
        const p = lerpPt(stagePoint(668, 205), stagePoint(640, 212), (elapsed - 750) / 1050);
        setCursorPos(p);
      } else if (elapsed < 2900) {
        if (lastPhase !== 'snap-table') {
          lastPhase = 'snap-table';
          setHoverTarget(docsTable);
        }
        const p = lerpPt(stagePoint(640, 212), stagePoint(280, 236), (elapsed - 1800) / 1100);
        setCursorPos(p);
      } else if (elapsed < 3400) {
        if (lastPhase !== 'prep-drag') {
          lastPhase = 'prep-drag';
          setHoverTarget(null);
        }
        const p = lerpPt(stagePoint(280, 236), stagePoint(dragOrigin.x, dragOrigin.y), (elapsed - 2900) / 500);
        setCursorPos(p);
      } else if (elapsed < 4800) {
        const progress = easeInOut((elapsed - 3400) / 1400);
        const curX = Math.round(lerp(dragOrigin.x, dragEnd.x, progress));
        const curY = Math.round(lerp(dragOrigin.y, dragEnd.y, progress));
        if (lastPhase !== 'drag') {
          lastPhase = 'drag';
          setDragStart(dragOrigin);
          setSelected(false);
          setDemoClicking(true);
        }
        const dragKey = `${curX},${curY}`;
        if (dragKey !== lastDragKey) {
          lastDragKey = dragKey;
          setCaptureRect({
            x: dragOrigin.x,
            y: dragOrigin.y,
            w: Math.max(16, curX - dragOrigin.x),
            h: Math.max(16, curY - dragOrigin.y),
          });
        }
        setCursorPos(stagePoint(curX, curY));
      } else if (elapsed < 5400) {
        if (lastPhase !== 'release') {
          lastPhase = 'release';
          setDragStart(null);
          setSelected(true);
          setDemoClicking(false);
          setDemoCursorKind('arrow');
          setCaptureRect({
            x: dragOrigin.x,
            y: dragOrigin.y,
            w: dragEnd.x - dragOrigin.x,
            h: dragEnd.y - dragOrigin.y,
          });
        }
        setCursorPos(stagePoint(dragEnd.x, dragEnd.y));
      } else if (elapsed < 6250) {
        if (lastPhase !== 'to-copy') {
          lastPhase = 'to-copy';
          setDemoHoverBtn(null);
        }
        const target = buttonCenter(copyBarBtnRef.current, stagePoint(308, 368));
        setCursorPos(lerpPt(stagePoint(dragEnd.x, dragEnd.y), target, (elapsed - 5400) / 850));
      } else if (elapsed < 6650) {
        if (lastPhase !== 'click-copy') {
          lastPhase = 'click-copy';
          setDemoHoverBtn('copy');
          setDemoClicking(true);
          setDemoCopiedBar(true);
        }
        setCursorPos(buttonCenter(copyBarBtnRef.current, stagePoint(308, 368)));
      } else if (elapsed < 7950) {
        if (lastPhase !== 'to-edit') {
          lastPhase = 'to-edit';
          setDemoClicking(false);
          setDemoHoverBtn('edit');
        }
        const from = buttonCenter(copyBarBtnRef.current, stagePoint(308, 368));
        const to = buttonCenter(editBarBtnRef.current, stagePoint(478, 368));
        setCursorPos(lerpPt(from, to, Math.min(1, (elapsed - 6650) / 650)));
      } else {
        if (lastPhase !== 'settle') {
          lastPhase = 'settle';
          setDemoHoverBtn(null);
        }
        setCursorPos(buttonCenter(editBarBtnRef.current, stagePoint(478, 368)));
      }

      rafId = requestAnimationFrame(tick);
    };

    // Place the cursor on frame 0 so it never flashes at (0, 0) on mount or tab switch.
    setCursorPos(stagePoint(710, 415));
    rafId = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(rafId);
  }, [autoPlaying, mode]);

  // ---- Choreographed looping Annotation editor demo ----
  useEffect(() => {
    if (!autoPlaying || mode !== 'editor') return;

    // Ensure the looping editor demo always starts from the clean benchmark table capture.
    if (desktopBitmapRef.current) {
      capturedCanvasRef.current = cropDesktopCanvas(
        desktopBitmapRef.current,
        DEFAULT_CAPTURE_RECT,
        DESKTOP_SCALE
      );
    }

    let rafId = 0;
    const startedAt = performance.now();
    let lastPhase = '';
    let lastAnimKey = '';

    const arrowFrom: Pt = { x: 580, y: 278 };
    const arrowTo: Pt = { x: 448, y: 112 };
    const stepAt: Pt = { x: 714, y: 108 };
    const redactStart: Pt = { x: 26, y: 324 };
    const redactEnd: Pt = { x: 910, y: 380 };

    const winPt = (nx: number, ny: number): Pt => {
      const win = editorWindowRef.current;
      const w = win?.clientWidth || DESKTOP_W;
      const h = win?.clientHeight || DESKTOP_H;
      return { x: nx * w, y: ny * h };
    };

    const elCenter = (el: HTMLElement | null | undefined, fallback: Pt): Pt => {
      const win = editorWindowRef.current;
      if (!win || !el) return fallback;
      const wr = win.getBoundingClientRect();
      const er = el.getBoundingClientRect();
      if (er.width === 0 || er.height === 0) return fallback;
      return {
        x: er.left - wr.left - win.clientLeft + er.width / 2,
        y: er.top - wr.top - win.clientTop + er.height / 2,
      };
    };

    const canvasPt = (docX: number, docY: number): Pt => {
      const win = editorWindowRef.current;
      const canvas = editorCanvasRef.current;
      if (!win || !canvas || canvas.width === 0 || canvas.height === 0) {
        return winPt(0.5, 0.65);
      }
      const wr = win.getBoundingClientRect();
      const cr = canvas.getBoundingClientRect();
      return {
        x: cr.left - wr.left - win.clientLeft + (docX / canvas.width) * cr.width,
        y: cr.top - wr.top - win.clientTop + (docY / canvas.height) * cr.height,
      };
    };

    const setCursorPos = (pt: Pt) => {
      if (editorCursorRef.current) {
        editorCursorRef.current.style.transform = `translate3d(${pt.x.toFixed(1)}px, ${pt.y.toFixed(1)}px, 0)`;
      }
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
        w: Math.max(12, endX - redactStart.x),
        h: Math.max(12, endY - redactStart.y),
      },
      style: 'pixelate',
      strength: 0.55,
    });

    const tick = (now: number) => {
      const elapsed = (now - startedAt) % EDITOR_LOOP_MS;

      if (elapsed < 750) {
        if (lastPhase !== 'ed-reset') {
          lastPhase = 'ed-reset';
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
          setDemoCursorKind('crosshair');
        }
        const from = winPt(0.74, 0.84);
        const to = canvasPt(arrowFrom.x, arrowFrom.y);
        setCursorPos(lerpPt(from, to, elapsed / 750));
      } else if (elapsed < 2150) {
        const p = easeInOut((elapsed - 750) / 1400);
        const cur: Pt = {
          x: Math.round(lerp(arrowFrom.x, arrowTo.x, p)),
          y: Math.round(lerp(arrowFrom.y, arrowTo.y, p)),
        };
        if (lastPhase !== 'ed-arrow') {
          lastPhase = 'ed-arrow';
          setDemoClicking(true);
          setDemoCursorKind('crosshair');
        }
        const key = `a:${cur.x},${cur.y}`;
        if (key !== lastAnimKey) {
          lastAnimKey = key;
          setDoc({ ...defaultDoc(), shapes: [arrowShape(cur)] });
        }
        setCursorPos(canvasPt(cur.x, cur.y));
      } else if (elapsed < 2950) {
        if (lastPhase !== 'ed-to-step-btn') {
          lastPhase = 'ed-to-step-btn';
          setDemoClicking(false);
          setDemoCursorKind('arrow');
          setDoc({ ...defaultDoc(), shapes: [arrowShape(arrowTo)] });
        }
        const from = canvasPt(arrowTo.x, arrowTo.y);
        const to = elCenter(toolBtnRefs.current.step, winPt(0.66, 0.16));
        setCursorPos(lerpPt(from, to, (elapsed - 2150) / 800));
      } else if (elapsed < 3150) {
        if (lastPhase !== 'ed-click-step-btn') {
          lastPhase = 'ed-click-step-btn';
          setTool('step');
          setDemoClicking(true);
        }
        setCursorPos(elCenter(toolBtnRefs.current.step, winPt(0.66, 0.16)));
      } else if (elapsed < 3750) {
        if (lastPhase !== 'ed-move-step') {
          lastPhase = 'ed-move-step';
          setDemoClicking(false);
          setDemoCursorKind('crosshair');
        }
        const from = elCenter(toolBtnRefs.current.step, winPt(0.66, 0.16));
        const to = canvasPt(stepAt.x, stepAt.y);
        setCursorPos(lerpPt(from, to, (elapsed - 3150) / 600));
      } else if (elapsed < 4150) {
        if (lastPhase !== 'ed-place-step') {
          lastPhase = 'ed-place-step';
          setDemoClicking(true);
          setDoc({ ...defaultDoc(), shapes: [arrowShape(arrowTo), stepShape] });
        }
        setCursorPos(canvasPt(stepAt.x, stepAt.y));
      } else if (elapsed < 4850) {
        if (lastPhase !== 'ed-to-redact-btn') {
          lastPhase = 'ed-to-redact-btn';
          setDemoClicking(false);
          setDemoCursorKind('arrow');
        }
        const from = canvasPt(stepAt.x, stepAt.y);
        const to = elCenter(toolBtnRefs.current.redact, winPt(0.55, 0.16));
        setCursorPos(lerpPt(from, to, (elapsed - 4150) / 700));
      } else if (elapsed < 5030) {
        if (lastPhase !== 'ed-click-redact-btn') {
          lastPhase = 'ed-click-redact-btn';
          setTool('redact');
          setDemoClicking(true);
        }
        setCursorPos(elCenter(toolBtnRefs.current.redact, winPt(0.55, 0.16)));
      } else if (elapsed < 5450) {
        if (lastPhase !== 'ed-move-redact') {
          lastPhase = 'ed-move-redact';
          setDemoClicking(false);
          setDemoCursorKind('crosshair');
        }
        const from = elCenter(toolBtnRefs.current.redact, winPt(0.55, 0.16));
        const to = canvasPt(redactStart.x, redactStart.y);
        setCursorPos(lerpPt(from, to, (elapsed - 5030) / 420));
      } else if (elapsed < 6550) {
        const p = easeInOut((elapsed - 5450) / 1100);
        const ex = Math.round(lerp(redactStart.x + 24, redactEnd.x, p));
        const ey = Math.round(lerp(redactStart.y + 16, redactEnd.y, p));
        if (lastPhase !== 'ed-drag-redact') {
          lastPhase = 'ed-drag-redact';
          setDemoClicking(true);
        }
        const key = `r:${ex},${ey}`;
        if (key !== lastAnimKey) {
          lastAnimKey = key;
          setDoc({
            ...defaultDoc(),
            shapes: [arrowShape(arrowTo), stepShape, redactShape(ex, ey)],
          });
        }
        setCursorPos(canvasPt(ex, ey));
      } else if (elapsed < 7250) {
        if (lastPhase !== 'ed-to-frame-btn') {
          lastPhase = 'ed-to-frame-btn';
          setDemoClicking(false);
          setDemoCursorKind('arrow');
          setDoc({
            ...defaultDoc(),
            shapes: [arrowShape(arrowTo), stepShape, redactShape(redactEnd.x, redactEnd.y)],
          });
        }
        const from = canvasPt(redactEnd.x, redactEnd.y);
        const to = elCenter(toolBtnRefs.current.frame, winPt(0.61, 0.16));
        setCursorPos(lerpPt(from, to, (elapsed - 6550) / 700));
      } else if (elapsed < 7430) {
        if (lastPhase !== 'ed-click-frame-btn') {
          lastPhase = 'ed-click-frame-btn';
          setTool('frame');
          setDemoClicking(true);
        }
        setCursorPos(elCenter(toolBtnRefs.current.frame, winPt(0.61, 0.16)));
      } else if (elapsed < 8050) {
        if (lastPhase !== 'ed-move-solstice') {
          lastPhase = 'ed-move-solstice';
          setDemoClicking(false);
        }
        const from = elCenter(toolBtnRefs.current.frame, winPt(0.61, 0.16));
        const to = elCenter(solsticeBtnRef.current, winPt(0.45, 0.25));
        setCursorPos(lerpPt(from, to, (elapsed - 7430) / 620));
      } else if (elapsed < 8250) {
        if (lastPhase !== 'ed-apply-frame') {
          lastPhase = 'ed-apply-frame';
          setDemoClicking(true);
          setDoc(settledEditorShowcaseDoc());
        }
        setCursorPos(elCenter(solsticeBtnRef.current, winPt(0.45, 0.25)));
      } else if (elapsed < 8650) {
        if (lastPhase !== 'ed-to-copy') {
          lastPhase = 'ed-to-copy';
          setDemoClicking(false);
        }
        const from = elCenter(solsticeBtnRef.current, winPt(0.45, 0.25));
        const to = elCenter(editorCopyBtnRef.current, winPt(0.72, 0.05));
        setCursorPos(lerpPt(from, to, (elapsed - 8250) / 400));
      } else if (elapsed < 9150) {
        if (lastPhase !== 'ed-click-copy') {
          lastPhase = 'ed-click-copy';
          setDemoClicking(true);
          setEditorCopyState('copied');
        }
        setCursorPos(elCenter(editorCopyBtnRef.current, winPt(0.72, 0.05)));
      } else {
        if (lastPhase !== 'ed-hold') {
          lastPhase = 'ed-hold';
          setDemoClicking(false);
        }
        setCursorPos(elCenter(editorCopyBtnRef.current, winPt(0.72, 0.05)));
      }

      rafId = requestAnimationFrame(tick);
    };

    setCursorPos(winPt(0.74, 0.84));
    rafId = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(rafId);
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
    for (const target of DESKTOP_SNAP_TARGETS) {
      const r = target.rect;
      if (pt.x >= r.x && pt.x <= r.x + r.w && pt.y >= r.y && pt.y <= r.y + r.h) {
        return r;
      }
    }
    return null;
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

  const rotateEditorDoc = () => {
    const source = capturedCanvasRef.current;
    if (!source) return;
    const next = rotateDocClockwise(doc, source.width, source.height);
    commitDoc(() => next);
    if (tool === 'crop') enterCropTool(next);
  };

  const flipEditorDoc = () => {
    const source = capturedCanvasRef.current;
    if (!source) return;
    const next = flipDocHorizontal(doc, source.width, source.height);
    commitDoc(() => next);
    if (tool === 'crop') enterCropTool(next);
  };

  const resetEditorDoc = () => {
    const source = capturedCanvasRef.current;
    if (!source) return;
    const next = resetDocOrientationAndCrop(doc, source.width, source.height);
    commitDoc(() => next);
    if (tool === 'crop') enterCropTool(next);
  };

  const applyCrop = () => {
    if (!draftCrop || draftCrop.w < 16 || draftCrop.h < 16) {
      setTool('select');
      setDraftCrop(null);
      return;
    }
    const source = capturedCanvasRef.current;
    if (source) {
      const { w, h } = getOrientedSize(source.width, source.height, doc.turns);
      const isWhole =
        Math.round(draftCrop.x) <= 0 &&
        Math.round(draftCrop.y) <= 0 &&
        Math.round(draftCrop.w) >= w &&
        Math.round(draftCrop.h) >= h;
      commitDoc((prev) => ({ ...prev, crop: isWhole ? null : draftCrop }));
    } else {
      commitDoc((prev) => ({ ...prev, crop: draftCrop }));
    }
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
    setMode('capture');
    setAutoPlaying(!prefersReduced);
    if (prefersReduced) {
      setSelected(true);
      setCaptureRect(DEFAULT_CAPTURE_RECT);
    }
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
                onClick={() => setAutoPlaying(true)}
                title="Replay looping preview"
              >
                Replay demo
              </button>
            </>
          )}
        </div>
      </div>

      {/* Shared locked viewport so Capture screen and Annotation editor match 1:1 in width and height */}
      <div className="enq-demo-viewport">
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

            {!activeStageRect ? <div className="enq-full-dim" /> : null}

            {/* Subtle shortcut toast at start of capture loop */}
            {demoShortcutBadge ? (
              <div className="enq-panel enq-shortcut-toast">
                <kbd>Ctrl+PrtSc</kbd>
              </div>
            ) : null}

            {/* Exact 1px #e07a95 outline + surrounding dim */}
            {activeStageRect ? (
              <div
                className="enq-sel-box"
                style={{
                  left: activeStageRect.x,
                  top: activeStageRect.y,
                  width: activeStageRect.w,
                  height: activeStageRect.h,
                }}
              />
            ) : null}

            {/* Exact src/chrome.rs::badge (scaled to exported pixel dimensions) */}
            {activeStageRect && activeLogicalRect && badgePos ? (
              <div
                className="enq-panel enq-size-badge"
                style={{ transform: `translate(${badgePos.x}px, ${badgePos.y}px)` }}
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
                  className={`enq-bar-btn${demoHoverBtn === 'copy' ? ' is-demo-hover' : ''}`}
                  onClick={handleCaptureCopy}
                >
                  <AppIcon name={demoCopiedBar ? 'tick.svg' : 'copy.svg'} size={15} />
                  <span>{demoCopiedBar ? 'Copied' : 'Copy'}</span>
                </button>
                <button type="button" className="enq-bar-btn" onClick={handleCaptureSave}>
                  <AppIcon name="download.svg" size={15} />
                  <span>Save</span>
                </button>
                <button
                  ref={editBarBtnRef}
                  type="button"
                  className={`enq-bar-btn${demoHoverBtn === 'edit' ? ' is-demo-hover' : ''}`}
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
                  className="enq-ed-copy"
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
                        className={`enq-tool-btn${tool === t.id ? ' is-active' : ''}`}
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
                              className={`enq-frame-dot${isCur ? ' is-active' : ''}`}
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
