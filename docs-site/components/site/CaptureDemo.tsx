'use client';

import { useEffect, useMemo, useRef, useState } from 'react';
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
  resetDocOrientationAndCrop,
  rotateDocClockwise,
  hitTestShapes,
  isLightColor,
  markerOnRgb,
  offsetShape,
  paintMockDesktop,
  type EditorDoc,
  type EditorTool,
  type ExportFormat,
  type Pt,
  type Rect,
  type RedactStyle,
  type Shape,
} from '@/lib/site/enquadreEngine';

const DESKTOP_SCALE = 2;
const LOUPE_SPAN = 11;
const LOUPE_PX = 110;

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

function defaultDoc(): EditorDoc {
  return {
    shapes: [],
    turns: 0,
    flip: false,
    crop: null,
    frame: {
      enabled: false,
      background: { preset: 0 },
      padding: 28,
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

  // ---- Offscreen 2x frozen desktop bitmap + visible capture canvas + pixel loupe canvas ----
  const desktopBitmapRef = useRef<HTMLCanvasElement | null>(null);
  const captureViewRef = useRef<HTMLCanvasElement | null>(null);
  const loupeCanvasRef = useRef<HTMLCanvasElement | null>(null);
  const captureStageRef = useRef<HTMLDivElement | null>(null);
  const actionBarRef = useRef<HTMLDivElement | null>(null);

  // ---- Capture screen state (mirrors src/selector.rs) ----
  const [snapEnabled, setSnapEnabled] = useState(true);
  const [loupeEnabled, setLoupeEnabled] = useState(true);
  const [captureRect, setCaptureRect] = useState<Rect>(DEFAULT_CAPTURE_RECT);
  const [lastCaptureRect, setLastCaptureRect] = useState<Rect>(DEFAULT_CAPTURE_RECT);
  const [selected, setSelected] = useState(true);
  const [hoverTarget, setHoverTarget] = useState<Rect | null>(null);
  const [dragStart, setDragStart] = useState<Pt | null>(null);
  const [pointer, setPointer] = useState<Pt | null>(null);
  const [overBar, setOverBar] = useState(false);
  const [captureFeedback, setCaptureFeedback] = useState<string | null>(null);
  const [stageDims, setStageDims] = useState({ w: DESKTOP_W, h: DESKTOP_H, barW: 266, barH: 40 });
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

  // Paint the 11x11 nearest-neighbor pixel magnifier loupe from the real frozen desktop bitmap.
  useEffect(() => {
    if (mode !== 'capture' || !loupeEnabled || !pointer || overBar) return;
    const desktop = desktopBitmapRef.current;
    const loupe = loupeCanvasRef.current;
    if (!desktop || !loupe) return;

    const ctx = loupe.getContext('2d');
    if (!ctx) return;

    const px = Math.round(pointer.x * DESKTOP_SCALE);
    const py = Math.round(pointer.y * DESKTOP_SCALE);
    const half = Math.floor(LOUPE_SPAN / 2);

    ctx.imageSmoothingEnabled = false;
    ctx.fillStyle = '#131315';
    ctx.fillRect(0, 0, LOUPE_PX, LOUPE_PX);
    ctx.drawImage(
      desktop,
      px - half,
      py - half,
      LOUPE_SPAN,
      LOUPE_SPAN,
      0,
      0,
      LOUPE_PX,
      LOUPE_PX
    );

    // Center pixel outline using exact luminance contrast marker (src/win/overlay.rs::paint_loupe).
    const dctx = desktop.getContext('2d');
    let marker = '#ffffff';
    if (dctx && px >= 0 && py >= 0 && px < desktop.width && py < desktop.height) {
      const sample = dctx.getImageData(px, py, 1, 1).data;
      marker = markerOnRgb(sample[0], sample[1], sample[2]);
    }
    const cell = LOUPE_PX / LOUPE_SPAN;
    const cxy = half * cell;
    ctx.strokeStyle = marker;
    ctx.lineWidth = 1.5;
    ctx.strokeRect(cxy + 0.75, cxy + 0.75, cell - 1.5, cell - 1.5);
  }, [mode, loupeEnabled, pointer, overBar]);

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
    if ((e.target as HTMLElement).closest('button')) return;
    const pt = stageToLogical(e.clientX, e.clientY);
    setDragStart(pt);
    setSelected(false);
    setCaptureFeedback(null);
    e.currentTarget.setPointerCapture(e.pointerId);
  };

  const onCapturePointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    const pt = stageToLogical(e.clientX, e.clientY);
    setPointer(pt);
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
    const key = e.key.toLowerCase();
    if (key === 'w') {
      setSnapEnabled((v) => !v);
      e.preventDefault();
      return;
    }
    if (key === 'm') {
      setLoupeEnabled((v) => !v);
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
            w: Math.max(24, Math.min(DESKTOP_W - r.x, r.w + (key === 'arrowright' ? step : key === 'arrowleft' ? -step : 0))),
            h: Math.max(24, Math.min(DESKTOP_H - r.y, r.h + (key === 'arrowdown' ? step : key === 'arrowup' ? -step : 0))),
          };
        }
        return {
          ...r,
          x: Math.max(0, Math.min(DESKTOP_W - r.w, r.x + (key === 'arrowright' ? step : key === 'arrowleft' ? -step : 0))),
          y: Math.max(0, Math.min(DESKTOP_H - r.h, r.y + (key === 'arrowdown' ? step : key === 'arrowup' ? -step : 0))),
        };
      });
    }
  };

  // ---- Real Copy / Save / Edit actions from the capture screen ----
  const copyCanvasPng = async (canvas: HTMLCanvasElement): Promise<boolean> => {
    if (typeof navigator === 'undefined' || !navigator.clipboard?.write || typeof ClipboardItem === 'undefined') {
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

  const downloadCanvas = (canvas: HTMLCanvasElement, fmt: ExportFormat, quality: number, filename: string) => {
    const mime = fmt === 'png' ? 'image/png' : fmt === 'jpeg' ? 'image/jpeg' : 'image/webp';
    const dataUrl = canvas.toDataURL(mime, fmt === 'jpeg' ? quality / 100 : undefined);
    const a = document.createElement('a');
    a.href = dataUrl;
    a.download = filename;
    a.click();
  };

  const handleCaptureCopy = async () => {
    const desktop = desktopBitmapRef.current;
    if (!desktop) return;
    const cropped = cropDesktopCanvas(desktop, captureRect, DESKTOP_SCALE);
    const ok = await copyCanvasPng(cropped);
    flashCaptureMsg(ok ? 'Copied PNG' : 'Saved unavailable: browser blocked image clipboard');
  };

  const handleCaptureSave = () => {
    const desktop = desktopBitmapRef.current;
    if (!desktop) return;
    const cropped = cropDesktopCanvas(desktop, captureRect, DESKTOP_SCALE);
    downloadCanvas(cropped, 'png', 100, 'enquadre-capture.png');
    flashCaptureMsg('Saved PNG');
  };

  const openInEditor = (rectToEdit: Rect) => {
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
    setFormatMenuOpen(false);
    setShortcutsOpen(false);
    const pt = editorClientToDocPt(e.clientX, e.clientY);
    if (!pt) return;

    if (tool === 'frame') return;

    if (tool === 'crop') {
      const canvas = editorCanvasRef.current;
      if (!canvas) return;
      const r = canvas.getBoundingClientRect();
      const sx = Math.max(0, Math.min(canvas.width, ((e.clientX - r.left) / Math.max(1, r.width)) * canvas.width));
      const sy = Math.max(0, Math.min(canvas.height, ((e.clientY - r.top) / Math.max(1, r.height)) * canvas.height));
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

    // Drag-to-create tools: pen, arrow, rectangle, highlight, redact, spotlight.
    const id = makeShapeId();
    let initial: Shape;
    if (tool === 'pen') {
      initial = { id, kind: 'pen', points: [pt], color, size: Math.max(2, size * 1.4) };
    } else if (tool === 'arrow') {
      initial = { id, kind: 'arrow', from: pt, to: pt, color, size: Math.max(3, size * 1.4) };
    } else if (tool === 'rectangle') {
      initial = { id, kind: 'rectangle', rect: { x: pt.x, y: pt.y, w: 1, h: 1 }, color, size: Math.max(3, size * 1.4) };
    } else if (tool === 'highlight') {
      initial = { id, kind: 'highlight', rect: { x: pt.x, y: pt.y, w: 1, h: 1 }, color };
    } else if (tool === 'redact') {
      initial = { id, kind: 'redact', rect: { x: pt.x, y: pt.y, w: 1, h: 1 }, style: redactStyle, strength: redactStrength };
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
      const cx = Math.max(0, Math.min(canvas.width, ((e.clientX - r.left) / Math.max(1, r.width)) * canvas.width));
      const cy = Math.max(0, Math.min(canvas.height, ((e.clientY - r.top) / Math.max(1, r.height)) * canvas.height));
      let w = Math.max(24, Math.abs(cx - drag.start.x));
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
          if (s.kind === 'rectangle' || s.kind === 'highlight' || s.kind === 'redact' || s.kind === 'spotlight') {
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
        // Fall through to status notice without claiming clipboard write succeeded.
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

  // Loupe placement matching src/win/overlay.rs::loupe_rect (flips left/up near edges).
  const loupePos = useMemo(() => {
    if (!pointer) return null;
    const px = pointer.x * sx;
    const py = pointer.y * sy;
    const gap = 18;
    const labelH = 28;
    const left = px + gap + LOUPE_PX <= stageDims.w - 6 ? px + gap : Math.max(6, px - gap - LOUPE_PX);
    const top =
      py + gap + LOUPE_PX + labelH <= stageDims.h - 6
        ? py + gap
        : Math.max(6, py - gap - LOUPE_PX - labelH);
    return { left, top };
  }, [pointer, sx, sy, stageDims.w, stageDims.h]);

  // Determine which tray controls show (mirrors src/editor_ui.rs::tray).
  const trayLabel = selectedShape
    ? 'Selection'
    : EDITOR_TOOLS.find((t) => t.id === tool)?.shortLabel ?? '';

  const showColor = selectedShape
    ? selectedShape.kind !== 'redact' && selectedShape.kind !== 'spotlight'
    : ['pen', 'arrow', 'rectangle', 'text', 'highlight', 'step'].includes(tool);

  const showSize = selectedShape
    ? ['pen', 'arrow', 'rectangle', 'text', 'step'].includes(selectedShape.kind)
    : ['pen', 'arrow', 'rectangle', 'text', 'step'].includes(tool);

  const activeRedactStyle: RedactStyle | null = selectedShape
    ? selectedShape.kind === 'redact'
      ? selectedShape.style
      : null
    : tool === 'redact'
      ? redactStyle
      : null;

  const activeColor = selectedShape && 'color' in selectedShape ? selectedShape.color : color;
  const activeSize =
    selectedShape && 'size' in selectedShape
      ? selectedShape.kind === 'text' || selectedShape.kind === 'step'
        ? selectedShape.size
        : Math.round(selectedShape.size / 1.4)
      : size;
  const activeStrength =
    selectedShape && selectedShape.kind === 'redact' ? selectedShape.strength : redactStrength;

  const zoomPercent = zoom === null ? 100 : Math.round(zoom * 100);

  return (
    <div className="enquadre-demo-breakout">
      {/* External mode switch bar keeps the app window authentic without extra chrome */}
      <div className="enq-switcher">
        <div className="enq-switcher-pills" role="tablist" aria-label="Interactive preview mode">
          <button
            type="button"
            role="tab"
            aria-selected={mode === 'capture'}
            className="enq-switcher-pill"
            onClick={() => setMode('capture')}
          >
            Capture screen
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={mode === 'editor'}
            className="enq-switcher-pill"
            onClick={() => {
              if (!capturedCanvasRef.current && desktopBitmapRef.current) {
                capturedCanvasRef.current = cropDesktopCanvas(
                  desktopBitmapRef.current,
                  captureRect,
                  DESKTOP_SCALE
                );
              }
              setMode('editor');
            }}
          >
            Annotation editor
          </button>
        </div>

        {mode === 'capture' ? (
          <div className="enq-switcher-opts">
            <button
              type="button"
              className={`enq-opt-chip${snapEnabled ? ' is-on' : ''}`}
              aria-pressed={snapEnabled}
              onClick={() => setSnapEnabled((v) => !v)}
              title="Toggle window and pane snapping (W)"
            >
              Snap <kbd>W</kbd>
            </button>
            <button
              type="button"
              className={`enq-opt-chip${loupeEnabled ? ' is-on' : ''}`}
              aria-pressed={loupeEnabled}
              onClick={() => setLoupeEnabled((v) => !v)}
              title="Toggle pixel magnifier (M)"
            >
              Magnifier <kbd>M</kbd>
            </button>
          </div>
        ) : (
          <div className="enq-switcher-opts">
            <button
              type="button"
              className="enq-opt-chip"
              onClick={() => setMode('capture')}
            >
              New capture
            </button>
          </div>
        )}
      </div>

      {/* ================== REAL CAPTURE SCREEN (src/win/overlay.rs + src/chrome.rs) ================== */}
      {mode === 'capture' ? (
        <div
          ref={captureStageRef}
          className="enq-capture-stage"
          tabIndex={0}
          aria-label="Interactive enquadre capture overlay. Drag a region or click any window to snap."
          onPointerDown={onCapturePointerDown}
          onPointerMove={onCapturePointerMove}
          onPointerUp={onCapturePointerUp}
          onPointerLeave={() => {
            setPointer(null);
            if (!selected) setHoverTarget(null);
          }}
          onKeyDown={onCaptureKeyDown}
        >
          <canvas ref={captureViewRef} className="enq-capture-canvas" />

          {/* Exact 1px #e07a95 outline + dimmed surround */}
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
          ) : (
            <div className="enq-full-dim" />
          )}

          {/* Exact src/chrome.rs::badge W x H dimension pill */}
          {activeLogicalRect && badgePos ? (
            <div
              className="enq-panel enq-size-badge"
              style={{ transform: `translate(${badgePos.x}px, ${badgePos.y}px)` }}
            >
              {Math.round(activeLogicalRect.w * DESKTOP_SCALE)} ×{' '}
              {Math.round(activeLogicalRect.h * DESKTOP_SCALE)}
            </div>
          ) : null}

          {/* Exact src/chrome.rs::bar floating Copy / Save / Edit panel */}
          {actionBarPos ? (
            <div
              ref={actionBarRef}
              className="enq-panel enq-action-bar"
              style={{ left: actionBarPos.x, top: actionBarPos.y }}
              onPointerEnter={() => setOverBar(true)}
              onPointerLeave={() => setOverBar(false)}
            >
              <button type="button" className="enq-bar-btn is-primary" onClick={handleCaptureCopy}>
                <AppIcon name="copy.svg" size={16} />
                <span>Copy</span>
              </button>
              <button type="button" className="enq-bar-btn" onClick={handleCaptureSave}>
                <AppIcon name="download.svg" size={16} />
                <span>Save</span>
              </button>
              <button
                type="button"
                className="enq-bar-btn"
                onClick={() => openInEditor(captureRect)}
              >
                <AppIcon name="pen.svg" size={16} />
                <span>Edit</span>
              </button>
            </div>
          ) : null}

          {/* Exact src/win/overlay.rs::paint_loupe 11x11 pixel magnifier */}
          {loupeEnabled && pointer && loupePos && !overBar ? (
            <div
              className="enq-loupe"
              style={{ transform: `translate(${loupePos.left}px, ${loupePos.top}px)` }}
              aria-hidden="true"
            >
              <div className="enq-loupe-frame">
                <canvas ref={loupeCanvasRef} width={LOUPE_PX} height={LOUPE_PX} />
              </div>
              <div className="enq-panel enq-loupe-coords">
                {Math.round(pointer.x * DESKTOP_SCALE)}, {Math.round(pointer.y * DESKTOP_SCALE)}
              </div>
            </div>
          ) : null}

          {captureFeedback ? (
            <div className="enq-panel enq-capture-toast" role="status" aria-live="polite">
              {captureFeedback}
            </div>
          ) : null}
        </div>
      ) : (
        /* ================== REAL GPUI EDITOR (src/editor_ui.rs + src/render.rs) ================== */
        <div
          className="enq-editor-window"
          tabIndex={0}
          aria-label="Interactive enquadre annotation editor"
          onKeyDown={onEditorKeyDown}
        >
          {/* Slim Alloy header (src/editor_ui.rs::header) */}
          <div className="enq-ed-header">
            <div className="enq-ed-brand">
              <AppIcon name="logo.svg" size={20} className="enq-ic-accent" />
              <span>Enquadre</span>
            </div>

            <div className="enq-ed-file">
              <AppIcon name="image.svg" size={15} className="enq-ic-file" />
              <span>Capture</span>
              <span className="enq-ed-dims">
                {outputDims.w} × {outputDims.h}
              </span>
              {headerNotice ? (
                <span className="enq-ed-notice" role="status" aria-live="polite">
                  {headerNotice === 'Copied text' ? (
                    <AppIcon name="tick.svg" size={13} className="enq-ic-accent" />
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
                type="button"
                className="enq-ed-copy"
                title="Copy image (Ctrl+C)"
                onClick={handleEditorCopy}
              >
                <AppIcon name={editorCopyState === 'copied' ? 'tick.svg' : 'copy.svg'} size={15} />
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

                {/* Exact src/editor_ui.rs::format_menu */}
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

              {/* Windows caption controls (close returns to Capture screen) */}
              <div className="enq-win-ctls">
                <button
                  type="button"
                  className="enq-win-ctl"
                  aria-label="Back to capture"
                  title="Close editor and return to capture"
                  onClick={() => setMode('capture')}
                >
                  <AppIcon name="close.svg" size={13} />
                </button>
              </div>
            </div>
          </div>

          {/* Alloy 24px dot-grid stage (src/editor_ui.rs::render) */}
          <div className="enq-ed-stage">
            {/* Floating top tool dock (src/editor_ui.rs::dock) */}
            <div className="enq-ed-floating-top">
              <div className="enq-panel enq-ed-dock" role="toolbar" aria-label="Annotation tools">
                {EDITOR_TOOLS.map((t, idx) => (
                  <span key={t.id} className="enq-dock-slot">
                    {idx === 6 ? <span className="enq-vdiv" aria-hidden="true" /> : null}
                    <button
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

              {/* Floating context-aware settings tray (src/editor_ui.rs::tray) */}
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
                          <span className="enq-slider-val">{Math.round(activeStrength * 100)}%</span>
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
                  <span className="enq-tray-quiet">Click a drawing to select and drag it</span>
                ) : tool === 'spotlight' ? (
                  <span className="enq-tray-quiet">Drag around the area to keep bright</span>
                ) : tool === 'text' ? (
                  <>
                    <span className="enq-vdiv" aria-hidden="true" />
                    <span className="enq-tray-quiet">Click anywhere on the image to type</span>
                  </>
                ) : tool === 'step' ? (
                  <>
                    <span className="enq-vdiv" aria-hidden="true" />
                    <span className="enq-tray-quiet">Click to place #{nextStepNumber}</span>
                  </>
                ) : null}
              </div>
            </div>

            {/* Interactive composed screenshot canvas */}
            <div className="enq-ed-canvas-wrap">
              <div
                className="enq-ed-canvas-box"
                style={{
                  transform: zoom !== null ? `scale(${zoom})` : undefined,
                }}
              >
                <canvas
                  ref={editorCanvasRef}
                  className={`enq-ed-canvas${tool === 'select' || tool === 'frame' ? '' : ' is-crosshair'}`}
                  onPointerDown={onEditorCanvasDown}
                  onPointerMove={onEditorCanvasMove}
                  onPointerUp={onEditorCanvasUp}
                />

                {/* Inline text entry when clicking with Text tool (6) */}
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

            {/* Floating shortcuts card */}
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

            {/* Floating bottom-right Zoom pill (src/editor_ui.rs::zoom_pill) */}
            <div className="enq-panel enq-zoom-pill">
              <button
                type="button"
                className="enq-ed-iconbtn sm"
                title="Zoom out"
                aria-label="Zoom out"
                onClick={() => setZoom((z) => Math.max(0.5, Number(((z ?? 1) - 0.15).toFixed(2))))}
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
                onClick={() => setZoom((z) => Math.min(1.6, Number(((z ?? 1) + 0.15).toFixed(2))))}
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
        </div>
      )}

      <p className="demo-caption">
        {mode === 'capture'
          ? 'Hover any window or pane to snap, drag a custom region, or press Edit to annotate the exact pixels you selected.'
          : 'Draw directly on your capture with any tool, try Redact or Frame presets, or export a real PNG, JPEG, or WebP.'}
      </p>
    </div>
  );
}
