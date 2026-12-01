'use client';

import { useEffect, useRef, useState } from 'react';
import {
  ArrowUpRight,
  Check,
  Copy,
  Download,
  Frame,
  Hash,
  PenLine,
  ScanText,
  EyeOff,
} from 'lucide-react';

interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

const DEFAULT_RECT: Rect = { x: 16, y: 34, w: 294, h: 186 };

export function CaptureDemo() {
  const stageRef = useRef<HTMLDivElement | null>(null);
  const barRef = useRef<HTMLDivElement | null>(null);
  const badgeRef = useRef<HTMLDivElement | null>(null);
  const [mode, setMode] = useState<'capture' | 'editor'>('capture');
  const [rect, setRect] = useState<Rect>(DEFAULT_RECT);
  const [hasDragged, setHasDragged] = useState(false);
  const [dragOrigin, setDragOrigin] = useState<{ x: number; y: number } | null>(null);
  const [metrics, setMetrics] = useState({ stageW: 544, stageH: 292, barW: 204, badgeW: 88 });
  const [barFeedback, setBarFeedback] = useState<string | null>(null);
  const [showArrow, setShowArrow] = useState(true);
  const [showRedact, setShowRedact] = useState(false);
  const [showSteps, setShowSteps] = useState(true);
  const [showFrame, setShowFrame] = useState(false);
  const [ocrNote, setOcrNote] = useState<string | null>(null);
  const feedbackTimer = useRef<ReturnType<typeof setTimeout> | null>(null);

  // Sync floating toolbar and dimension badge bounds with the real stage width,
  // including viewport resizes and Copy/Save button label changes.
  useEffect(() => {
    const stage = stageRef.current;
    if (!stage) return;

    const measure = () => {
      setMetrics((prev) => {
        const next = {
          stageW: stage.clientWidth || prev.stageW,
          stageH: stage.clientHeight || prev.stageH,
          barW: barRef.current?.offsetWidth || prev.barW,
          badgeW: badgeRef.current?.offsetWidth || prev.badgeW,
        };
        if (
          prev.stageW === next.stageW &&
          prev.stageH === next.stageH &&
          prev.barW === next.barW &&
          prev.badgeW === next.badgeW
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
    if (barRef.current) ro.observe(barRef.current);
    if (badgeRef.current) ro.observe(badgeRef.current);
    return () => ro.disconnect();
  }, [mode, dragOrigin, barFeedback]);

  const flashFeedback = (msg: string) => {
    setBarFeedback(msg);
    if (feedbackTimer.current) clearTimeout(feedbackTimer.current);
    feedbackTimer.current = setTimeout(() => setBarFeedback(null), 1500);
  };

  const localPoint = (clientX: number, clientY: number) => {
    const el = stageRef.current;
    if (!el) return { x: 0, y: 0, w: 560, h: 292 };
    const bounds = el.getBoundingClientRect();
    const x = Math.max(8, Math.min(bounds.width - 8, clientX - bounds.left));
    const y = Math.max(8, Math.min(bounds.height - 8, clientY - bounds.top));
    return { x, y, w: bounds.width, h: bounds.height };
  };

  const onPointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (mode !== 'capture') return;
    if ((e.target as HTMLElement).closest('button')) return;
    const pt = localPoint(e.clientX, e.clientY);
    setHasDragged(true);
    setDragOrigin({ x: pt.x, y: pt.y });
    setRect({ x: pt.x, y: pt.y, w: 2, h: 2 });
    e.currentTarget.setPointerCapture(e.pointerId);
  };

  const onPointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!dragOrigin) return;
    const pt = localPoint(e.clientX, e.clientY);
    const x = Math.min(dragOrigin.x, pt.x);
    const y = Math.min(dragOrigin.y, pt.y);
    const w = Math.max(24, Math.abs(pt.x - dragOrigin.x));
    const h = Math.max(24, Math.abs(pt.y - dragOrigin.y));
    setRect({ x, y, w, h });
  };

  const onPointerUp = () => {
    if (!dragOrigin) return;
    setDragOrigin(null);
    // Treat a tiny click as snapping to the primary window pane.
    if (rect.w < 32 && rect.h < 32) {
      setHasDragged(false);
      setRect(DEFAULT_RECT);
    }
  };

  const handleOcr = () => {
    setOcrNote('Copied 3 lines via system OCR');
    if (feedbackTimer.current) clearTimeout(feedbackTimer.current);
    feedbackTimer.current = setTimeout(() => setOcrNote(null), 1800);
  };

  // Clamp dragged selection on stage shrink and keep the floating toolbar + badge inside stage bounds.
  const maxX = Math.max(8, metrics.stageW - 32);
  const displayX = hasDragged ? Math.max(8, Math.min(rect.x, maxX)) : 16;
  const displayW = hasDragged
    ? Math.max(24, Math.min(rect.w, Math.max(24, metrics.stageW - displayX - 8)))
    : Math.min(DEFAULT_RECT.w, Math.max(24, metrics.stageW - 32));
  const barTop =
    rect.y + rect.h + 44 <= metrics.stageH - 6 ? rect.y + rect.h + 8 : Math.max(10, rect.y - 38);
  const barLeft = Math.max(12, Math.min(displayX, Math.max(12, metrics.stageW - metrics.barW - 12)));
  const badgeLeft = Math.max(
    12,
    Math.min(displayX, Math.max(12, metrics.stageW - metrics.badgeW - 12))
  );
  const badgeTop = rect.y >= 28 ? rect.y - 24 : rect.y + 8;
  const pixelWidth = Math.round(displayW * 2);
  const pixelHeight = Math.round(rect.h * 2);

  return (
    <div>
      <div className="demo-frame">
        <div className="demo-titlebar">
          <span className="demo-dots" aria-hidden="true">
            <span className="demo-dot" />
            <span className="demo-dot" />
            <span className="demo-dot" />
          </span>
          <span className="demo-titlebar-label">
            {mode === 'capture' ? 'Ctrl+PrtSc' : 'Enquadre editor'}
          </span>
          <div className="demo-mode-pills" role="group" aria-label="Preview mode">
            <button
              type="button"
              className="demo-mode-pill"
              aria-pressed={mode === 'capture'}
              onClick={() => setMode('capture')}
            >
              Capture
            </button>
            <button
              type="button"
              className="demo-mode-pill"
              aria-pressed={mode === 'editor'}
              onClick={() => setMode('editor')}
            >
              Editor
            </button>
          </div>
        </div>

        <div
          ref={stageRef}
          className="demo-stage"
          onPointerDown={onPointerDown}
          onPointerMove={onPointerMove}
          onPointerUp={onPointerUp}
          style={{ cursor: mode === 'capture' ? 'crosshair' : 'default' }}
        >
          {mode === 'capture' ? (
            <>
              <div className="mock-desktop" aria-hidden="true">
                <div className="mock-win">
                  <div className="mock-win-head">
                    <span>enquadre shortcuts</span>
                    <span style={{ color: '#999', fontWeight: 400 }}>capture</span>
                  </div>
                  <div className="mock-table">
                    <div className="mock-row">
                      <span>Select region</span>
                      <code>Drag</code>
                    </div>
                    <div className="mock-row">
                      <span>Snap window</span>
                      <code>Click</code>
                    </div>
                    <div className="mock-row">
                      <span>Copy image</span>
                      <code>Ctrl+C</code>
                    </div>
                    <div className="mock-row">
                      <span>Nudge 1 px</span>
                      <code>Arrows</code>
                    </div>
                    <div className="mock-row">
                      <span>Last region</span>
                      <code>R</code>
                    </div>
                  </div>
                </div>
                <div className="mock-win">
                  <div className="mock-win-head">
                    <span>settings.txt</span>
                  </div>
                  <div className="mock-line" style={{ width: '88%' }} />
                  <div className="mock-line" style={{ width: '64%' }} />
                  <div className="mock-line" style={{ width: '78%' }} />
                  <div className="mock-line" style={{ width: '52%' }} />
                  <div className="mock-line" style={{ width: '70%' }} />
                </div>
              </div>

              <div className="capture-dim" aria-hidden="true">
                <div
                  className={hasDragged ? 'capture-box' : 'capture-box capture-box-default'}
                  style={
                    hasDragged
                      ? {
                          left: displayX,
                          top: rect.y,
                          width: displayW,
                          height: rect.h,
                        }
                      : undefined
                  }
                >
                  <span className="capture-handle" style={{ left: -4, top: -4 }} />
                  <span className="capture-handle" style={{ right: -4, top: -4 }} />
                  <span className="capture-handle" style={{ left: -4, bottom: -4 }} />
                  <span className="capture-handle" style={{ right: -4, bottom: -4 }} />
                </div>
                <div
                  ref={badgeRef}
                  className="capture-badge"
                  style={{ left: badgeLeft, top: badgeTop }}
                >
                  {pixelWidth} x {pixelHeight}
                </div>
              </div>

              {!dragOrigin ? (
                <div ref={barRef} className="capture-bar" style={{ left: barLeft, top: barTop }}>
                  <button
                    type="button"
                    className="capture-bar-btn primary"
                    onClick={() => flashFeedback('Copied')}
                  >
                    {barFeedback === 'Copied' ? (
                      <Check size={12} aria-hidden="true" />
                    ) : (
                      <Copy size={12} aria-hidden="true" />
                    )}
                    <span>{barFeedback === 'Copied' ? 'Copied' : 'Copy'}</span>
                  </button>
                  <button
                    type="button"
                    className="capture-bar-btn"
                    onClick={() => flashFeedback('Saved')}
                  >
                    {barFeedback === 'Saved' ? (
                      <Check size={12} aria-hidden="true" />
                    ) : (
                      <Download size={12} aria-hidden="true" />
                    )}
                    <span>{barFeedback === 'Saved' ? 'Saved' : 'Save'}</span>
                  </button>
                  <button
                    type="button"
                    className="capture-bar-btn"
                    onClick={() => setMode('editor')}
                  >
                    <PenLine size={12} aria-hidden="true" />
                    <span>Edit</span>
                  </button>
                </div>
              ) : null}
            </>
          ) : (
            <div className="editor-stage">
              <div className="editor-topbar">
                <span>
                  capture.png <span style={{ color: '#6f6f78' }}>({pixelWidth} x {pixelHeight})</span>
                </span>
                <div style={{ display: 'inline-flex', gap: '6px' }}>
                  <button
                    type="button"
                    className="capture-bar-btn primary"
                    style={{ padding: '3px 8px' }}
                    onClick={() => flashFeedback('EditorCopy')}
                  >
                    {barFeedback === 'EditorCopy' ? (
                      <Check size={11} aria-hidden="true" />
                    ) : (
                      <Copy size={11} aria-hidden="true" />
                    )}
                    <span>{barFeedback === 'EditorCopy' ? 'Copied' : 'Copy'}</span>
                  </button>
                </div>
              </div>

              <div className="editor-canvas-wrap">
                {ocrNote ? (
                  <div className="editor-status-pill" role="status" aria-live="polite">
                    {ocrNote}
                  </div>
                ) : null}

                <div className={`editor-shot${showFrame ? ' has-frame' : ''}`}>
                  <div className="editor-shot-inner">
                    <div
                      style={{
                        display: 'flex',
                        justifyContent: 'space-between',
                        fontSize: '11px',
                        fontWeight: 550,
                        marginBottom: '8px',
                        color: '#222',
                      }}
                    >
                      <span>Release config</span>
                      <span style={{ color: '#737373', fontFamily: 'var(--docs-mono)' }}>
                        v0.1.8
                      </span>
                    </div>

                    <div
                      style={{
                        display: 'flex',
                        flexDirection: 'column',
                        gap: '6px',
                        fontSize: '11px',
                        fontFamily: 'var(--docs-mono)',
                        color: '#444',
                      }}
                    >
                      <div style={{ display: 'flex', justifyContent: 'space-between' }}>
                        <span>shortcut</span>
                        <span
                          style={{
                            padding: '1px 5px',
                            borderRadius: '3px',
                            outline: showArrow ? '1.5px solid #a43459' : 'none',
                            background: showArrow ? 'rgba(164, 52, 89, 0.08)' : 'transparent',
                          }}
                        >
                          Ctrl+PrtSc
                        </span>
                      </div>
                      <div style={{ display: 'flex', justifyContent: 'space-between' }}>
                        <span>api_token</span>
                        <span
                          style={{
                            background: showRedact ? '#111111' : 'rgba(0,0,0,0.05)',
                            color: showRedact ? 'transparent' : '#444',
                            padding: '1px 6px',
                            borderRadius: '3px',
                          }}
                        >
                          eq_live_94f2a
                        </span>
                      </div>
                      <div style={{ display: 'flex', justifyContent: 'space-between' }}>
                        <span>after_hook</span>
                        <span>enabled</span>
                      </div>
                    </div>

                    {showSteps ? (
                      <>
                        <span
                          aria-hidden="true"
                          style={{
                            position: 'absolute',
                            top: -8,
                            left: -8,
                            width: 18,
                            height: 18,
                            borderRadius: '999px',
                            background: '#a43459',
                            color: '#fff',
                            fontSize: '10px',
                            fontWeight: 600,
                            display: 'inline-flex',
                            alignItems: 'center',
                            justifyContent: 'center',
                          }}
                        >
                          1
                        </span>
                        <span
                          aria-hidden="true"
                          style={{
                            position: 'absolute',
                            bottom: 10,
                            right: -8,
                            width: 18,
                            height: 18,
                            borderRadius: '999px',
                            background: '#a43459',
                            color: '#fff',
                            fontSize: '10px',
                            fontWeight: 600,
                            display: 'inline-flex',
                            alignItems: 'center',
                            justifyContent: 'center',
                          }}
                        >
                          2
                        </span>
                      </>
                    ) : null}

                    {showArrow ? (
                      <svg
                        aria-hidden="true"
                        width="52"
                        height="26"
                        viewBox="0 0 52 26"
                        style={{ position: 'absolute', right: 78, top: 20, pointerEvents: 'none' }}
                      >
                        <path
                          d="M4 22 C18 20, 28 12, 46 8"
                          fill="none"
                          stroke="#a43459"
                          strokeWidth="2"
                          strokeLinecap="round"
                        />
                        <path
                          d="M40 4 L47 8 L42 13"
                          fill="none"
                          stroke="#a43459"
                          strokeWidth="2"
                          strokeLinecap="round"
                          strokeLinejoin="round"
                        />
                      </svg>
                    ) : null}
                  </div>
                </div>
              </div>

              <div className="editor-dock" role="toolbar" aria-label="Editor tools">
                <button
                  type="button"
                  className="editor-tool-btn"
                  aria-pressed={showArrow}
                  onClick={() => setShowArrow((v) => !v)}
                >
                  <ArrowUpRight size={12} aria-hidden="true" />
                  <span>Arrow</span>
                </button>
                <button
                  type="button"
                  className="editor-tool-btn"
                  aria-pressed={showRedact}
                  onClick={() => setShowRedact((v) => !v)}
                >
                  <EyeOff size={12} aria-hidden="true" />
                  <span>Redact</span>
                </button>
                <button
                  type="button"
                  className="editor-tool-btn"
                  aria-pressed={showSteps}
                  onClick={() => setShowSteps((v) => !v)}
                >
                  <Hash size={12} aria-hidden="true" />
                  <span>Steps</span>
                </button>
                <button
                  type="button"
                  className="editor-tool-btn"
                  aria-pressed={showFrame}
                  onClick={() => setShowFrame((v) => !v)}
                >
                  <Frame size={12} aria-hidden="true" />
                  <span>Frame</span>
                </button>
                <button type="button" className="editor-tool-btn" onClick={handleOcr}>
                  <ScanText size={12} aria-hidden="true" />
                  <span>OCR</span>
                </button>
              </div>
            </div>
          )}
        </div>
      </div>
      <p className="docs-caption">
        {mode === 'capture'
          ? 'Drag across the preview to select a region, or click Edit to try the annotation dock.'
          : 'Toggle tools in the dock to mark up the capture, redact a line, add a frame, or copy text with OCR.'}
      </p>
    </div>
  );
}


